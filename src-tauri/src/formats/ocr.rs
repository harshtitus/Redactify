//! The bundled OCR engine (TRD sections 2.1, 32-34).
//!
//! `ocrs` runs two ONNX models through `rten`, in process: no system library,
//! no separate install and no network at build or run time. TRD section 2.1
//! makes a locally bundled OCR engine a core capability, and TRD section 32
//! requires the text inside an image to be read, so a value in one is redacted
//! rather than merely reported as uninspected.
//!
//! One engine per process ([`OnceLock`]): the models are ~12 MB, and loading
//! them per image would dominate a job. Everything that reads an image -- the
//! image adapter and the OOXML adapters -- goes through [`recognise`], so
//! there is exactly one implementation of "read the text in this picture".

use std::path::{Path, PathBuf};

use image::DynamicImage;

use crate::engine::pipeline::CancelToken;
use crate::formats::image::OcrWord;
use crate::models::BoundingBox;

/// The text-detection model's file name.
const DETECTION_MODEL: &str = "text-detection.onnx";
/// The text-recognition model's file name.
const RECOGNITION_MODEL: &str = "text-recognition.onnx";

/// The confidence recorded for a word this engine recognises is the mean
/// probability the recognition model gave its characters (TRD section 33,
/// decision D-41).
///
/// Upstream `ocrs` discards that probability, so Redactify builds against the
/// patched copy in `vendor/ocrs` (see `vendor/ocrs/PATCHES.md`), which keeps
/// it on every `TextChar`. The value is clamped to `0.0..=1.0` and then falls
/// into the same high / medium / low bands as the Python engine's Tesseract
/// scores. The two engines are different recognisers, so the numbers are not
/// equal, but the bands and their thresholds are the same.
#[cfg(feature = "ocr")]
fn word_confidence(raw: f32) -> f32 {
    if raw.is_nan() {
        0.0
    } else {
        raw.clamp(0.0, 1.0)
    }
}

/// The model directory, from the three sources that can supply it.
///
/// Each source exists for a different execution context, and the order is the
/// order of precedence:
///
/// 1. `REDACTIFY_OCR_MODELS` -- an operator override. A deployment that ships
///    the models somewhere else (a network share, a test sandbox) points the
///    engine at them without a rebuild.
/// 2. `<CARGO_MANIFEST_DIR>/models` -- the build-time path of `src-tauri`,
///    which is where the models are vendored. This is what `cargo test` and
///    `cargo run` see, and it is baked in at compile time, so a packaged
///    build does not depend on the developer's tree still existing.
/// 3. `<directory of the running executable>/models` -- where the bundler
///    puts a resource. `tauri.conf.json` ships `models/*` beside the binary,
///    so this is the source the installed application uses.
///
/// Pure: the three inputs and the file test are passed in, so the order can
/// be pinned by a test without touching the environment or the filesystem.
fn resolve_model_dir(
    env_dir: Option<&Path>,
    manifest_dir: Option<&Path>,
    exe_dir: Option<&Path>,
    holds: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let candidates = [
        env_dir.map(Path::to_path_buf),
        manifest_dir.map(|dir| dir.join("models")),
        exe_dir.map(|dir| dir.join("models")),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|dir| holds(&dir.join(DETECTION_MODEL)) && holds(&dir.join(RECOGNITION_MODEL)))
}

/// The model directory for this process, or `None` when it cannot be found.
fn model_dir() -> Option<PathBuf> {
    let env_dir = std::env::var_os("REDACTIFY_OCR_MODELS")
        .map(PathBuf::from)
        .filter(|dir| !dir.as_os_str().is_empty());
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    resolve_model_dir(
        env_dir.as_deref(),
        Some(manifest_dir.as_path()),
        exe_dir.as_deref(),
        |path| path.is_file(),
    )
}

