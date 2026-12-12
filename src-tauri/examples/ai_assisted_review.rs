//! Drive the full AI-assisted reversible redaction workflow against one real
//! document, for independent verification by `tools/verify_ai_assisted.py`.
//!
//! The workflow is the one the GUI commands run:
//!
//! 1. `run_pipeline` in AI-assisted mode — placeholders replace the values and
//!    a version 3 recovery mapping is built.
//! 2. `recovery::create_recovery_file` — the encrypted `.rcpt` container.
//! 3. `reconciliation::analyse` — the sanitised document is read back through
//!    its adapter and every placeholder is located.
//! 4. `restoration::ai_assisted_restore` — the placeholders are restored into
//!    a separate output.
//!
//! Env-driven like the other review harnesses (decision D-39):
//!
//!   $env:REDACTIFY_IN = "..."; $env:REDACTIFY_OUT = "...";
//!   cargo run --manifest-path src-tauri/Cargo.toml --example ai_assisted_review
//!
//! `REDACTIFY_RULES` optionally carries the rules as a JSON array (same shape
//! as the IPC `RedactionRule`). `REDACTIFY_PASSWORD` overrides the default
//! verification passphrase. Outputs land only where the caller points them.

use std::path::PathBuf;

use redactify_lib::engine::pipeline::{run_pipeline, CancelToken, PipelineOptions};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionRule, RuleCategory};
use redactify_lib::placeholder::PlaceholderConfig;
use redactify_lib::recovery::{create_recovery_file, read_recovery_file};
use redactify_lib::restoration::ai_assisted_restore;

fn default_rule(id: &str, pattern: &str, label: &str) -> RedactionRule {
    RedactionRule {
        id: id.to_string(),
        name: format!("rule-{label}"),
        pattern: pattern.to_string(),
        match_type: MatchType::Literal,
        case_sensitive: false,
        whole_word: false,
        enabled: true,
        replacement: None,
        category: RuleCategory::Custom,
        priority: 0,
        confidence: None,
        label: Some(label.to_string()),
        ..Default::default()
    }
}

fn main() {
    let source = std::env::var_os("REDACTIFY_IN")
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("REDACTIFY_IN must name the document to redact"));
    let output = std::env::var_os("REDACTIFY_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            panic!(
                "REDACTIFY_OUT must name the sanitised output; the harness never \
             writes into the repository root"
            )
        });
    let password =
        std::env::var("REDACTIFY_PASSWORD").unwrap_or_else(|_| "verify-ai-passphrase".to_string());

    let rules: Vec<RedactionRule> = match std::env::var("REDACTIFY_RULES") {
        Ok(json) => serde_json::from_str(&json)
            .unwrap_or_else(|e| panic!("REDACTIFY_RULES is not a valid rules JSON: {e}")),
        Err(_) => vec![
            default_rule("rule-1", "Jane Smith", "PERSON"),
            default_rule("rule-2", "Acme Corp", "ORG"),
            default_rule("rule-3", "5000 dollars", "CURRENCY"),
        ],
    };

    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        reversible: true,
        rehydration_capable: true,
        placeholder_config: PlaceholderConfig::default(),
        ..Default::default()
    };

    // 1. Redact into placeholders.
    let outcome = run_pipeline(&source, &output, &rules, &options, &CancelToken::new())
        .unwrap_or_else(|e| panic!("the AI-assisted redaction failed: {e}"));

    // 2. Write the encrypted container.
    let container = output.with_extension(format!(
        "{}.rcpt",
        output
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
    ));
    let mapping = outcome
        .recovery_mapping
        .expect("an AI-assisted job keeps its mapping");
    create_recovery_file(&container, &mapping, &password)
        .unwrap_or_else(|e| panic!("writing the container failed: {e}"));

    // 3. Reconcile the sanitised document through its own adapter.
    let payload = read_recovery_file(&container, &password)
        .unwrap_or_else(|e| panic!("reading the container back failed: {e}"));
    let mut adapter = redactify_lib::formats::select_adapter(&output)
        .unwrap_or_else(|e| panic!("no adapter for the output: {e}"));
    adapter
        .open()
        .unwrap_or_else(|e| panic!("the output does not open: {e}"));
    let report = redactify_lib::reconciliation::analyse(
        &adapter.segments(),
        &adapter.unsupported_content(),
        &payload,
    )
    .unwrap_or_else(|e| panic!("reconciliation failed: {e}"));

    // 4. Restore into a separate output.
    let extension = output
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_string();
    let restored = output.with_extension(format!("restored.{extension}"));
    let restore_report = ai_assisted_restore(
        &output,
        &restored,
        &payload,
        &[],
        &redactify_lib::restoration::RestorationApproval::all(&payload),
        &CancelToken::new(),
    )
    .unwrap_or_else(|e| panic!("restoration failed: {e}"));

    println!("PLACEHOLDERS={}", outcome.placeholders.len());
    println!("ENTITIES={}", report.total_expected_placeholders);
    println!("RECONCILE_STATUS={:?}", report.status);
    println!("CONTAINER={}", container.display());
    println!("RESTORED={}", restored.display());
    println!("RESTORE_STATUS={:?}", restore_report.status);
    println!("RESTORED_ENTITIES={}", restore_report.restored_entities);
    println!(
        "RESTORED_OCCURRENCES={}",
        restore_report.restored_occurrences
    );
    println!("VERIFICATION_PASS={}", restore_report.verification_passed);
}
