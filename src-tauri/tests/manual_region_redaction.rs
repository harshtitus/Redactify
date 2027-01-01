//! TRD 1.4 section 80: manual region redaction, through the command path.
//! Requirement ids MR-1 to MR-8 are in
//! `docs/REQUIREMENT_TRACEABILITY.md`.
//!
//! Command path (`service::apply_redactions`). Outputs are read with the `image`
//! crate and with PDFium, not with the detector the app verifies with.
//! Synthetic data only.

use base64::Engine;
use image::{Rgb, RgbImage};
use lopdf::{dictionary, Document, Object, Stream};
use redactify_lib::error::RedactifyError;
use redactify_lib::formats::pdf_rehydrate::library;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, Region, RuleCategory};
use redactify_lib::service::{
    apply_redactions, clear_manual_regions, render_page_preview, set_manual_regions,
    RedactionRequest, Session,
};
use std::path::Path;

const RED: Rgb<u8> = Rgb([255, 0, 0]);
const GREEN: Rgb<u8> = Rgb([0, 200, 0]);
const WHITE: Rgb<u8> = Rgb([255, 255, 255]);

fn region(page: u32, x: f64, y: f64, width: f64, height: f64) -> Region {
    Region {
        page,
        x,
        y,
        width,
        height,
    }
}

fn request(input: &Path, output: &Path, mode: RedactionMode) -> RedactionRequest {
    RedactionRequest {
        document_id: input.to_string_lossy().to_string(),
        mode,
        replacement_tag: "[RDT]".to_string(),
        output_path: output.to_string_lossy().to_string(),
        password: Some(redactify_lib::crypto::Secret::from(
            "Correct-Horse-Battery-9".to_string(),
        )),
        format_options: Default::default(),
        replacement_mode: None,
        ocr_enabled: false,
        placeholder_config: None,
        residual_warnings_enabled: false,
        residual_name_threshold: 2,
    }
}

/// 100x100 white image with a red block at 20..40 and a green block at 60..80
/// (both axes).
fn blocks_png(path: &Path) {
    let mut img = RgbImage::from_pixel(100, 100, WHITE);
    for y in 20..40 {
        for x in 20..40 {
            img.put_pixel(x, y, RED);
        }
    }
    for y in 60..80 {
        for x in 60..80 {
            img.put_pixel(x, y, GREEN);
        }
    }
    img.save(path).expect("png");
}

fn literal_rule(pattern: &str) -> RedactionRule {
    RedactionRule {
        id: "r".to_string(),
        name: "r".to_string(),
        pattern: pattern.to_string(),
        match_type: MatchType::Literal,
        enabled: true,
        category: RuleCategory::Custom,
        ..Default::default()
    }
}

/// A two-page-capable PDF: page 1 has TOPSECRETWORD near the top and
/// PUBLICWORD lower down, plus a 100x100 pt red image at x 300..400,
/// y 500..600 (PDF space, origin bottom left). Page size 612x792.
fn build_pdf(path: &Path, pages: usize) {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let mut pixels = Vec::new();
    for _ in 0..(10 * 10) {
        pixels.extend_from_slice(&[255u8, 0, 0]);
    }
    let image = doc.add_object(
        Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 10, "Height" => 10,
                "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
            },
            pixels,
        )
        .with_compression(false),
    );
    let mut kids = Vec::new();
    for index in 0..pages {
        let body = if index == 0 {
            "BT /F1 14 Tf 1 0 0 1 50 700 Tm (TOPSECRETWORD) Tj ET \
             BT /F1 14 Tf 1 0 0 1 50 400 Tm (PUBLICWORD) Tj ET \
             q 100 0 0 100 300 500 cm /Im1 Do Q"
                .to_string()
        } else {
            "BT /F1 14 Tf 1 0 0 1 50 700 Tm (PAGETWOTEXT) Tj ET".to_string()
        };
        let content = doc.add_object(Stream::new(dictionary! {}, body.into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Contents" => content,
            "Resources" => dictionary! {
                "Font" => dictionary! { "F1" => font },
                "XObject" => dictionary! { "Im1" => image },
            },
        });
        kids.push(Object::Reference(page));
    }
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => kids, "Count" => pages as i64,
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).expect("pdf");
}

