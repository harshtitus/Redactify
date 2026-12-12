//! TRD 1.4 section 63.3, cases 11, 14, 15 and 16 (DEV-27, D-108; 15 and 16 amended by
//! D-128), through the real DOCX, XLSX and PPTX adapters and the format gate. Synthetic documents only.

use std::io::Write as _;
use std::path::Path;

use redactify_lib::formats::select_adapter;
use redactify_lib::models::DocumentLocation;
use redactify_lib::placeholder::{
    PlaceholderConfig, PlaceholderEntity, PlaceholderMapping, PlaceholderOccurrence,
};
use redactify_lib::reconciliation::{analyse, PlaceholderStatus};
use redactify_lib::recovery::{DocumentIdentity, RecoveryMode, RecoveryPayload};
use redactify_lib::RedactifyError;

const TAG: &str = "[RDT-PERSON-0001]";

fn write_docx(path: &Path, body: &str) {
    let file = std::fs::File::create(path).expect("create");
    let mut writer = zip::ZipWriter::new(file);
    let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    writer
        .start_file("[Content_Types].xml", options)
        .expect("member");
    writer
        .write_all(b"<?xml version=\"1.0\"?><Types/>")
        .expect("types");
    writer
        .start_file("word/document.xml", options)
        .expect("member");
    writer
        .write_all(
            format!("<?xml version=\"1.0\"?><w:document><w:body>{body}</w:body></w:document>")
                .as_bytes(),
        )
        .expect("document");
    writer.finish().expect("finish");
}

fn payload() -> RecoveryPayload {
    RecoveryPayload {
        format_version: redactify_lib::recovery::REHYDRATION_PAYLOAD_VERSION,
        recovery_mode: RecoveryMode::RehydrationCapable,
        recovery_id: Some("recovery-1".to_string()),
        placeholder_configuration: Some(PlaceholderConfig::default()),
        placeholder_mapping: Some(PlaceholderMapping {
            mapping_id: "mapping-1".to_string(),
            document_id: "document-1".to_string(),
            entities: vec![PlaceholderEntity {
                entity_id: "entity-1".to_string(),
                placeholder: TAG.to_string(),
                category: "PERSON".to_string(),
                original_value: "Ana".to_string(),
                occurrences: vec![PlaceholderOccurrence {
                    occurrence_id: "occurrence-1".to_string(),
                    location: DocumentLocation::TextOffset { start: 0, end: 0 },
                    segment_id: "s1".to_string(),
                    original_context_hash: None,
                    original_text: None,
                }],
            }],
            mapping_version: redactify_lib::placeholder::MAPPING_VERSION,
        }),
        format_metadata: None,
        document: DocumentIdentity {
            document_id: Some("document-1".to_string()),
            original_filename: "in.docx".to_string(),
            original_format: "docx".to_string(),
            original_sha256: "0".repeat(64),
            redacted_sha256: "0".repeat(64),
        },
        redactions: Vec::new(),
        job_nonce: None,
        residual_warnings: None,
        rehydration: None,
        original_parts: None,
    }
}

fn status_in_docx(body: &str) -> PlaceholderStatus {
    let directory = tempfile::tempdir().expect("temp");
    let path = directory.path().join("returned.docx");
    write_docx(&path, body);
    let mut adapter = select_adapter(&path).expect("adapter");
    adapter.open().expect("open");
    let report = analyse(
        &adapter.segments(),
        &adapter.unsupported_content(),
        &payload(),
    )
    .expect("analyse");
    report
        .results
        .iter()
        .find(|r| r.placeholder == TAG)
        .expect("result")
        .status
}

#[test]
fn case_11_a_tag_split_across_text_runs_is_an_exact_match() {
    // The external tool split the tag over three runs with different
    // formatting; the adapter reads the paragraph's text as one.
    let body =
        "<w:p><w:r><w:t>Signed [RDT-</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>PERSON</w:t></w:r>\
                <w:r><w:t>-0001] today</w:t></w:r></w:p>";
    assert_eq!(status_in_docx(body), PlaceholderStatus::ExactMatch);
}

#[test]
fn case_14_a_tag_moved_into_a_table_cell_is_an_exact_match() {
    let body = format!(
        "<w:p><w:r><w:t>Intro.</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc>\
         <w:tc><w:p><w:r><w:t>{TAG}</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"
    );
    assert_eq!(status_in_docx(&body), PlaceholderStatus::ExactMatch);
}

/// Reconcile a package whose members are `members`, returned as `name`.
fn status_in_package(name: &str, members: &[(&str, String)]) -> PlaceholderStatus {
    let directory = tempfile::tempdir().expect("temp");
    let path = directory.path().join(name);
    let file = std::fs::File::create(&path).expect("create");
    let mut writer = zip::ZipWriter::new(file);
    let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    for (member, body) in members {
        writer.start_file(*member, options).expect("member");
        writer.write_all(body.as_bytes()).expect("body");
    }
    writer.finish().expect("finish");
    let mut adapter = select_adapter(&path).expect("adapter");
    adapter.open().expect("open");
    let report = analyse(
        &adapter.segments(),
        &adapter.unsupported_content(),
        &payload(),
    )
    .expect("analyse");
    report
        .results
        .iter()
        .find(|r| r.placeholder == TAG)
        .expect("result")
        .status
}

#[test]
fn case_15_a_tag_moved_to_another_spreadsheet_cell_is_an_exact_match() {
    // D-128: spreadsheets are rated for rehydration; a tag is found wherever
    // the external tool moved it.
    let members = [
        ("[Content_Types].xml", "<?xml version=\"1.0\"?><Types/>".to_string()),
        ("xl/workbook.xml", "<workbook/>".to_string()),
        ("xl/sharedStrings.xml", format!("<sst><si><t>Name</t></si><si><t>{TAG}</t></si></sst>")),
        ("xl/worksheets/sheet1.xml", "<worksheet><sheetData><row r=\"9\"><c r=\"Z9\" t=\"s\"><v>1</v></c></row></sheetData></worksheet>".to_string()),
    ];
    assert_eq!(
        status_in_package("returned.xlsx", &members),
        PlaceholderStatus::ExactMatch
    );
}

#[test]
fn case_16_a_tag_moved_to_another_slide_is_an_exact_match() {
    let slide = |text: &str| {
        format!("<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>")
    };
    let members = [
        (
            "[Content_Types].xml",
            "<?xml version=\"1.0\"?><Types/>".to_string(),
        ),
        ("ppt/presentation.xml", "<p:presentation/>".to_string()),
        ("ppt/slides/slide1.xml", slide("Intro")),
        ("ppt/slides/slide2.xml", slide(&format!("Signed {TAG}"))),
    ];
    assert_eq!(
        status_in_package("returned.pptx", &members),
        PlaceholderStatus::ExactMatch
    );
}

#[test]
fn an_image_is_still_refused_before_it_is_opened_and_a_pdf_is_accepted() {
    // PDF is rated since D-138; images stay unrated (DEF-15 remainder).
    let error = redactify_lib::restoration::ensure_rehydration_path(Path::new("returned.png"))
        .expect_err("png");
    assert!(matches!(
        error,
        RedactifyError::RehydrationFormatNotSupported
    ));
    assert!(redactify_lib::restoration::ensure_rehydration_path(Path::new("returned.pdf")).is_ok());
}