/// The process-wide engine, built on first use.
///
/// Building it loads ~12 MB of models and takes far longer than reading one
/// image, so it must not happen per image. A failure is cached too: retrying a
/// load that cannot succeed would make every image pay for it.
#[cfg(feature = "ocr")]
fn engine() -> Option<&'static ocrs::OcrEngine> {
    static ENGINE: std::sync::OnceLock<Option<ocrs::OcrEngine>> = std::sync::OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let dir = model_dir()?;
            let detection = rten::Model::load_file(dir.join(DETECTION_MODEL)).ok()?;
            let recognition = rten::Model::load_file(dir.join(RECOGNITION_MODEL)).ok()?;
            ocrs::OcrEngine::new(ocrs::OcrEngineParams {
                detection_model: Some(detection),
                recognition_model: Some(recognition),
                ..Default::default()
            })
            .ok()
        })
        .as_ref()
}

/// Whether the bundled engine is usable in this process.
///
/// Never panics and never writes to stdout or stderr: it is called on the
/// redaction path, where a missing model must degrade to today's behaviour
/// (the image is reported as uninspected) rather than abort a job.
pub(crate) fn is_available() -> bool {
    #[cfg(feature = "ocr")]
    {
        engine().is_some()
    }
    #[cfg(not(feature = "ocr"))]
    {
        false
    }
}

/// Recognise the words in `image`, in the format's own pixel coordinates.
///
/// An empty vector means "no text found". Every caller treats that as "nothing
/// to redact", so a build without the feature, or one whose models are
/// missing, degrades to reporting the image as uninspected instead of
/// pretending it was read.
#[allow(dead_code)] // Called by DOCX adapter and image adapter
pub(crate) fn recognise(image: &DynamicImage) -> Vec<OcrWord> {
    recognise_with_cancel(image, &CancelToken::new()).unwrap_or_default()
}

/// Recognise the words in `image`, checking `cancel` before detection and
/// recognition.
///
/// Returns `Err(Cancelled)` when the token is cancelled. Returns `Ok(vec![])`
/// for "no text found" or "engine unavailable". This distinguishes cancellation
/// from a legitimate empty result so callers can fail closed.
pub(crate) fn recognise_with_cancel(
    image: &DynamicImage,
    cancel: &crate::engine::pipeline::CancelToken,
) -> Result<Vec<OcrWord>, crate::error::RedactifyError> {
    #[cfg(feature = "ocr")]
    {
        recognise_with_engine_cancel(image, cancel)
    }
    #[cfg(not(feature = "ocr"))]
    {
        let _ = image;
        let _ = cancel;
        Ok(Vec::new())
    }
}

/// [`recognise`] for a build that carries the engine.
///
/// Every engine call returns `Result` because the models can fail on an input
/// they were not trained for. A failure yields no words, which is the same
/// answer as "no text here": the caller redacts nothing and, when the engine
/// itself is missing, says the image was not inspected.
#[cfg(feature = "ocr")]
#[allow(dead_code)] // Kept as alternative entry point for potential future use
fn recognise_with_engine(image: &DynamicImage) -> Vec<OcrWord> {
    recognise_with_engine_cancel(image, &CancelToken::new()).unwrap_or_default()
}

