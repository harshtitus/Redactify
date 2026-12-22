//! Image adapter with local OCR (TRD sections 34-36).
//!
//! Redaction modifies pixels: matched regions are filled with an opaque colour
//! and the image is re-encoded, which destroys the original pixel data. A
//! visual overlay that leaves the source pixels recoverable is not redaction,
//! so the adapter never draws onto a copy it then discards.
//!
//! OCR runs locally through the bundled engine ([`super::ocr`]). An engine
//! that cannot be loaded is not guessed at: the adapter reports that the text
//! could not be inspected rather than claiming a scan it never ran.
use crate::engine::residual::LowConfidenceOcrWord;

use std::path::{Path, PathBuf};

use image::{DynamicImage, GenericImageView, Rgba, RgbaImage};

use crate::engine::pipeline::CancelToken;
use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter, UnsupportedContent};
use crate::models::{BoundingBox, DocumentLocation};

/// Confidence band from TRD section 35.
pub const HIGH_CONFIDENCE: f32 = 0.90;
/// Confidence band from TRD section 35.
pub const MEDIUM_CONFIDENCE: f32 = 0.75;

/// Maximum number of pixels a raster image may declare before it is decoded.
///
/// A hostile image can declare enormous dimensions in its header (for example
/// a PNG `IHDR` claiming 65535 x 65535) while the file itself is a few
/// kilobytes: the allocation happens at decode time, so the header alone is
/// enough to exhaust memory. 100 megapixels (~400 MB of RGBA) is far above
/// any document-scan workflow and is checked BEFORE decoding, from the
/// header's declared dimensions, not after the pixels exist.
pub const MAX_IMAGE_PIXELS: u64 = 100 * 1024 * 1024;

/// Whether a declared width x height is within [`MAX_IMAGE_PIXELS`].
///
/// A pure function so the limit can be tested without a fixture file.
pub fn within_pixel_limit(width: u32, height: u32) -> bool {
    (u64::from(width))
        .checked_mul(u64::from(height))
        .is_some_and(|pixels| pixels <= MAX_IMAGE_PIXELS)
}

/// One recognised word (TRD section 34).
#[derive(Debug, Clone)]
pub struct OcrWord {
    pub text: String,
    pub bounds: BoundingBox,
    pub confidence: f32,
}

impl OcrWord {
    /// The confidence band this word falls into.
    pub fn band(&self) -> &'static str {
        if self.confidence >= HIGH_CONFIDENCE {
            "high"
        } else if self.confidence >= MEDIUM_CONFIDENCE {
            "medium"
        } else {
            "low"
        }
    }
}

/// Recognised words grouped into lines (TRD section 34).
///
/// The rules run on a whole line, so a value with spaces in it -- a phone
/// number, a name, a phrase -- is found, and only the words it covers are
/// painted.
#[derive(Debug, Default, Clone)]
pub(crate) struct OcrLine {
    /// Indexes into the word list, left to right.
    pub words: Vec<usize>,
    /// The words joined by single spaces.
    pub text: String,
    /// Byte offset of each word within `text`.
    starts: Vec<usize>,
}

impl OcrLine {
    /// The words a byte range of the line's text touches.
    pub(crate) fn words_in(&self, start: usize, end: usize, words: &[OcrWord]) -> Vec<usize> {
        self.words
            .iter()
            .zip(&self.starts)
            .filter(|(word, from)| **from < end && start < **from + words[**word].text.len())
            .map(|(word, _)| *word)
            .collect()
    }

    /// The box around every word of the line.
    pub(crate) fn bounds(&self, words: &[OcrWord]) -> BoundingBox {
        let boxes = self.words.iter().map(|word| words[*word].bounds);
        let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for b in boxes {
            left = left.min(b.x);
            top = top.min(b.y);
            right = right.max(b.x + b.width);
            bottom = bottom.max(b.y + b.height);
        }
        BoundingBox {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }
}

/// Group `words` into lines.
///
/// The engine returns words line by line, left to right. A word starts a new
/// line when it is left of the word before it, does not overlap it by half the
/// smaller height, or `same_picture` says the two came from different pictures.
pub(crate) fn ocr_lines(
    words: &[OcrWord],
    same_picture: impl Fn(usize, usize) -> bool,
) -> Vec<OcrLine> {
    let mut lines: Vec<OcrLine> = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let joins = index > 0 && same_picture(index - 1, index) && {
            let (a, b) = (&words[index - 1].bounds, &word.bounds);
            let overlap = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
            b.x >= a.x && overlap * 2.0 >= a.height.min(b.height)
        };
        if !joins || lines.is_empty() {
            lines.push(OcrLine::default());
        }
        let Some(line) = lines.last_mut() else {
            continue;
        };
        if !line.text.is_empty() {
            line.text.push(' ');
        }
        line.starts.push(line.text.len());
        line.words.push(index);
        line.text.push_str(&word.text);
    }
    lines
}

