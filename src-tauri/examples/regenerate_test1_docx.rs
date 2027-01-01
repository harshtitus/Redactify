//! Regenerate `test-1.docx` from `test.docx` exactly the way the GUI does for a
//! reversible labelled job.
//!
//! The rules and options mirror what `commands::redaction::apply_redactions`
//! resolves: two custom literal rules (`total`, `proposal`), case-insensitive,
//! `whole_word` off, `Labelled` mode with the `REDACTED` prefix, reversible with
//! the password the end-to-end test uses.
//!
//! The job goes through `service::apply_redactions`, the command path, NOT
//! `run_pipeline`: a harness that calls the pipeline directly bypasses the
//! replacement-mode plumbing and produces a different document.
//!
//! Run with:
//!   cargo run --example regenerate_test1_docx

use std::path::PathBuf;

use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{apply_redactions, set_rules, RedactionRequest, Session};

fn rule(id: &str, pattern: &str) -> RedactionRule {
    RedactionRule {
        id: id.to_string(),
        name: pattern.to_string(),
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

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the repository root")
        .to_path_buf();
    let source = root.join("test.docx");
    // Overridable so an alternative configuration can be measured without
    // editing this file.
    let output = std::env::var("REDACTIFY_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("test-1.docx"));

    // D-179: the repository root is the chosen folder (inputs and out_review/).
    let session = Session::with_folder(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the repository root")
            .to_path_buf(),
    );
    set_rules(
        vec![rule("rule-1", "total"), rule("rule-2", "proposal")],
        &session,
    )
    .expect("the rules are accepted");

    let response = apply_redactions(
        RedactionRequest {
            document_id: source.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: Some("correct-horse-battery".into()),
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "REDACTED".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-1",
        &session,
    )
    .expect("the job runs");

    println!("matches={}", response.match_count);
    println!("status={}", response.status);
    if let Some(verification) = &response.verification {
        println!(
            "verification passed={} remaining={} warnings={}",
            verification.passed,
            verification.remaining_matches,
            verification.warnings.len()
        );
        for warning in &verification.warnings {
            println!("warning: {}", warning.message);
        }
    }
    println!("output={}", output.display());
}
