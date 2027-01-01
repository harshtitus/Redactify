//! Run one redaction job exactly as the GUI sends it, through the command path.
//!
//! `App.tsx` builds a JSON request and the backend deserialises it, so this
//! example builds the same JSON and deserialises it the same way: serde
//! defaults (a missing `grouping_policy`, a missing `prefix`) then apply exactly
//! as they do for a real job. The job goes through `service::apply_redactions`,
//! not `run_pipeline` (AGENTS.md).
//!
//! Environment (all optional):
//! - `REDACTIFY_IN`      input document (default `<repo>/test.docx`)
//! - `REDACTIFY_OUT`     output path (default `<repo>/out_review/gui_job.<ext>`)
//! - `REDACTIFY_RULES`   comma-separated literal patterns (default `proposal,total,the`)
//! - `REDACTIFY_PREFIX`  the tag prefix the GUI shows (default `RDT`)
//! - `REDACTIFY_PLACEHOLDER_PREFIX`  the `placeholder_config.prefix` the GUI
//!   sends for a reversible labelled job (default: same as `REDACTIFY_PREFIX`;
//!   set `REDACTED` to reproduce the GUI before the App.tsx fix)
//! - `REDACTIFY_REVERSIBLE` `1` (default) or `0`
//! - `REDACTIFY_PASSWORD`  recovery password (default `correct-horse-battery`)
//! - `REDACTIFY_RESTORE_OUT` if set, restore the output to this path afterwards,
//!   through `service::restore_document` (the strict, exact restore the GUI's
//!   Restore Original runs), using the `.rcpt` the job wrote beside the output
//!
//! Run with:
//!   cargo run --manifest-path src-tauri/Cargo.toml --example gui_job

use std::path::PathBuf;

use redactify_lib::models::{MatchType, RedactionRule, RuleCategory};
use redactify_lib::service::{
    apply_redactions, restore_document, set_rules, RedactionRequest, RestoreRequest, Session,
};

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the repository root")
        .to_path_buf();
    let input = std::env::var("REDACTIFY_IN")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("test.docx"));
    let extension = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("out")
        .to_string();
    let output = std::env::var("REDACTIFY_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("out_review").join(format!("gui_job.{extension}")));
    let prefix = env_or("REDACTIFY_PREFIX", "RDT");
    let placeholder_prefix = env_or("REDACTIFY_PLACEHOLDER_PREFIX", &prefix);
    let reversible = env_or("REDACTIFY_REVERSIBLE", "1") == "1";
    let patterns = env_or("REDACTIFY_RULES", "proposal,total,the");
    let password = env_or("REDACTIFY_PASSWORD", "correct-horse-battery");

    // The rule editor's draft: literal, case-insensitive, whole word off,
    // custom category, no label (createRuleDraft in src/types/rules.ts).
    let rules: Vec<RedactionRule> = patterns
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .enumerate()
        .map(|(i, pattern)| RedactionRule {
            id: format!("rule-{}", i + 1),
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
        })
        .collect();

    // D-179: the repository root is the chosen folder (inputs and out_review/).
    let session = Session::with_folder(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the repository root")
            .to_path_buf(),
    );
    set_rules(rules, &session).expect("the rules are accepted");

    // The request App.tsx builds for an explicit labelled mode. The
    // placeholder_config is sent only for a reversible labelled job
    // (rehydrationCapable), exactly as App.tsx does.
    let mut request = serde_json::json!({
        "document_id": input.to_string_lossy(),
        "mode": if reversible { "reversible" } else { "irreversible" },
        "replacement_tag": "[REDACTED]",
        "output_path": output.to_string_lossy(),
        "password": if reversible { serde_json::json!(password) } else { serde_json::Value::Null },
        "format_options": {},
        "ocr_enabled": true,
        "residual_warnings_enabled": true,
        "residual_name_threshold": 2,
        "replacement_mode": { "kind": "labelled", "prefix": prefix },
    });
    if reversible {
        request["placeholder_config"] = serde_json::json!({
            "prefix": placeholder_prefix,
            "separator": "-",
            "sequence_width": 4,
            "categories": {},
        });
    }
    let request: RedactionRequest =
        serde_json::from_value(request).expect("the GUI request deserialises");

    let response = apply_redactions(request, "job-gui", &session).expect("the job runs");

    println!("input={}", input.display());
    println!("output={}", output.display());
    println!("prefix={prefix} placeholder_prefix={placeholder_prefix} reversible={reversible}");
    println!(
        "matches={} status={}",
        response.match_count, response.status
    );
    if let Some(v) = &response.verification {
        println!(
            "verification passed={} remaining={} warnings={}",
            v.passed,
            v.remaining_matches,
            v.warnings.len()
        );
        for warning in &v.warnings {
            println!(
                "verification warning [{}] x{}: {}",
                warning.code, warning.count, warning.message
            );
        }
    }
    println!("job warning_count={}", response.warning_count);

    if let Ok(restore_out) = std::env::var("REDACTIFY_RESTORE_OUT") {
        let ext = output.extension().and_then(|e| e.to_str()).unwrap_or("out");
        let container = output.with_extension(format!("{ext}.rcpt"));
        println!(
            "container={} exists={}",
            container.display(),
            container.exists()
        );
        let restored = restore_document(
            RestoreRequest {
                redacted_path: output.to_string_lossy().to_string(),
                recovery_path: container.to_string_lossy().to_string(),
                password: password.as_str().into(),
                output_path: restore_out.clone(),
            },
            &session,
        );
        match restored {
            Ok(r) => println!(
                "restore ok restored_count={} output={}",
                r.restored_count, r.output_path
            ),
            Err(e) => println!("restore FAILED: {e:?}"),
        }
    }
}