/// Fill `bounds` with `fill`, clipped to the image.
pub(crate) fn paint(image: &mut DynamicImage, bounds: BoundingBox, fill: Rgba<u8>) {
    let (width, height) = image.dimensions();
    let x0 = bounds.x.max(0.0) as u32;
    let y0 = bounds.y.max(0.0) as u32;
    let x1 = (bounds.x + bounds.width).min(width as f32) as u32;
    let y1 = (bounds.y + bounds.height).min(height as f32) as u32;
    let mut rgba: RgbaImage = image.to_rgba8();
    for y in y0..y1 {
        for x in x0..x1 {
            rgba.put_pixel(x, y, fill);
        }
    }
    *image = DynamicImage::ImageRgba8(rgba);
}

/// Adapter for raster images.
pub struct ImageAdapter {
    path: PathBuf,
    image: DynamicImage,
    words: Vec<OcrWord>,
    /// `words` grouped into lines; segment `l<n>` is line `n`.
    lines: Vec<OcrLine>,
    remove_metadata: bool,
    fill: Rgba<u8>,
    /// Cancellation token for OCR operations.
    cancel_token: Option<crate::engine::pipeline::CancelToken>,
}

impl ImageAdapter {
    /// Build an adapter for `path`.
    pub fn new(path: &Path) -> Result<Self> {
        // Read the DECLARED dimensions from the header before decoding. A
        // decompression bomb hides its cost in the header, so the check must
        // happen before any pixel buffer is allocated.
        {
            let file = std::fs::File::open(path).map_err(|_| RedactifyError::InvalidDocument)?;
            let reader = image::ImageReader::new(std::io::BufReader::new(file))
                .with_guessed_format()
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            let (width, height) = reader
                .into_dimensions()
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            if !within_pixel_limit(width, height) {
                return Err(RedactifyError::ResourceLimitExceeded);
            }
        }

        let image = image::open(path).map_err(|_| RedactifyError::CorruptedDocument)?;
        Ok(Self {
            path: path.to_path_buf(),
            image,
            words: Vec::new(),
            lines: Vec::new(),
            remove_metadata: true,
            fill: Rgba([0, 0, 0, 255]),
            cancel_token: None,
        })
    }
}

impl ImageAdapter {
    /// The line a segment id (`l<n>`) names.
    fn line(&self, segment_id: &str) -> Result<&OcrLine> {
        segment_id
            .strip_prefix('l')
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| self.lines.get(n))
            .ok_or(RedactifyError::InvalidDocument)
    }

    /// Paint the given words. The words stay in the list, so every segment
    /// id keeps naming the same line after a paint.
    fn paint_words(&mut self, words: &[usize]) {
        for word in words {
            let bounds = self.words[*word].bounds;
            paint(&mut self.image, bounds, self.fill);
        }
    }

    /// Run the bundled OCR engine with the stored cancellation token.
    fn run_ocr(&self) -> crate::error::Result<Vec<OcrWord>> {
        self.cancel_token
            .as_ref()
            .map(|t| self.run_ocr_with_cancel(t))
            .unwrap_or_else(|| self.run_ocr_with_cancel(&CancelToken::new()))
    }

    /// Run the bundled OCR engine with cancellation support.
    fn run_ocr_with_cancel(
        &self,
        cancel: &crate::engine::pipeline::CancelToken,
    ) -> crate::error::Result<Vec<OcrWord>> {
        super::ocr::recognise_with_cancel(&self.image, cancel)
    }
}

