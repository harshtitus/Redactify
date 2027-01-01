//! Requirement: TRD §29 (PDF processing), §61 (file validation).
//!
//! Encrypted PDFs. A file with an empty open password (restrictions only) opens
//! in any reader, so it must be redacted like any other; before `lopdf` 0.47 it
//! came back "Completed" with nothing matched and every value still inside. A
//! file that needs a password is refused and writes nothing. Synthetic data only.

use std::path::Path;

use lopdf::{Document, EncryptionState, EncryptionVersion, Object, Permissions};
use redactify_lib::formats::select_adapter;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{apply_redactions, set_rules, RedactionRequest, Session};

const SECRET: &str = "TEST_SECRET_ALPHA";

fn encrypted_copy(destination: &Path, user_password: &str) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/pdf/multiple_occurrences.pdf");
    let mut document = Document::load(fixture).expect("fixture loads");
    let id = Object::string_literal("0123456789abcdef");
    document
        .trailer
        .set("ID", Object::Array(vec![id.clone(), id]));
    let state = EncryptionState::try_from(EncryptionVersion::V2 {
        document: &document,
        owner_password: "TEST_OWNER",
        user_password,
        key_length: 128,
        permissions: Permissions::empty(),
    })
    .expect("encryption state");
    document.encrypt(&state).expect("encrypts");
    document.save(destination).expect("saves");
}

fn redact(input: &Path, output: &Path) -> redactify_lib::error::Result<usize> {
    let session = Session::with_folder(std::env::temp_dir());
    set_rules(
        vec![RedactionRule {
            id: "r".to_string(),
            name: "secret".to_string(),
            pattern: SECRET.to_string(),
            match_type: MatchType::Literal,
            enabled: true,
            category: RuleCategory::Custom,
            ..Default::default()
        }],
        &session,
    )?;
    apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: None,
            ocr_enabled: false,
            placeholder_config: None,
            residual_warnings_enabled: false,
            residual_name_threshold: 2,
        },
        "job-encrypted",
        &session,
    )
    .map(|response| response.match_count)
}

#[test]
fn a_restrictions_only_pdf_is_really_redacted() {
    let directory = tempfile::tempdir().expect("temp dir");
    let input = directory.path().join("restricted.pdf");
    let output = directory.path().join("out.pdf");
    encrypted_copy(&input, "");
    assert!(
        !std::fs::read(&input)
            .expect("read")
            .windows(SECRET.len())
            .any(|w| w == SECRET.as_bytes()),
        "the input really is encrypted"
    );

    assert_eq!(redact(&input, &output).expect("the job runs"), 3);

    let mut adapter = select_adapter(&output).expect("adapter");
    adapter.open().expect("opens");
    let text: String = adapter.segments().into_iter().map(|s| s.content).collect();
    assert!(!text.contains(SECRET), "{text:?}");
    assert!(
        text.contains("first") && text.contains("third"),
        "the rest survives"
    );
}

#[test]
fn a_password_protected_pdf_is_refused_and_writes_nothing() {
    let directory = tempfile::tempdir().expect("temp dir");
    let input = directory.path().join("locked.pdf");
    let output = directory.path().join("out.pdf");
    encrypted_copy(&input, "TEST_USER");

    assert!(redact(&input, &output).is_err());
    assert!(!output.exists());
}
