//! Requirement: TRD §61.3 (output destinations), §46 (restoration engine).
//!
//! A restore destination given as a bare file name is written beside the
//! redacted document, not in the process working directory (for an installed
//! app, wherever it happened to be launched from).

use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{
    apply_redactions, restore_document, set_rules, RedactionRequest, RestoreRequest, Session,
};

#[test]
fn a_bare_restore_name_is_written_beside_the_redacted_document() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = dir.path().join("source.txt");
    let redacted = dir.path().join("redacted.txt");
    std::fs::write(&input, "the proposal\n").expect("write input");

    let session = Session::with_folder(std::env::temp_dir());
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

    let password = "Correct-Horse-Battery-9";
    apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: redacted.to_string_lossy().to_string(),
            password: Some(password.to_string().into()),
            format_options: Default::default(),
            replacement_mode: None,
            ocr_enabled: false,
            placeholder_config: None,
            residual_warnings_enabled: false,
            residual_name_threshold: 2,
        },
        "job-redact",
        &session,
    )
    .expect("redaction runs");

    // Unique, so a stray file in the working directory cannot satisfy the test.
    let name = format!("restored-{}.txt", std::process::id());
    let response = restore_document(
        RestoreRequest {
            redacted_path: redacted.to_string_lossy().to_string(),
            recovery_path: format!("{}.rcpt", redacted.to_string_lossy()),
            password: password.to_string().into(),
            output_path: name.clone(),
        },
        &session,
    );
    let stray = std::path::Path::new(&name);
    let went_to_working_directory = stray.exists();
    if went_to_working_directory {
        std::fs::remove_file(stray).expect("remove the stray file");
    }
    response.expect("restore runs");

    assert!(!went_to_working_directory);
    assert_eq!(
        std::fs::read_to_string(dir.path().join(&name)).expect("restored file"),
        "the proposal\n"
    );
}