impl DocumentAdapter for ImageAdapter {
    fn format_name(&self) -> &'static str {
        "image"
    }

    fn set_cancel_token(&mut self, cancel: &crate::engine::pipeline::CancelToken) {
        self.cancel_token = Some(cancel.clone());
    }

    fn open(&mut self) -> Result<()> {
        self.words = self.run_ocr()?;
        self.lines = ocr_lines(&self.words, |_, _| true);
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        self.lines
            .iter()
            .enumerate()
            .map(|(index, line)| ContentSegment {
                segment_id: format!("l{index}"),
                content: line.text.clone(),
                location: DocumentLocation::Image {
                    page: None,
                    bounds: line.bounds(&self.words),
                },
                segment_type: "image_ocr_line".to_string(),
            })
            .collect()
    }

    /// Without the matched ranges, every word of the line is painted: more
    /// than the match, never less.
    fn replace_segment(&mut self, segment_id: &str, _new_content: &str) -> Result<()> {
        let words = self.line(segment_id)?.words.clone();
        self.paint_words(&words);
        Ok(())
    }

    /// Paint the words each matched value covers. The fill writes into the
    /// pixel buffer, so the original values are gone rather than covered.
    fn replace_segment_tagged(
        &mut self,
        segment_id: &str,
        new_content: &str,
        replacements: &[crate::formats::TaggedReplacement],
    ) -> Result<()> {
        if replacements.is_empty() {
            return self.replace_segment(segment_id, new_content);
        }
        let line = self.line(segment_id)?;
        let words: Vec<usize> = replacements
            .iter()
            .flat_map(|value| line.words_in(value.start, value.end, &self.words))
            .collect();
        self.paint_words(&words);
        Ok(())
    }

    fn apply_regions(&mut self, regions: &[crate::models::Region]) -> Result<()> {
        super::regions::validate(regions, 1)?;
        let (width, height) = self.image.dimensions();
        let mut rgba: RgbaImage = self.image.to_rgba8();
        for region in regions {
            if region.page != 1 {
                return Err(RedactifyError::InvalidRule(
                    "An image has one page.".to_string(),
                ));
            }
            let (x0, y0, x1, y1) = super::regions::pixel_rect(region, width, height);
            for y in y0..y1 {
                for x in x0..x1 {
                    rgba.put_pixel(x, y, self.fill);
                }
            }
        }
        self.image = DynamicImage::ImageRgba8(rgba);
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        if !self.remove_metadata {
            return Ok(());
        }
        // Rebuild the image from its pixel data only, which drops EXIF, ICC
        // and XMP blocks. `DynamicImage` carries no ancillary metadata, so
        // re-encoding from it is sufficient.
        let rgba = self.image.to_rgba8();
        self.image = DynamicImage::ImageRgba8(rgba);
        Ok(())
    }

    fn save(&self, destination: &Path) -> Result<()> {
        super::ensure_parent_dir(destination)?;
        self.image
            .save(destination)
            .map_err(|_| RedactifyError::IoError)?;
        Ok(())
    }

    fn unsupported_content(&self) -> Vec<UnsupportedContent> {
        let mut warnings = Vec::new();
        // The engine is bundled and on by default, so this fires only for a
        // build without the feature or an install whose models are missing.
        if !super::ocr::is_available() {
            warnings.push(UnsupportedContent::one(
                "No local OCR engine is available, so text inside the image could not be \
                 inspected. Install the OCR feature to enable image scanning.",
            ));
        }
        warnings
    }

    /// There are no structured metadata fields to enumerate (the redaction
    /// rebuilds the image from pixel data and drops EXIF), so the enumeration
    /// of zero fields is complete (TRD section 69, input (2)).
    fn metadata_inspectable(&self) -> bool {
        true
    }

    /// The whole file is scanned as text: EXIF, XMP and any trailing data the
    /// encoder left behind are all covered by this byte scan, which is what
    /// lets the report claim the ancillary blocks were inspected.
    fn raw_container_bytes(&self) -> Result<Vec<Vec<u8>>> {
        let metadata = std::fs::metadata(&self.path)?;
        if metadata.len() > super::MAX_MEMBER_BYTES {
            return Err(RedactifyError::ResourceLimitExceeded);
        }
        Ok(vec![std::fs::read(&self.path)?])
    }

    fn raw_content_inspectable(&self) -> bool {
        true
    }

    fn low_confidence_ocr_words(&self, threshold: f32) -> Vec<LowConfidenceOcrWord> {
        self.lines
            .iter()
            .enumerate()
            .flat_map(|(line, words)| words.words.iter().map(move |word| (line, *word)))
            .map(|(line, index)| (line, &self.words[index]))
            .filter(|(_, word)| word.confidence < threshold)
            .map(|(line, word)| LowConfidenceOcrWord {
                // The segment id must match the one segments() handed out,
                // so the warning lands on the line the word came from.
                segment_id: format!("l{line}"),
                location: format!("image word at offset {}", word.bounds.x),
                confidence: word.confidence,
            })
            .collect()
    }
}

