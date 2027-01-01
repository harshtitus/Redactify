//! TRD 1.4 section 22 (DEV-4): a reversible job whose
//! recovery file cannot be written leaves no output behind; a job whose
//! verification does not pass keeps its output, marked as not verified.
//!
//! Driven through the service (command path), with synthetic text only.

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

fn request(
    input: &std::path::Path,
    output: &std::path::Path,
    reversible: bool,
) -> RedactionRequest {
    RedactionRequest {
        document_id: input.to_string_lossy().to_string(),
        mode: if reversible {
            RedactionMode::Reversible
        } else {
            RedactionMode::Irreversible
        },
        replacement_tag: "[REDACTED]".to_string(),
        output_path: output.to_string_lossy().to_string(),
        password: reversible.then(|| PASSWORD.into()),
        format_options: Default::default(),
        replacement_mode: None,
        ocr_enabled: true,
        placeholder_config: None,
        residual_warnings_enabled: true,
        residual_name_threshold: 2,
    }
}

fn setup(body: &str) -> (tempfile::TempDir, std::path::PathBuf, Session) {
    let directory = tempfile::tempdir().expect("temp directory");
    let input = directory.path().join("notes.txt");
    std::fs::write(&input, body).expect("write the input");
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root mutex") = Some(directory.path().to_path_buf());
    open_document(input.to_str().expect("utf-8"), &session).expect("open");
    set_rules(vec![rule("hunter2")], &session).expect("set rules");
    (directory, input, session)
}

#[test]
fn a_recovery_file_that_cannot_be_written_takes_the_output_with_it() {
    let (directory, input, session) = setup("The access key is hunter2 today.\n");
    let output = directory.path().join("notes-redacted.txt");
    // A directory where the container should go makes the container write fail.
    std::fs::create_dir(output.with_extension("txt.rcpt")).expect("block the container path");

    apply_redactions(request(&input, &output, true), "job-dev4", &session)
        .expect_err("the job cannot finish without its recovery file");

    assert!(
        !output.exists(),
        "no output is left as if the job had succeeded"
    );
    let stray: Vec<String> = std::fs::read_dir(directory.path())
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.contains("redactify-partial"))
        .collect();
    assert!(stray.is_empty(), "no staging file is left: {stray:?}");
}

#[test]
fn a_finished_job_leaves_no_staging_file() {
    let (directory, input, session) = setup("The access key is hunter2 today.\n");
    let output = directory.path().join("notes-redacted.txt");
    let response = apply_redactions(request(&input, &output, false), "job-dev4b", &session)
        .expect("the job runs");
    assert!(output.is_file());
    assert!(response.verification.expect("a report").passed);
    let mut names: Vec<String> = std::fs::read_dir(directory.path())
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec!["notes-redacted.txt".to_string(), "notes.txt".to_string()]
    );
}