/// [`recognise_with_cancel`] for a build that carries the engine.
///
/// Checks `cancel` before detection and recognition. Returns `Err(Cancelled)`
/// when the token is cancelled, `Ok(vec![])` for "no text found" or
/// "engine unavailable".
#[cfg(feature = "ocr")]
fn recognise_with_engine_cancel(
    image: &DynamicImage,
    cancel: &crate::engine::pipeline::CancelToken,
) -> Result<Vec<OcrWord>, crate::error::RedactifyError> {
    use ocrs::{ImageSource, TextItem};

    let Some(engine) = engine() else {
        return Ok(Vec::new());
    };

    // The models take three-channel pixels; greyscale and RGBA are converted
    // rather than refused.
    let rgb = image.to_rgb8();
    let Ok(source) = ImageSource::from_bytes(rgb.as_raw(), rgb.dimensions()) else {
        return Ok(Vec::new());
    };

    // Check cancellation before detection
    cancel.check()?;

    let Ok(input) = engine.prepare_input(source) else {
        return Ok(Vec::new());
    };

    // Check cancellation before detection
    cancel.check()?;

    let Ok(word_rects) = engine.detect_words(&input) else {
        return Ok(Vec::new());
    };

    // Check cancellation before line finding
    cancel.check()?;

    let line_rects = engine.find_text_lines(&input, &word_rects);

    // Check cancellation before recognition
    cancel.check()?;

    let Ok(lines) = engine.recognize_text(&input, &line_rects) else {
        return Ok(Vec::new());
    };

    let mut words = Vec::new();
    for line in lines.iter().flatten() {
        for word in line.words() {
            let text = word.to_string();
            if text.trim().is_empty() {
                continue;
            }
            // The bounding rect's right and bottom edges are exclusive, so the
            // box is (left, top) plus (width, height) in image pixels -- the
            // same space `ImageAdapter` fills in.
            let rect = word.bounding_rect();
            words.push(OcrWord {
                text,
                bounds: BoundingBox {
                    x: rect.left() as f32,
                    y: rect.top() as f32,
                    width: rect.width() as f32,
                    height: rect.height() as f32,
                },
                confidence: word_confidence(word.confidence()),
            });
        }
    }
    Ok(words)
}

#[cfg(test)]
mod tests {

    /// `word_confidence` keeps the model's probability inside `0.0..=1.0` and
    /// turns "not a number" into the lowest score, so a corrupt value can
    /// never be mistaken for a confident word.
    #[test]
    #[cfg(feature = "ocr")]
    fn the_word_confidence_is_clamped_into_the_unit_range() {
        assert_eq!(word_confidence(0.42), 0.42);
        assert_eq!(word_confidence(1.7), 1.0);
        assert_eq!(word_confidence(-0.3), 0.0);
        assert_eq!(word_confidence(f32::NAN), 0.0);
        assert_eq!(word_confidence(f32::INFINITY), 1.0);
    }

    /// TRD section 33, decision D-41: a clearly drawn word is scored by the
    /// recognition model itself and lands in the high band. The old engine
    /// recorded one fixed value for every word, so this also fails if the
    /// score is a constant.
    #[test]
    #[cfg(feature = "ocr")]
    fn a_clean_word_is_scored_by_the_model_into_the_high_band() {
        let words = recognise(&test_support::text_image("proposal"));
        let word = words
            .iter()
            .find(|word| word.text == "proposal")
            .expect("the clean word must be read");
        assert!(
            word.confidence >= crate::formats::image::HIGH_CONFIDENCE && word.confidence <= 1.0,
            "confidence {} is outside the high band",
            word.confidence
        );
        assert_eq!(word.band(), "high");
        assert_ne!(word.confidence, 0.80, "the score must not be the old constant");
    }

    /// A washed-out, blurred copy of the same word makes the recogniser emit
    /// uncertain fragments. Their scores must fall below the high band and
    /// differ from the clean word's score, so the three bands are reachable.
    #[test]
    #[cfg(feature = "ocr")]
    fn a_degraded_image_yields_scores_below_the_high_band() {
        let clean = test_support::text_image("proposal");
        let mut grey = clean.to_luma8();
        for pixel in grey.pixels_mut() {
            pixel.0[0] = 120 + pixel.0[0] / 3;
        }
        let faded = image::DynamicImage::ImageLuma8(image::imageops::blur(&grey, 2.5));

        let clean_words = recognise(&clean);
        let faded_words = recognise(&faded);

        assert!(
            clean_words
                .iter()
                .chain(faded_words.iter())
                .all(|word| (0.0..=1.0).contains(&word.confidence)),
            "every confidence must be inside 0.0..=1.0"
        );
        assert!(
            faded_words.iter().any(|word| word.band() != "high"),
            "a degraded image must produce at least one word below the high band"
        );
        let mut distinct: Vec<f32> = clean_words
            .iter()
            .chain(faded_words.iter())
            .map(|word| word.confidence)
            .collect();
        distinct.sort_by(|a, b| a.partial_cmp(b).unwrap());
        distinct.dedup();
        assert!(distinct.len() >= 2, "confidence must vary between words");
    }