impl ImageAdapter {
    /// The OCR results, for confidence reporting.
    pub fn words(&self) -> &[OcrWord] {
        &self.words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixel limit is a pure function with a documented boundary.
    #[test]
    fn within_pixel_limit_boundary() {
        assert!(within_pixel_limit(0, 0));
        // MAX_IMAGE_PIXELS is 100 * 1024 * 1024 = 104,857,600.
        assert!(within_pixel_limit(MAX_IMAGE_PIXELS as u32, 1)); // exactly at the limit
        assert!(within_pixel_limit(10_000, 10_000)); // 100 M px, under the limit
        assert!(!within_pixel_limit(MAX_IMAGE_PIXELS as u32 + 1, 1)); // one over
        assert!(!within_pixel_limit(32_000, 32_000)); // ~1.02 G px, far over
                                                      // Must not overflow to a false pass.
        assert!(!within_pixel_limit(u32::MAX, u32::MAX));
    }

    /// A hostile image whose HEADER declares enormous dimensions is refused
    /// before any pixel buffer is allocated. A BMP is used because its header
    /// is fully craftable without an encoder: the declared dimensions are the
    /// attack surface, and the decoder must consult them before allocating.
    #[test]
    fn an_oversized_declared_image_is_refused_before_decode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bomb.bmp");

        // 32,000 x 32,000 = ~1.02 gigapixels, ~10x the limit, with a pixel
        // field that still fits a BMP's 32-bit size fields so the header is
        // structurally valid and reaches the dimension check.
        let width: u32 = 32_000;
        let height: u32 = 32_000;
        let image_bytes: u32 = width * height * 3; // 3 bytes per 24-bit pixel
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&(54u32 + image_bytes).to_le_bytes()); // bfSize
        bytes.extend_from_slice(&0u32.to_le_bytes()); // reserved
        bytes.extend_from_slice(&54u32.to_le_bytes()); // pixel data offset
        bytes.extend_from_slice(&40u32.to_le_bytes()); // DIB header size
        bytes.extend_from_slice(&(width as i32).to_le_bytes());
        bytes.extend_from_slice(&(height as i32).to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // planes
        bytes.extend_from_slice(&24u16.to_le_bytes()); // bpp
        bytes.extend_from_slice(&0u32.to_le_bytes()); // compression: none
        bytes.extend_from_slice(&image_bytes.to_le_bytes()); // biSizeImage
        bytes.extend_from_slice(&2835u32.to_le_bytes()); // x pels per metre
        bytes.extend_from_slice(&2835u32.to_le_bytes()); // y pels per metre
        bytes.extend_from_slice(&0u32.to_le_bytes()); // colours used
        bytes.extend_from_slice(&0u32.to_le_bytes()); // important colours
        assert_eq!(bytes.len(), 54);
        std::fs::write(&path, &bytes).unwrap();

        let error = ImageAdapter::new(&path)
            .err()
            .expect("the bomb must be refused");
        assert!(
            matches!(error, RedactifyError::ResourceLimitExceeded),
            "a declared-dimension bomb must be refused before decoding, got {error:?}"
        );
    }

    #[test]
    fn redaction_changes_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        let mut source = RgbaImage::new(20, 20);
        for (_, _, pixel) in source.enumerate_pixels_mut() {
            *pixel = Rgba([255, 255, 255, 255]);
        }
        DynamicImage::ImageRgba8(source).save(&path).unwrap();

        let mut adapter = ImageAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        // Inject a synthetic OCR result so the test does not need Tesseract.
        adapter.words = vec![OcrWord {
            text: "SECRET".to_string(),
            bounds: BoundingBox {
                x: 2.0,
                y: 2.0,
                width: 10.0,
                height: 10.0,
            },
            confidence: 0.95,
        }];
        adapter.lines = ocr_lines(&adapter.words, |_, _| true);

        adapter.replace_segment("l0", "").unwrap();

        let out = dir.path().join("b.png");
        adapter.save(&out).unwrap();

