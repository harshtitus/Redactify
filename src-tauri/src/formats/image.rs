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

use std::collections::HashMap;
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

/// Adapter for raster images.
pub struct ImageAdapter {
    path: PathBuf,
    image: DynamicImage,
    words: Vec<OcrWord>,
    /// segment_id -> index into `words`
    index_of_segment: HashMap<String, usize>,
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
            index_of_segment: HashMap::new(),
            remove_metadata: true,
            fill: Rgba([0, 0, 0, 255]),
            cancel_token: None,
        })
    }
}

impl ImageAdapter {
    /// Rebuild `index_of_segment` (`w<i>` -> i) after `words` changes.
    fn reindex(&mut self) {
        self.index_of_segment.clear();
        for (index, _) in self.words.iter().enumerate() {
            self.index_of_segment.insert(format!("w{index}"), index);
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
        self.reindex();
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        self.words
            .iter()
            .enumerate()
            .map(|(index, word)| ContentSegment {
                segment_id: format!("w{index}"),
                content: word.text.clone(),
                location: DocumentLocation::Image {
                    page: None,
                    bounds: word.bounds,
                },
                segment_type: "image_ocr_word".to_string(),
            })
            .collect()
    }

    fn replace_segment(&mut self, segment_id: &str, _new_content: &str) -> Result<()> {
        let index = *self
            .index_of_segment
            .get(segment_id)
            .ok_or(RedactifyError::InvalidDocument)?;
        let bounds = self
            .words
            .get(index)
            .ok_or(RedactifyError::InvalidDocument)?
            .bounds;

        // Fill the region with an opaque colour. This writes into the pixel
        // buffer, so the original values are gone rather than covered.
        let (width, height) = self.image.dimensions();
        let x0 = bounds.x.max(0.0) as u32;
        let y0 = bounds.y.max(0.0) as u32;
        let x1 = (bounds.x + bounds.width).min(width as f32) as u32;
        let y1 = (bounds.y + bounds.height).min(height as f32) as u32;

        let mut rgba: RgbaImage = self.image.to_rgba8();
        for y in y0..y1 {
            for x in x0..x1 {
                rgba.put_pixel(x, y, self.fill);
            }
        }
        self.image = DynamicImage::ImageRgba8(rgba);

        // The OCR result is now stale: the text it described is gone.
        self.words.remove(index);
        self.reindex();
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
        self.words
            .iter()
            .enumerate()
            .filter(|(_, word)| word.confidence < threshold)
            .map(|(index, word)| LowConfidenceOcrWord {
                // The segment id must match the one segments() handed out,
                // so the warning lands on the page area the word came from.
                segment_id: format!("w{index}"),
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
        adapter.index_of_segment.insert("w0".to_string(), 0);

        adapter.replace_segment("w0", "").unwrap();

        let out = dir.path().join("b.png");
        adapter.save(&out).unwrap();

        let before = image::open(&path).unwrap().to_rgba8();
        let after = image::open(&out).unwrap().to_rgba8();
        assert_ne!(before, after, "pixels in the redacted region must change");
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