/// Page `index` (0-based) of the PDF at `path`: its text, and the page drawn
/// at 612 pixels wide, read by PDFium.
fn read_pdf_page(path: &Path, index: i32) -> (String, image::RgbaImage) {
    let pdfium = library().expect("the PDFium library is available");
    let document = pdfium.load_pdf_from_file(path, None).expect("output opens");
    let page = document.pages().get(index).expect("page");
    let text = page.text().expect("text").all();
    let bitmap = page
        .render_with_config(&pdfium_render::prelude::PdfRenderConfig::new().set_target_width(612))
        .expect("render");
    let (width, height) = (bitmap.width() as u32, bitmap.height() as u32);
    let pixels = image::RgbaImage::from_raw(width, height, bitmap.as_rgba_bytes()).expect("pixels");
    (text, pixels)
}

// MR-1
#[test]
fn an_invalid_region_is_refused_and_stores_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let png = dir.path().join("a.png");
    blocks_png(&png);
    let id = png.to_string_lossy().to_string();
    let session = Session::with_folder(std::env::temp_dir());

    let bad = [
        region(1, f64::NAN, 0.1, 0.1, 0.1),
        region(1, -0.1, 0.1, 0.2, 0.1),
        region(1, 0.1, 0.1, 0.0, 0.1),
        region(1, 0.1, 0.1, 0.1, -0.2),
        region(1, 0.6, 0.1, 0.5, 0.1),
        region(1, 0.1, 0.9, 0.1, 0.2),
        region(0, 0.1, 0.1, 0.1, 0.1),
        region(2, 0.1, 0.1, 0.1, 0.1),
        region(1, f64::INFINITY, 0.1, 0.1, 0.1),
    ];
    for one in bad {
        let error = set_manual_regions(&id, vec![one], &session).expect_err("refused");
        assert!(
            matches!(error, RedactifyError::InvalidRule(_)),
            "{one:?}: {error}"
        );
    }
    let too_many = vec![region(1, 0.1, 0.1, 0.1, 0.1); 501];
    assert!(matches!(
        set_manual_regions(&id, too_many, &session),
        Err(RedactifyError::InvalidRule(_))
    ));

    // A refusal stored nothing, so a job with no rules and no regions is
    // refused for lack of anything to do, and writes no output.
    let output = dir.path().join("out.png");
    let error = apply_redactions(
        request(&png, &output, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect_err("nothing to apply");
    assert!(matches!(error, RedactifyError::InvalidRule(_)), "{error}");
    assert!(!output.exists());

    // The boundary itself is allowed, with the documented tolerance.
    assert_eq!(
        set_manual_regions(&id, vec![region(1, 0.5, 0.5, 0.5, 0.5)], &session).expect("edge"),
        1
    );
    assert_eq!(
        set_manual_regions(&id, vec![region(1, 0.0, 0.0, 1.0, 1.0)], &session).expect("whole"),
        1
    );
    clear_manual_regions(&id, &session).expect("clear");
}

// MR-2
#[test]
fn a_page_preview_is_a_png_of_the_requested_page() {
    let dir = tempfile::tempdir().expect("dir");
    let session = Session::with_folder(std::env::temp_dir());

    // An image: 400x200, asked for 100 wide, which is clamped up to 200.
    let png = dir.path().join("wide.png");
    RgbImage::from_pixel(400, 200, WHITE)
        .save(&png)
        .expect("png");
    let preview = render_page_preview(&png.to_string_lossy(), 1, 100, &session).expect("preview");
    assert_eq!((preview.page, preview.page_count), (1, 1));
    assert_eq!((preview.width_px, preview.height_px), (200, 100));
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&preview.png_base64)
        .expect("base64");
    let decoded =
        image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).expect("png");
    assert_eq!((decoded.width(), decoded.height()), (200, 100));

    // An image is never scaled up past its own size.
    let small = dir.path().join("small.png");
    RgbImage::from_pixel(80, 40, WHITE)
        .save(&small)
        .expect("png");
    let preview =
        render_page_preview(&small.to_string_lossy(), 1, 2000, &session).expect("preview");
    assert_eq!((preview.width_px, preview.height_px), (80, 40));

    // An image has one page.
    assert!(matches!(
        render_page_preview(&small.to_string_lossy(), 2, 400, &session),
        Err(RedactifyError::InvalidRule(_))
    ));

    // A PDF: page 2 of 2.
    let pdf = dir.path().join("two.pdf");
    build_pdf(&pdf, 2);
    let preview =
        render_page_preview(&pdf.to_string_lossy(), 2, 306, &session).expect("pdf preview");
    assert_eq!((preview.page, preview.page_count), (2, 2));
    assert_eq!(preview.width_px, 306);
    assert!(render_page_preview(&pdf.to_string_lossy(), 3, 306, &session).is_err());
}