        let before = image::open(&path).unwrap().to_rgba8();
        let after = image::open(&out).unwrap().to_rgba8();
        assert_ne!(before, after, "pixels in the redacted region must change");
    }

    /// A white image with the given words already "recognised", so the
    /// tests need no OCR engine.
    fn adapter_with(dir: &Path, words: &[(&str, f32, f32)]) -> ImageAdapter {
        let path = dir.join("in.png");
        let white = RgbaImage::from_pixel(200, 60, Rgba([255, 255, 255, 255]));
        DynamicImage::ImageRgba8(white).save(&path).unwrap();
        let mut adapter = ImageAdapter::new(&path).unwrap();
        adapter.words = words
            .iter()
            .map(|(text, x, y)| OcrWord {
                text: text.to_string(),
                bounds: BoundingBox {
                    x: *x,
                    y: *y,
                    width: 20.0,
                    height: 10.0,
                },
                confidence: 0.95,
            })
            .collect();
        adapter.lines = ocr_lines(&adapter.words, |_, _| true);
        adapter
    }

    fn is_black(adapter: &ImageAdapter, x: u32, y: u32) -> bool {
        adapter.image.get_pixel(x, y) == Rgba([0, 0, 0, 255])
    }

    fn value(text: &str, start: usize) -> crate::formats::TaggedReplacement {
        crate::formats::TaggedReplacement {
            value: text.to_string(),
            replacement: "[R]".to_string(),
            start,
            end: start + text.len(),
        }
    }

    /// Audit 2026-12-22, fault 1: after the first match was painted the
    /// words were renumbered, so later matches painted their neighbours.
    #[test]
    fn every_match_in_an_image_paints_its_own_word() {
        let dir = tempfile::tempdir().unwrap();
        // Three lines: "a@x.io keep", "b@x.io keep", "c@x.io keep".
        let mut adapter = adapter_with(
            dir.path(),
            &[
                ("a@x.io", 0.0, 0.0),
                ("keep", 30.0, 0.0),
                ("b@x.io", 0.0, 20.0),
                ("keep", 30.0, 20.0),
                ("c@x.io", 0.0, 40.0),
                ("keep", 30.0, 40.0),
            ],
        );
        let lines: Vec<String> = adapter.segments().into_iter().map(|s| s.content).collect();
        assert_eq!(lines, ["a@x.io keep", "b@x.io keep", "c@x.io keep"]);
        for line in ["l0", "l1", "l2"] {
            adapter
                .replace_segment_tagged(line, "[R] keep", &[value("a@x.io", 0)])
                .unwrap();
        }
        for y in [5, 25, 45] {
            assert!(
                is_black(&adapter, 10, y),
                "the address on row {y} is painted"
            );
            assert!(
                !is_black(&adapter, 40, y),
                "the word after it on row {y} is not"
            );
        }
    }

    /// Audit 2026-12-22, fault 2: a value with spaces is one match on one
    /// line, and only its own words are painted.
    #[test]
    fn a_value_with_spaces_is_matched_across_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut adapter = adapter_with(
            dir.path(),
            &[
                ("Call", 0.0, 0.0),
                ("0412", 30.0, 0.0),
                ("345", 60.0, 0.0),
                ("678", 90.0, 0.0),
                ("today", 120.0, 0.0),
            ],
        );
        let segments = adapter.segments();
        assert_eq!(segments.len(), 1);
        let text = &segments[0].content;
        let start = text.find("0412 345 678").expect("the number is one string");
        adapter
            .replace_segment_tagged("l0", "", &[value("0412 345 678", start)])
            .unwrap();
        for x in [35, 65, 95] {
            assert!(is_black(&adapter, x, 5), "digit group at x={x} is painted");
        }
        assert!(!is_black(&adapter, 5, 5) && !is_black(&adapter, 125, 5));
    }

    /// Words on different rows, or out of left-to-right order, are separate lines.
    #[test]
    fn words_on_another_row_start_a_new_line() {
        let dir = tempfile::tempdir().unwrap();
        let adapter = adapter_with(
            dir.path(),
            &[
                ("one", 0.0, 0.0),
                ("two", 30.0, 0.0),
                ("three", 40.0, 30.0),
                ("four", 0.0, 32.0),
            ],
        );
        let lines: Vec<String> = adapter.segments().into_iter().map(|s| s.content).collect();
        assert_eq!(lines, ["one two", "three", "four"]);
    }

    #[test]
    fn confidence_bands_match_specification() {
        let word = |confidence| OcrWord {
            text: "x".to_string(),
            bounds: BoundingBox {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            confidence,
        };
        assert_eq!(word(0.95).band(), "high");
        assert_eq!(word(0.80).band(), "medium");
        assert_eq!(word(0.50).band(), "low");
    }

    #[test]
    #[cfg(feature = "ocr")]
    fn image_adapter_open_returns_cancelled_when_token_pre_cancelled() {
        // A pre-cancelled token passed via set_cancel_token must make open()
        // return Err(Cancelled), not an empty vector (which would be treated
        // as "no text found" and silently skip OCR).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.png");
        let image = crate::formats::ocr::test_support::text_image("SECRET");
        image.save(&path).unwrap();

        let mut adapter = ImageAdapter::new(&path).unwrap();
        let cancel = crate::engine::pipeline::CancelToken::new();
        cancel.cancel();
        adapter.set_cancel_token(&cancel);

        let result = adapter.open();
        assert!(
            matches!(result, Err(crate::error::RedactifyError::Cancelled)),
            "expected Err(Cancelled), got {:?}",
            result
        );
    }
}
