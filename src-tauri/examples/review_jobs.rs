//! Run one redaction job through the COMMAND PATH, for the review harness.
//!
//! `commands::redaction::apply_redactions_impl` is the path the GUI uses. The
//! older `regenerate_test1` example calls `run_pipeline` directly, which
//! bypasses the replacement-mode plumbing and produces a different document, so
//! this example exists to reproduce a job honestly.
//!
//! Two literal rules (`proposal`, `total`), case-insensitive, `whole_word` off,
//! `Labelled` mode with the default `REDACTED` prefix, irreversible.
//!
//! Input and output come from the environment so one binary covers every
//! fixture:
//!   REDACTIFY_IN   - source document
//!   REDACTIFY_OUT  - destination document
//!
//! Run with:
//!   $env:REDACTIFY_IN="..."; $env:REDACTIFY_OUT="..."; cargo run --example review_jobs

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
    let input = PathBuf::from(std::env::var("REDACTIFY_IN").expect("REDACTIFY_IN must be set"));
    let output = PathBuf::from(std::env::var("REDACTIFY_OUT").expect("REDACTIFY_OUT must be set"));
    assert!(input.is_file(), "no such input: {}", input.display());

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
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "REDACTED".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-review",
        &session,
    );

    match response {
        Ok(response) => {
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
        Err(error) => {
            println!("error={:?}", error);
            std::process::exit(1);
        }
    }
}
