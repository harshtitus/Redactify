//! TRD 1.4 sections 37.5 and 38.3 (DEV-15): a labelled
//! reversible job in an unrated format writes a standard container and says
//! so; in a rated format it is rehydration-capable. Command path, synthetic data.

use redactify_lib::commands::document::Session;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{apply_redactions, open_document, set_rules, RedactionRequest};

const PASSWORD: &str = "correct-horse-battery";

fn rule(pattern: &str) -> RedactionRule {
    RedactionRule {
        id: "rule-secret".to_string(),
        name: "secret".to_string(),
        pattern: pattern.to_string(),
        match_type: MatchType::Literal,
        case_sensitive: true,
        whole_word: false,
        enabled: true,
        replacement: None,
        category: RuleCategory::Custom,
        priority: 0,
        confidence: None,
        label: None,
        ..Default::default()
    }
}

use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::recovery::{read_recovery_file, RecoveryMode};

fn run(name: &str, body: &str) -> (RecoveryMode, Vec<String>) {
    run_bytes(name, body.as_bytes())
}

fn run_bytes(name: &str, body: &[u8]) -> (RecoveryMode, Vec<String>) {
    let directory = tempfile::tempdir().expect("temp directory");
    let input = directory.path().join(name);
    std::fs::write(&input, body).expect("write the input");
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root mutex") = Some(directory.path().to_path_buf());
    open_document(input.to_str().expect("utf-8"), &session).expect("open");
    set_rules(vec![rule("hunter2")], &session).expect("set rules");
    let ext = input.extension().unwrap().to_string_lossy().to_string();
    let output = directory.path().join(format!("out.{ext}"));
    let response = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[RDT]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: Some(PASSWORD.into()),
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-dev15",
        &session,
    )
    .expect("the job runs");
    let payload = read_recovery_file(&output.with_extension(format!("{ext}.rcpt")), PASSWORD)
        .expect("container");
    let warnings = response
        .verification
        .expect("a report")
        .warnings
        .iter()
        .map(|warning| format!("{warning:?}"))
        .collect();
    (payload.recovery_mode, warnings)
}

/// A one-page PDF drawing `text`.
fn pdf_bytes(text: &str) -> Vec<u8> {
    use lopdf::{Dictionary, Document, Object};
    let mut document = Document::with_version("1.7");
    let stream = format!("BT /F1 12 Tf 1 0 0 1 40 750 Tm ({text}) Tj ET");
    let content_id =
        document.add_object(lopdf::Stream::new(Dictionary::new(), stream.into_bytes()));
    let mut page = Dictionary::new();
    page.set("Type", Object::Name(b"Page".to_vec()));
    page.set(
        "MediaBox",
        Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
    );
    page.set("Contents", Object::Reference(content_id));
    let page_id = document.add_object(page);
    let mut pages = Dictionary::new();
    pages.set("Type", Object::Name(b"Pages".to_vec()));
    pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
    pages.set("Count", Object::Integer(1));
    let pages_id = document.add_object(pages);
    if let Ok(Object::Dictionary(page)) = document.get_object_mut(page_id) {
        page.set("Parent", Object::Reference(pages_id));
    }
    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", Object::Reference(pages_id));
    let catalog_id = document.add_object(catalog);
    document.trailer.set("Root", Object::Reference(catalog_id));
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

/// A minimal PPTX with one slide holding `text` (rated since TRD 37.5).
fn pptx_bytes(text: &str) -> Vec<u8> {
    use std::io::Write;
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default();
        let slide = format!(
            "<p:sld xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"
        );
        for (name, body) in [
            (
                "[Content_Types].xml",
                "<?xml version=\"1.0\"?><Types/>".to_string(),
            ),
            ("ppt/presentation.xml", "<p:presentation/>".to_string()),
            ("ppt/slides/slide1.xml", slide),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    }
    buffer.into_inner()
}

#[test]
fn a_labelled_reversible_pdf_job_is_rehydration_capable() {
    // PDF is rated since TRD 37.5 (it was the unrated example until then).
    let (mode, warnings) = run_bytes("report.pdf", &pdf_bytes("The key is hunter2."));
    assert_eq!(mode, RecoveryMode::RehydrationCapable);
    assert!(
        !warnings
            .iter()
            .any(|w| w.contains("not rated for rehydration")),
        "{warnings:?}"
    );
}

#[test]
fn a_labelled_reversible_pptx_job_is_rehydration_capable() {
    let (mode, warnings) = run_bytes("slides.pptx", &pptx_bytes("The key is hunter2."));
    assert_eq!(mode, RecoveryMode::RehydrationCapable);
    assert!(
        !warnings
            .iter()
            .any(|w| w.contains("not rated for rehydration")),
        "{warnings:?}"
    );
}

#[test]
fn a_labelled_reversible_csv_job_is_rehydration_capable() {
    let (mode, warnings) = run("data.csv", "key,value\nsecret,hunter2\n");
    assert_eq!(mode, RecoveryMode::RehydrationCapable);
    assert!(
        !warnings
            .iter()
            .any(|w| w.contains("not rated for rehydration")),
        "{warnings:?}"
    );
}

#[test]
fn a_labelled_reversible_txt_job_is_rehydration_capable() {
    let (mode, warnings) = run("notes.txt", "The key is hunter2.\n");
    assert_eq!(mode, RecoveryMode::RehydrationCapable);
    assert!(
        !warnings
            .iter()
            .any(|w| w.contains("not rated for rehydration")),
        "{warnings:?}"
    );
}
