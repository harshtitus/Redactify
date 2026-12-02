//! TRD 1.4 section 70.1: `GENERAL` means a verification step could not run, and
//! the interface reads it as FAILED. An informational notice about a job that
//! verified cleanly must therefore not carry that code.

use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{
    verification_warning_code, MatchType, RedactionMode, RedactionRule, RuleCategory,
    VerificationReport,
};
use redactify_lib::service::{apply_redactions, set_rules, RedactionRequest, Session};

/// A PNG of `text` drawn large and plain, made by rendering a one-line PDF page.
/// Images are the formats not rated for rehydration, and they need OCR to read.
fn write_png_with_text(destination: &std::path::Path, text: &str) {
    use pdfium_render::prelude::*;
    let pdfium = redactify_lib::formats::pdf_rehydrate::library().expect("PDFium");
    let mut document = pdfium.create_new_pdf().expect("document");
    let font = document.fonts_mut().helvetica();
    let mut page = document
        .pages_mut()
        .create_page_at_end(PdfPagePaperSize::Custom(PdfPoints::new(400.0), PdfPoints::new(80.0)))
        .expect("page");
    page.objects_mut()
        .create_text_object(PdfPoints::new(20.0), PdfPoints::new(28.0), text, font, PdfPoints::new(30.0))
        .expect("text");
    let bitmap = page
        .render_with_config(&PdfRenderConfig::new().set_target_width(1600))
        .expect("rendered");
    let (width, height) = (bitmap.width() as u32, bitmap.height() as u32);
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for pixel in bitmap.as_raw_bytes().chunks_exact(4) {
        rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
    }
    image::RgbImage::from_raw(width, height, rgb).expect("pixels").save(destination).expect("png");
}

fn run(name: &str, content: &str, mode: RedactionMode) -> VerificationReport {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = dir.path().join(name);
    let output = dir.path().join(format!("out-{name}"));
    if name.ends_with(".png") {
        write_png_with_text(&input, content);
    } else {
        std::fs::write(&input, content).expect("write input");
    }

    let session = Session::default();
    set_rules(
        vec![RedactionRule {
            id: "rule-1".to_string(),
            name: "proposal".to_string(),
            pattern: "proposal".to_string(),
            match_type: MatchType::Literal,
            enabled: true,
            category: RuleCategory::Custom,
            ..Default::default()
        }],
        &session,
    )
    .expect("rules accepted");

    let password = matches!(mode, RedactionMode::Reversible)
        .then(|| redactify_lib::crypto::Secret::from("Correct-Horse-Battery-9".to_string()));
    apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password,
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "REDACTED".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: false,
            residual_name_threshold: 2,
        },
        "job-notice",
        &session,
    )
    .expect("job runs")
    .verification
    .expect("report")
}

fn assert_notice(report: &VerificationReport, fragment: &str) {
    assert_eq!(report.remaining_matches, 0);
    assert!(report.passed, "the job itself verifies cleanly");
    let notice = report
        .warnings
        .iter()
        .find(|warning| warning.message.contains(fragment))
        .expect("the notice is still reported");
    assert_eq!(notice.code, verification_warning_code::NOTICE);
    assert!(report
        .warnings
        .iter()
        .all(|warning| warning.code != verification_warning_code::GENERAL));
}

#[test]
fn unrated_rehydration_format_is_a_notice_not_a_failed_step() {
    let report = run("a.png", "proposal", RedactionMode::Reversible);
    assert_notice(&report, "not rated for rehydration");
}

#[test]
fn existing_tag_text_is_a_notice_not_a_failed_step() {
    let report = run(
        "b.txt",
        "proposal [REDACTED-ENTITY-0001]\n",
        RedactionMode::Irreversible,
    );
    assert_notice(&report, "tag-shaped");
}