// MR-3
#[test]
fn regions_do_not_follow_another_document() {
    let dir = tempfile::tempdir().expect("dir");
    let (a, b) = (dir.path().join("a.png"), dir.path().join("b.png"));
    blocks_png(&a);
    blocks_png(&b);
    let session = Session::with_folder(std::env::temp_dir());
    set_manual_regions(
        &a.to_string_lossy(),
        vec![region(1, 0.15, 0.15, 0.3, 0.3)],
        &session,
    )
    .expect("set");

    let output = dir.path().join("out-b.png");
    let error = apply_redactions(
        request(&b, &output, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect_err("b has no regions and no rules");
    assert!(matches!(error, RedactifyError::InvalidRule(_)), "{error}");
    assert!(!output.exists());

    // Clearing a's regions leaves a with nothing to apply, too.
    clear_manual_regions(&a.to_string_lossy(), &session).expect("clear");
    let output = dir.path().join("out-a.png");
    assert!(apply_redactions(
        request(&a, &output, RedactionMode::Irreversible),
        "j2",
        &session
    )
    .is_err());
    assert!(!output.exists());
}

// MR-4
#[test]
fn an_image_region_is_painted_black_and_the_rest_is_kept() {
    let dir = tempfile::tempdir().expect("dir");
    let (input, output) = (dir.path().join("in.png"), dir.path().join("out.png"));
    blocks_png(&input);
    let session = Session::with_folder(std::env::temp_dir());
    // Pixels 15..45 on both axes: covers the red block, not the green one.
    set_manual_regions(
        &input.to_string_lossy(),
        vec![region(1, 0.15, 0.15, 0.30, 0.30)],
        &session,
    )
    .expect("set");

    let response = apply_redactions(
        request(&input, &output, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect("a job with a region and no rules runs");
    assert_eq!(response.verification.as_ref().map(|v| v.passed), Some(true));

    let out = image::open(&output).expect("output").to_rgb8();
    for y in 15..45 {
        for x in 15..45 {
            assert_eq!(
                *out.get_pixel(x, y),
                Rgb([0, 0, 0]),
                "({x},{y}) inside the region"
            );
        }
    }
    assert_eq!(*out.get_pixel(70, 70), GREEN, "outside the region is kept");
    assert_eq!(*out.get_pixel(5, 5), WHITE, "outside the region is kept");
    assert_eq!(*out.get_pixel(90, 20), WHITE, "outside the region is kept");
    assert!(!out.pixels().any(|p| *p == RED), "no red pixel survives");
    assert!(input.exists(), "the original is unchanged");
}

// MR-5
#[test]
fn a_reversible_job_with_regions_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let png = dir.path().join("a.png");
    let pdf = dir.path().join("a.pdf");
    blocks_png(&png);
    build_pdf(&pdf, 1);
    for input in [&png, &pdf] {
        let session = Session::with_folder(std::env::temp_dir());
        set_manual_regions(
            &input.to_string_lossy(),
            vec![region(1, 0.1, 0.1, 0.2, 0.2)],
            &session,
        )
        .expect("set");
        let output = dir.path().join(format!(
            "out-{}",
            input.file_name().unwrap().to_string_lossy()
        ));
        let error = apply_redactions(
            request(input, &output, RedactionMode::Reversible),
            "j",
            &session,
        )
        .expect_err("refused");
        assert!(
            matches!(error, RedactifyError::UnsupportedReplacementMode(_)),
            "{error}"
        );
        assert!(!output.exists());
    }
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        names.len(),
        2,
        "inputs only, no output and no recovery file: {names:?}"
    );
}

// MR-6
#[test]
fn a_region_on_another_format_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let session = Session::with_folder(std::env::temp_dir());
    for (name, body) in [
        ("a.txt", "hello"),
        ("a.csv", "a,b\n1,2\n"),
        ("a.json", "{}"),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, body).expect("file");
        let error = set_manual_regions(
            &path.to_string_lossy(),
            vec![region(1, 0.1, 0.1, 0.2, 0.2)],
            &session,
        )
        .expect_err("refused");
        assert!(
            matches!(error, RedactifyError::UnsupportedFileType),
            "{name}: {error}"
        );
    }
    // A rule-driven job on a text file is unaffected by this feature.
    let txt = dir.path().join("b.txt");
    std::fs::write(&txt, "a secret here").expect("file");
    let out = dir.path().join("b-out.txt");
    let session = Session::with_folder(std::env::temp_dir());
    redactify_lib::service::set_rules(vec![literal_rule("secret")], &session).expect("rules");
    apply_redactions(
        request(&txt, &out, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect("runs");
    assert!(!std::fs::read_to_string(&out)
        .expect("out")
        .contains("secret"));
}

// MR-7
#[test]
fn a_pdf_region_removes_the_text_under_it_and_keeps_the_rest() {
    let dir = tempfile::tempdir().expect("dir");
    let (input, output) = (dir.path().join("in.pdf"), dir.path().join("out.pdf"));
    build_pdf(&input, 1);

    // Sanity: the unredacted input holds the text and the red image.
    let (before, picture) = read_pdf_page(&input, 0);
    assert!(before.contains("TOPSECRETWORD") && before.contains("PUBLICWORD"));
    assert_eq!(
        picture.get_pixel(385, 242).0[0],
        255,
        "red image is where the test expects it"
    );

    let session = Session::with_folder(std::env::temp_dir());
    set_manual_regions(
        &input.to_string_lossy(),
        vec![
            // Over TOPSECRETWORD: PDF y 672..720 of 792, x 30..306 of 612.
            region(1, 30.0 / 612.0, 72.0 / 792.0, 276.0 / 612.0, 48.0 / 792.0),
            // Over the left half of the image: x 300..350, y 500..600.
            region(1, 300.0 / 612.0, 192.0 / 792.0, 50.0 / 612.0, 100.0 / 792.0),
        ],
        &session,
    )
    .expect("set");

    let response = apply_redactions(
        request(&input, &output, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect("a PDF job with regions and no rules runs");
    assert_eq!(response.verification.as_ref().map(|v| v.passed), Some(true));

    let (after, picture) = read_pdf_page(&output, 0);
    assert!(
        !after.contains("TOPSECRETWORD"),
        "text under the region is gone"
    );
    assert!(!after.contains("SECRET"), "no fragment of it is left");
    // D-181: the boxed page is now a picture, so its text layer is empty, but
    // PUBLICWORD (x 50.., baseline 400) is still drawn.
    assert!(after.trim().is_empty(), "a boxed page has no text layer");
    assert!(
        any_dark(&picture, (50, 380, 150, 393)),
        "text outside the region is still visible"
    );
    let inside = picture.get_pixel(325, 242).0;
    assert!(
        inside[0] < 40 && inside[1] < 40 && inside[2] < 40,
        "image pixels under the region are black: {inside:?}"
    );
    let outside = picture.get_pixel(385, 242).0;
    assert!(
        outside[0] > 200 && outside[1] < 60 && outside[2] < 60,
        "image pixels outside are kept: {outside:?}"
    );
    let box_over_text = picture.get_pixel(100, 90).0;
    assert!(
        box_over_text[0] < 40,
        "an opaque rectangle covers the region: {box_over_text:?}"
    );
    assert!(input.exists());
}

// MR-7 (a region on a page other than the first)
#[test]
fn a_region_on_page_two_leaves_page_one_alone() {
    let dir = tempfile::tempdir().expect("dir");
    let (input, output) = (dir.path().join("in.pdf"), dir.path().join("out.pdf"));
    build_pdf(&input, 2);
    let session = Session::with_folder(std::env::temp_dir());
    set_manual_regions(
        &input.to_string_lossy(),
        vec![region(
            2,
            30.0 / 612.0,
            72.0 / 792.0,
            276.0 / 612.0,
            48.0 / 792.0,
        )],
        &session,
    )
    .expect("set");
    apply_redactions(
        request(&input, &output, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect("runs");
    let (page_one, _) = read_pdf_page(&output, 0);
    let (page_two, _) = read_pdf_page(&output, 1);
    assert!(page_one.contains("TOPSECRETWORD"), "page 1 is untouched");
    assert!(
        !page_two.contains("PAGETWOTEXT"),
        "page 2's text under the region is gone"
    );
}

// MR-7 (a rotated page: a region is drawn on the page as displayed)
#[test]
fn a_region_on_a_rotated_page_removes_what_is_displayed_under_it() {
    let dir = tempfile::tempdir().expect("dir");
    let (upright, input, output) = (
        dir.path().join("up.pdf"),
        dir.path().join("in.pdf"),
        dir.path().join("out.pdf"),
    );
    build_pdf(&upright, 1);
    let mut doc = Document::load(&upright).expect("load");
    let page_id = *doc.get_pages().get(&1).expect("page");
    if let Ok(Object::Dictionary(page)) = doc.get_object_mut(page_id) {
        page.set("Rotate", 90);
    }
    doc.save(&input).expect("save rotated");

    // Rotated 90 degrees clockwise, TOPSECRETWORD (user x 50.., y 700) is shown
    // at displayed x = 700/792 = 0.884 and y = 50/612 = 0.082 downward.
    let session = Session::with_folder(std::env::temp_dir());
    set_manual_regions(
        &input.to_string_lossy(),
        vec![region(1, 0.86, 0.05, 0.06, 0.25)],
        &session,
    )
    .expect("set");
    let response = apply_redactions(
        request(&input, &output, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect("runs");
    assert_eq!(response.verification.as_ref().map(|v| v.passed), Some(true));
    let (after, picture) = read_pdf_page(&output, 0);
    assert!(
        !after.contains("SECRET"),
        "the text displayed under the box is gone"
    );
    // D-181: the page is a picture; the box (displayed x 0.86..0.92, y 0.05..0.30)
    // is black in it.
    assert!(after.trim().is_empty(), "a boxed page has no text layer");
    let (w, h) = (picture.width() as f64, picture.height() as f64);
    let inside = picture.get_pixel((0.89 * w) as u32, (0.15 * h) as u32).0;
    assert!(
        inside[0] < 40 && inside[1] < 40 && inside[2] < 40,
        "{inside:?}"
    );
}

// MR-7 (regression: replacing a removed letter with one narrow space slid the
// rest of the line left into the box; found on a real document)
#[test]
fn text_after_a_removed_word_stays_where_it_was() {
    let dir = tempfile::tempdir().expect("dir");
    let (input, output) = (dir.path().join("in.pdf"), dir.path().join("out.pdf"));
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    // Helvetica widths for codes 32..=90; the app sizes the replacement spaces from /Widths.
    let widths: Vec<Object> = (32u32..=90)
        .map(|c| match c as u8 as char {
            ' ' => 278,
            'A' | 'B' | 'E' | 'S' => 667,
            'C' | 'R' => 722,
            'T' => 611,
            _ => 600,
        })
        .map(Object::from)
        .collect();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "FirstChar" => 32, "LastChar" => 90, "Widths" => widths,
    });
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"BT /F1 14 Tf 1 0 0 1 50 600 Tm (AAAA SECRET BBBB) Tj ET".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "Contents" => content,
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1 }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(&input).expect("pdf");

    let left_of_b = |path: &Path| -> Vec<f32> {
        let pdfium = library().expect("PDFium");
        let document = pdfium.load_pdf_from_file(path, None).expect("opens");
        let page = document.pages().get(0).expect("page");
        let text = page.text().expect("text");
        text.chars()
            .iter()
            .filter(|c| c.unicode_char() == Some('B'))
            .map(|c| c.loose_bounds().expect("bounds").left().value)
            .collect()
    };
    let before = left_of_b(&input);
    assert_eq!(before.len(), 4);

    let session = Session::with_folder(std::env::temp_dir());
    // SECRET sits at about x 91.3..148.1 pt (next B at 152), baseline 600 (top-down y 192).
    set_manual_regions(
        &input.to_string_lossy(),
        vec![region(
            1,
            91.5 / 612.0,
            177.0 / 792.0,
            58.0 / 612.0,
            20.0 / 792.0,
        )],
        &session,
    )
    .expect("set");
    apply_redactions(
        request(&input, &output, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect("runs");

    // D-181: the page is a picture, so there are no text positions to compare.
    // The box is black and BBBB (x 152.., baseline 600) is still drawn.
    let (text, picture) = read_pdf_page(&output, 0);
    assert!(!text.contains("SECRET"), "{text:?}");
    let inside = picture.get_pixel(120, 187).0;
    assert!(
        inside[0] < 40 && inside[1] < 40 && inside[2] < 40,
        "{inside:?}"
    );
    assert!(
        any_dark(&picture, (153, 180, 200, 193)),
        "BBBB is still drawn"
    );
}

/// Whether any pixel in `(x0, y0, x1, y1)` is dark.
fn any_dark(picture: &image::RgbaImage, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> bool {
    (y0..y1).any(|y| (x0..x1).any(|x| picture.get_pixel(x, y).0[..3].iter().all(|&c| c < 100)))
}

/// F44: the output check reads a drawn box in the displayed (crop) box, the
/// same space the preview and the removal use. Text drawn black on a black
/// bar passes the pixel check, so only the text check can catch it.
#[test]
fn the_output_check_finds_text_under_a_box_on_a_cropped_page() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cropped.pdf");
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let body = "0 g 100 100 300 400 re f BT /F1 14 Tf 1 0 0 1 110 470 Tm (HIDDENWORD) Tj ET";
    let content = doc.add_object(Stream::new(dictionary! {}, body.as_bytes().to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "CropBox" => vec![100.into(), 100.into(), 400.into(), 500.into()],
        "Contents" => content,
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
        ),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(&path).expect("pdf");

    let check =
        redactify_lib::formats::regions::check_output(&path, &[region(1, 0.0, 0.0, 0.5, 0.1)])
            .expect("check runs");
    assert_eq!(check.unchecked, None, "PDFium must be available");
    assert_eq!(
        check.failed,
        vec![1],
        "the text under the box must be found"
    );
}

/// F31 (D-181): a page with a drawn box ships as a picture of itself, so a
/// vector drawing or an inline image under the box is gone from the file, not
/// only covered. Read back with lopdf and PDFium.
#[test]
fn a_boxed_pdf_page_keeps_no_drawing_or_inline_image_under_the_box() {
    let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
    let input = dir.path().join("drawn.pdf");
    let output = dir.path().join("drawn-out.pdf");
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let body: &[u8] = b"1 0 0 rg 100 600 200 100 re f \
                q 50 0 0 50 400 100 cm BI /W 1 /H 1 /CS /RGB /BPC 8 ID \x00\xff\x00 EI Q";
    let content = doc.add_object(Stream::new(dictionary! {}, body.to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "Contents" => content,
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
        ),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(&input).expect("pdf");

    let session = Session::with_folder(std::env::temp_dir());
    // Over the red drawing (x 100..300, top-down y 92..192) only.
    set_manual_regions(
        &input.to_string_lossy(),
        vec![region(
            1,
            100.0 / 612.0,
            92.0 / 792.0,
            200.0 / 612.0,
            100.0 / 792.0,
        )],
        &session,
    )
    .expect("set");
    let response = apply_redactions(
        request(&input, &output, RedactionMode::Irreversible),
        "j",
        &session,
    )
    .expect("runs");
    assert_eq!(response.verification.as_ref().map(|v| v.passed), Some(true));

    let written = Document::load(&output).expect("opens");
    let page_id = *written.get_pages().get(&1).expect("page 1");
    let stream = written.get_page_content(page_id);
    let stream = String::from_utf8_lossy(&stream);
    assert!(
        !stream.contains(" re") && !stream.contains("BI"),
        "{stream}"
    );

    let (_, picture) = read_pdf_page(&output, 0);
    let under = picture.get_pixel(200, 140).0;
    assert!(
        under[0] < 40 && under[1] < 40,
        "the box is black: {under:?}"
    );
    let image = picture.get_pixel(425, 667).0;
    assert!(
        image[1] > 200 && image[0] < 60,
        "the inline image outside is kept: {image:?}"
    );
}