    use super::*;
    use image::{GrayImage, Luma};

    #[test]
    fn the_model_directory_prefers_the_environment_override() {
        let dir = resolve_model_dir(
            Some(Path::new("override")),
            Some(Path::new("manifest")),
            Some(Path::new("exe")),
            |path| path.starts_with("override"),
        );
        assert_eq!(dir, Some(PathBuf::from("override")));
    }

    #[test]
    fn the_model_directory_falls_back_to_the_manifest_then_the_executable() {
        // The manifest directory is the one a `cargo test` run has.
        let dir = resolve_model_dir(
            None,
            Some(Path::new("manifest")),
            Some(Path::new("exe")),
            |path| path.starts_with("manifest"),
        );
        assert_eq!(dir, Some(PathBuf::from("manifest").join("models")));

        // A packaged build has no source tree: only the executable's own
        // directory holds the models.
        let dir = resolve_model_dir(
            None,
            Some(Path::new("manifest")),
            Some(Path::new("exe")),
            |path| path.starts_with("exe"),
        );
        assert_eq!(dir, Some(PathBuf::from("exe").join("models")));
    }

    #[test]
    fn a_directory_holding_only_one_model_is_not_the_model_directory() {
        // A half-copied install must not be accepted: the engine cannot run
        // with one of its two models missing.
        let dir = resolve_model_dir(
            Some(Path::new("override")),
            None,
            None,
            |path| path.ends_with(DETECTION_MODEL),
        );
        assert_eq!(dir, None);
    }

    #[test]
    fn no_candidate_directory_is_no_model_directory() {
        let dir = resolve_model_dir(None, None, None, |_| true);
        assert_eq!(dir, None);
    }

    #[test]
    #[cfg(feature = "ocr")]
    fn the_engine_is_available_in_this_repository() {
        assert!(
            is_available(),
            "the models are vendored in src-tauri/models, so the engine must load"
        );
    }

    #[test]
    fn a_real_ocr_run_reads_a_word_out_of_an_image() {
        let image = test_support::text_image("proposal");
        let words = recognise(&image);
        let texts: Vec<String> = words.iter().map(|word| word.text.clone()).collect();
        assert!(
            words
                .iter()
                .any(|word| word.text.to_lowercase().contains("proposal")),
            "the bundled models must read `proposal` out of the image, got {texts:?}"
        );
        // A word that was read must carry a real box, or the redaction would
        // fill nothing. The box must START inside the image and be non-empty;
        // it may overhang the right or bottom edge, because the engine's
        // recognition input is padded and a character's box is only clipped
        // where it begins. The fill clips to the image, so an overhang is
        // harmless -- a box that started outside the image, or had no extent,
        // would mean nothing was destroyed.
        let (width, height) = (image.width() as f32, image.height() as f32);
        let word = words
            .iter()
            .find(|word| word.text.to_lowercase().contains("proposal"))
            .expect("a word containing `proposal`");
        assert!(
            word.bounds.width > 0.0
                && word.bounds.height > 0.0
                && word.bounds.x >= 0.0
                && word.bounds.y >= 0.0
                && word.bounds.x < width
                && word.bounds.y < height,
            "the box must be non-empty and start inside the image, got {:?}",
            word.bounds
        );
    }

    #[test]
    fn an_image_with_no_text_yields_no_words() {
        // A blank page is not an error and must not invent a word: the
        // adapter reports "no text found" and redacts nothing.
        let blank = DynamicImage::ImageLuma8(GrayImage::from_pixel(120, 60, Luma([255])));
        assert!(recognise(&blank).is_empty());
    }

        #[test]
        #[cfg(feature = "ocr")]
        fn recognise_with_cancel_returns_cancelled_when_token_pre_cancelled() {
            // A pre-cancelled token must make the OCR call return Err(Cancelled),
            // not an empty vector (which callers treat as "no text found").
            let cancel = crate::engine::pipeline::CancelToken::new();
            cancel.cancel();
            let image = test_support::text_image("SECRET");
            let result = recognise_with_cancel(&image, &cancel);
            assert!(
                matches!(result, Err(crate::error::RedactifyError::Cancelled)),
                "expected Err(Cancelled), got {:?}",
                result
            );
        }
}

