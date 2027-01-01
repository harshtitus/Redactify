//! TRD 1.4 section 53 (DEV-3): the session keeps no
//! decrypted recovery mapping after a job, and "Save Recovery File" copies the
//! job's own container after the job's password has opened it.
//!
//! Driven through the service (command path), with synthetic text only.

use redactify_lib::commands::document::Session;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{
    apply_redactions, create_recovery_file, open_document, set_rules, RedactionRequest,
};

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

/// Run one reversible job and return (root, output, session).
fn reversible_job() -> (tempfile::TempDir, std::path::PathBuf, Session) {
    let directory = tempfile::tempdir().expect("temp directory");
    let root = directory.path().to_path_buf();
    let input = root.join("notes.txt");
    std::fs::write(&input, "The access key is hunter2 today.\n").expect("write the input");

    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root mutex") = Some(root.clone());
    open_document(input.to_str().expect("utf-8"), &session).expect("open");
    set_rules(vec![rule("hunter2")], &session).expect("set rules");

    let output = root.join("notes-redacted.txt");
    apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: Some(PASSWORD.into()),
            format_options: Default::default(),
            replacement_mode: None,
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-dev3",
        &session,
    )
    .expect("redaction");
    (directory, output, session)
}

#[test]
fn save_recovery_file_copies_the_jobs_own_container() {
    let (directory, output, session) = reversible_job();
    let own = output.with_extension("txt.rcpt");
    // Resolved, as the app resolves paths: the temp folder is a short 8.3 name on
    // CI's Windows machines and a symlink on macOS.
    let copy = dunce::canonicalize(directory.path())
        .expect("resolved")
        .join("copy.rcpt");

    let written = create_recovery_file(
        output.to_str().expect("utf-8"),
        copy.to_str().expect("utf-8"),
        PASSWORD,
        &session,
    )
    .expect("the copy is written");

    assert_eq!(std::path::PathBuf::from(written), copy);
    assert_eq!(
        std::fs::read(&own).expect("own container"),
        std::fs::read(&copy).expect("copy"),
        "the copy is the job's container, byte for byte"
    );
}

#[test]
fn a_wrong_password_writes_nothing() {
    let (directory, output, session) = reversible_job();
    let copy = directory.path().join("copy.rcpt");

    let error = create_recovery_file(
        output.to_str().expect("utf-8"),
        copy.to_str().expect("utf-8"),
        "not-the-job-password",
        &session,
    )
    .expect_err("the password does not open the container");

    assert_eq!(error.code(), "AUTHENTICATION_FAILED");
    assert!(!copy.exists(), "nothing is written on a wrong password");
}

#[test]
fn an_existing_file_is_never_overwritten() {
    let (directory, output, session) = reversible_job();
    let copy = directory.path().join("copy.rcpt");
    std::fs::write(&copy, b"another job's container").expect("write");

    create_recovery_file(
        output.to_str().expect("utf-8"),
        copy.to_str().expect("utf-8"),
        PASSWORD,
        &session,
    )
    .expect_err("an existing file is refused");

    assert_eq!(
        std::fs::read(&copy).expect("read"),
        b"another job's container"
    );
}

#[test]
fn without_the_jobs_container_there_is_nothing_to_save() {
    let (directory, output, session) = reversible_job();
    std::fs::remove_file(output.with_extension("txt.rcpt")).expect("remove");
    let copy = directory.path().join("copy.rcpt");

    let error = create_recovery_file(
        output.to_str().expect("utf-8"),
        copy.to_str().expect("utf-8"),
        PASSWORD,
        &session,
    )
    .expect_err("no mapping is kept to rebuild one from");

    assert_eq!(error.code(), "INVALID_RECOVERY_FILE");
    assert!(!copy.exists());
}
