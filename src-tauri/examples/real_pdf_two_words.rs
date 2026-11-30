//! Redact a real document for the words `total` and `proposal` through the
//! same `run_pipeline` entry point the `apply_redactions` command calls, with
//! the GUI's default fixed tag.
//!
//! This was an integration test with the input path hard-coded to one
//! developer's machine; as a cargo test it reached outside the repository on
//! every machine that did not happen to have that path (decision D-39 in
//! docs/IMPLEMENTATION_DECISIONS.md). It is now an example driven entirely by
//! environment, like `review_jobs`:
//!
//!   $env:REDACTIFY_IN = "..."; $env:REDACTIFY_OUT = "...";
//!   cargo run --manifest-path src-tauri/Cargo.toml --example real_pdf_two_words
//!
//! `REDACTIFY_RULES` optionally carries the rules as a JSON array (same shape
//! as the IPC `RedactionRule`: id, pattern, case_sensitive, whole_word,
//! label, ...); unset it falls back to the harness's original two literal
//! rules. `REDACTIFY_IN` defaults to the repository's `test.pdf` so the
//! common case needs only `REDACTIFY_OUT`. The output never defaults into the
//! repo root.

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
    let source = std::env::var_os("REDACTIFY_IN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test.pdf"));
    let output = std::env::var_os("REDACTIFY_OUT").map(PathBuf::from).unwrap_or_else(|| {
        panic!(
            "REDACTIFY_OUT must name the output document; the harness never \
             writes into the repository root"
        )
    });

    let rules: Vec<RedactionRule> = match std::env::var("REDACTIFY_RULES") {
        Ok(json) => serde_json::from_str(&json)
            .unwrap_or_else(|e| panic!("REDACTIFY_RULES is not a valid rules JSON: {e}")),
        Err(_) => vec![rule("rule-1", "total"), rule("rule-2", "proposal")],
    };

    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        ..Default::default()
    };

    let outcome = run_pipeline(&source, &output, &rules, &options, &CancelToken::new())
        .expect("pipeline should succeed");

    println!("REPLACEMENTS={}", outcome.replacement_count);
    println!(
        "VERIFICATION={:?}",
        outcome.verification.as_ref().map(|v| v.passed)
    );
    println!("OUTPUT={}", output.display());
}