/// Test-only image builders.
///
/// The OCR tests and the DOCX adapter tests both need a raster image whose
/// text the engine can read. Rendering it here keeps one definition of that
/// image, and it is generated rather than shipped as a fixture so the test
/// proves the engine reads pixels rather than a file someone prepared.
#[cfg(test)]
pub(crate) mod test_support {
    use image::{DynamicImage, GrayImage, ImageBuffer, Luma};

    /// The glyphs of a 6 x 12 cell, in the shapes a sans-serif face draws.
    ///
    /// A real font cannot be used: the crate carries no rasteriser, and
    /// embedding a font would mean shipping one. These shapes are drawn from
    /// the letters the tests need.
    const CELL_WIDTH: u32 = 6;
    const CELL_HEIGHT: u32 = 12;
    /// Blank columns between two glyphs.
    const TRACKING: u32 = 1;
    /// How much each logical pixel is enlarged before the edges are softened.
    const SCALE: u32 = 6;

    const P: [&str; 12] = [
        "......", "......", "......", "......", ".####.", "#....#", "#....#", "#....#", "#....#",
        ".####.", "#.....", "#.....",
    ];
    const R: [&str; 12] = [
        "......", "......", "......", "......", "#.####", "##....", "#.....", "#.....", "#.....",
        "#.....", "......", "......",
    ];
    const O: [&str; 12] = [
        "......", "......", "......", "......", ".####.", "#....#", "#....#", "#....#", "#....#",
        ".####.", "......", "......",
    ];
    const S: [&str; 12] = [
        "......", "......", "......", "......", ".#####", "#.....", ".####.", ".....#", ".....#",
        ".####.", "......", "......",
    ];
    const A: [&str; 12] = [
        "......", "......", "......", "......", ".####.", ".....#", ".#####", "#....#", "#....#",
        ".#####", "......", "......",
    ];
    const L: [&str; 12] = [
        "......", ".##...", "..#...", "..#...", "..#...", "..#...", "..#...", "..#...", "..###.",
        "......", "......", "......",
    ];

    fn glyph(character: char) -> Option<[&'static str; 12]> {
        match character {
            'p' => Some(P),
            'r' => Some(R),
            'o' => Some(O),
            's' => Some(S),
            'a' => Some(A),
            'l' => Some(L),
            _ => None,
        }
    }

    /// A white image with `text` drawn across it in black.
    ///
    /// Rendered at one logical pixel per cell coordinate, then enlarged and
    /// softened, so the result has the anti-aliased edges of typeset text
    /// rather than the stair-step edges of a blocky bitmap.
    pub(crate) fn text_image(text: &str) -> DynamicImage {
        let characters: Vec<char> = text.chars().collect();
        let advance = CELL_WIDTH + TRACKING;
        let width = (characters.len() as u32) * advance;
        let mut small = GrayImage::from_pixel(width, CELL_HEIGHT, Luma([255]));
        for (index, character) in characters.iter().enumerate() {
            let Some(rows) = glyph(*character) else {
                continue;
            };
            let left = (index as u32) * advance;
            for (row, line) in rows.iter().enumerate() {
                for (column, cell) in line.chars().enumerate() {
                    if cell != '#' {
                        continue;
                    }
                    small.put_pixel(
                        left + column as u32,
                        row as u32,
                        Luma([0]),
                    );
                }
            }
        }

        let scaled = image::imageops::resize(
            &small,
            small.width() * SCALE,
            small.height() * SCALE,
            image::imageops::FilterType::Triangle,
        );
        let softened = image::imageops::blur(&scaled, 1.0);
        let mut canvas = ImageBuffer::from_pixel(
            softened.width() + 16,
            softened.height() + 16,
            Luma([255]),
        );
        image::imageops::replace(&mut canvas, &softened, 8, 8);
        DynamicImage::ImageLuma8(canvas)
    }
}
