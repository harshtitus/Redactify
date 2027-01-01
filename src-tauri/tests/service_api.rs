//! Requirement: TRD §3.2 (the service layer).
//!
//! The application service must be usable WITHOUT the Tauri runtime.
//!
//! The four-layer architecture's whole point is that the GUI, and any future
//! CLI or local API, call one shared application service (`redactify_lib::service`).
//! This test is that proof: it drives the complete workflow — open, set rules,
//! scan, preview, redact reversibly, verify, restore, cancel an unknown job —
//! through the service functions only, from outside the crate, with no Tauri
//! state and no webview. It also pins the permission model: a path outside the
//! session's authorised root must be refused exactly as it is over IPC.

use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{
    apply_redactions, cancel_job, get_document_preview, open_document, restore_document,
    scan_document, set_rules, verify_redaction, RedactionRequest, RestoreRequest, Session,
};

fn rule(pattern: &str) -> RedactionRule {
    RedactionRule {
        id: "rule-secret".to_string(),
        name: "secret".to_string(),
        pattern: pattern.to_string(),
        match_type: MatchType::Literal,
        case_sensitive: false,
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

#[test]
fn the_service_drives_a_full_reversible_workflow_without_the_gui() {
    let directory = tempfile::tempdir().expect("temp directory");
    let root = directory.path();

    let input = root.join("notes.txt");
    std::fs::write(&input, "The access key is hunter2 and the total is 42.\n")
        .expect("write the input");

    // A fresh session with the directory the "picker" authorised. This is the
    // permission state the GUI holds; a CLI would hold the same one.
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root mutex") = Some(root.to_path_buf());

    // 1. Open and inspect.
    let opened = open_document(input.to_str().expect("utf-8"), &session).expect("open");
    assert_eq!(opened.file_type, "txt");
    assert!(opened.segment_count >= 1);

    // 2. Configure rules through the service.
    let ids = set_rules(vec![rule("hunter2")], &session).expect("set rules");
    assert_eq!(ids, vec!["rule-secret".to_string()]);

    // 3. Scan: matches without writing anything. The scan's job id is left
    //    to the caller to allocate (the GUI names the redaction job), so the
    //    service itself only fills the matches and warnings.
    let scan = scan_document(input.to_str().expect("utf-8"), "job-1", &session).expect("scan");
    assert_eq!(scan.matches.len(), 1);

    // 4. Preview the source through the service.
    let preview =
        get_document_preview(Some(input.to_str().expect("utf-8")), &session).expect("preview");
    assert!(!preview.segments.is_empty());

    // 5. Redact reversibly.
    let output = root.join("notes-redacted.txt");
    let response = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: Some("correct-horse-battery".into()),
            format_options: Default::default(),
            replacement_mode: None,
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-1",
        &session,
    )
    .expect("redaction");
    assert_eq!(response.match_count, 1);
    assert_eq!(response.status, "Completed");
    let verification = response.verification.expect("verified");
    assert!(verification.passed, "{verification:?}");

    // 6. Verify the output independently through the service.
    let report =
        verify_redaction(output.to_str().expect("utf-8"), "job-1", &session).expect("verify");
    assert!(report.passed, "{report:?}");

    // 7. Restore from the container the run wrote beside the output.
    let container = output.with_extension("txt.rcpt");
    assert!(container.is_file(), "the container must exist");
    let restored_path = root.join("notes-restored.txt");
    let restored = restore_document(
        RestoreRequest {
            redacted_path: output.to_string_lossy().to_string(),
            recovery_path: container.to_string_lossy().to_string(),
            password: "correct-horse-battery".into(),
            output_path: restored_path.to_string_lossy().to_string(),
        },
        &session,
    )
    .expect("restore");
    assert_eq!(restored.restored_count, 1);
    let text = std::fs::read_to_string(&restored_path).expect("read restored");
    assert_eq!(text, "The access key is hunter2 and the total is 42.\n");

    // 8. Cancelling an unknown job reports absence rather than erroring, so a
    // GUI that lost track of its jobs cannot break.
    assert!(!cancel_job("no-such-job", &session).expect("cancel"));
}

/// The permission model transfers unchanged: a path outside the authorised
/// root is refused by the service itself, not by the GUI.
#[test]
fn the_service_refuses_a_path_outside_the_authorised_root() {
    let directory = tempfile::tempdir().expect("temp directory");
    let inside = directory.path().join("inside.txt");
    std::fs::write(&inside, "x").expect("write");

    let other = tempfile::tempdir().expect("other directory");
    let outside = other.path().join("outside.txt");
    std::fs::write(&outside, "x").expect("write");

    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root mutex") = Some(directory.path().to_path_buf());

    let error = open_document(outside.to_str().expect("utf-8"), &session)
        .expect_err("a path outside the root must be refused");
    assert!(
        error
            .to_string()
            .contains("outside the authorised directory"),
        "the error must name the permission: {error}"
    );
}
