//! Regenerate `test-1.pdf` from `test.pdf` exactly the way the GUI does for an
//! irreversible labelled job.
//!
//! The rules and options mirror what `commands::redaction::apply_redactions`
//! resolves: two custom literal rules (`total`, `proposal`), case-insensitive,
//! `whole_word` off, `Labelled` mode with the `REDACTED` prefix, irreversible.
//!
//! Run with:
//!   cargo run --release --example regenerate_test1

use std::path::PathBuf;

use redactify_lib::engine::pipeline::{run_pipeline, CancelToken, PipelineOptions};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionRule, RuleCategory};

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
    // Resolved from the crate's own location rather than an absolute path: a
    // hardcoded `C:\Users\<user>\...` made this example unrunnable on any other
    // machine. `regenerate_test1_docx` resolves its paths the same way.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the repository root")
        .to_path_buf();
    let source = root.join("test.pdf");
    // Both are overridable so an alternative configuration can be measured
    // without editing this file: REDACTIFY_OUT (path) and REDACTIFY_PREFIX
    // (the labelled tag prefix; empty produces the short `[<LABEL>-<NNNN>]`
    // form, where the label is the rule's coarse semantic category).
    let output = std::env::var("REDACTIFY_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("test-1.pdf"));
    // `REDACTIFY_PREFIX=NONE` means the empty prefix, which writes the short
    // `[<LABEL>-<NNNN>]` form.
    // A sentinel is needed because PowerShell 5.1 DELETES an environment
    // variable when it is assigned an empty string, so an empty value cannot be
    // passed that way.
    let prefix = match std::env::var("REDACTIFY_PREFIX").as_deref() {
        Ok("NONE") => String::new(),
        Ok(value) => value.to_string(),
        Err(_) => "REDACTED".to_string(),
    };

    let rules = [rule("rule-1", "total"), rule("rule-2", "proposal")];
    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Labelled { prefix },
        reversible: false,
        sanitise_metadata: true,
        ..Default::default()
    };

    let outcome = run_pipeline(&source, &output, &rules, &options, &CancelToken::new())
        .expect("pipeline should succeed");

    println!("replacements={}", outcome.replacement_count);
    println!("written_tags={}", outcome.written_tags.len());
    if let Some(v) = &outcome.verification {
        println!(
            "verification passed={} remaining={} metadata_checked={} raw_checked={} warnings={}",
            v.passed,
            v.remaining_matches,
            v.metadata_checked,
            v.raw_content_checked,
            v.warnings.len()
        );
        for warning in &v.warnings {
            println!("warning: {}", warning.message);
        }
    }
    println!("output={}", output.display());
}
