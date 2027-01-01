//! TRD 43.4: a reversible job on a scanned (image-only) PDF restores the original
//! byte for byte.

use lopdf::{dictionary, Document, Object, Stream};
use redactify_lib::commands::recovery::{restore_document_impl, RestoreRequest};
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{apply_redactions, set_rules, RedactionRequest, Session};

const PASSWORD: &str = "Correct-Horse-Battery-9";

/// A one-page PDF whose only content is a picture of `text`.
fn write_scanned_pdf(destination: &std::path::Path, text: &str) {
    use pdfium_render::prelude::*;
    let pdfium = redactify_lib::formats::pdf_rehydrate::library().expect("PDFium");
    let mut source = pdfium.create_new_pdf().expect("document");
    let font = source.fonts_mut().helvetica();
    let mut page = source
        .pages_mut()
        .create_page_at_end(PdfPagePaperSize::Custom(
            PdfPoints::new(400.0),
            PdfPoints::new(80.0),
        ))
        .expect("page");
    page.objects_mut()
        .create_text_object(
            PdfPoints::new(20.0),
            PdfPoints::new(28.0),
            text,
            font,
            PdfPoints::new(30.0),
        )
        .expect("text");
    let bitmap = page
        .render_with_config(&PdfRenderConfig::new().set_target_width(1600))
        .expect("rendered");
    let (width, height) = (i64::from(bitmap.width()), i64::from(bitmap.height()));
    let rgb: Vec<u8> = bitmap
        .as_raw_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();

    let mut pdf = Document::with_version("1.5");
    let pages_id = pdf.new_object_id();
    let image = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => width, "Height" => height,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        },
        rgb,
    ));
    let content = pdf.add_object(Stream::new(
        dictionary! {},
        b"q 400 0 0 80 0 0 cm /Im0 Do Q".to_vec(),
    ));
    let page = pdf.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), 400.into(), 80.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
    });
    pdf.objects.insert(
        pages_id,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
        ),
    );
    let catalog = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    pdf.trailer.set("Root", catalog);
    pdf.compress();
    pdf.save(destination).expect("saved");
}

#[test]
fn a_reversible_scanned_pdf_job_restores_the_original_exactly() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = dir.path().join("scan.pdf");
    let output = dir.path().join("redacted.pdf");
    let restored = dir.path().join("restored.pdf");
    write_scanned_pdf(&input, "Our proposal is ready");

    let session = Session::with_folder(std::env::temp_dir());
    set_rules(
        vec![RedactionRule {
            id: "r".to_string(),
            name: "r".to_string(),
            pattern: "proposal".to_string(),
            match_type: MatchType::Literal,
            enabled: true,
            category: RuleCategory::Custom,
            ..Default::default()
        }],
        &session,
    )
    .expect("rules");

    let response = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[RDT]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: Some(redactify_lib::crypto::Secret::from(PASSWORD.to_string())),
            format_options: Default::default(),
            replacement_mode: None,
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: false,
            residual_name_threshold: 2,
        },
        "job-scan",
        &session,
    )
    .expect("job runs");
    assert_eq!(response.match_count, 1);
    let original = std::fs::read(&input).expect("input");
    assert_ne!(std::fs::read(&output).expect("output"), original);

    let result = restore_document_impl(
        RestoreRequest {
            redacted_path: output.to_string_lossy().to_string(),
            recovery_path: redactify_lib::recovery::job_container_path(&output)
                .to_string_lossy()
                .to_string(),
            password: PASSWORD.into(),
            output_path: restored.to_string_lossy().to_string(),
        },
        &session,
    )
    .expect("restore");
    assert_eq!(result.restored_count, 1);
    assert_eq!(result.parts.images_restored, 1);
    assert_eq!(std::fs::read(&restored).expect("restored"), original);
}
