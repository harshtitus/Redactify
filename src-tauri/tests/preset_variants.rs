//! TRD 1.4 sections 59, 59.1, 59.2.2, 59.5, 60: the ordinary spellings of each
//! value a built-in preset covers, through the command path. The cases are
//! shared with `tests/unit/test_preset_variants.py`. Synthetic values only.

use redactify_lib::commands::document::Session;
use redactify_lib::commands::rules::set_rules_impl;
use redactify_lib::models::RedactionRule;
use redactify_lib::service::{apply_redactions, RedactionRequest};
use serde_json::json;

fn redact(preset: &str, text: &str) -> String {
    let directory = tempfile::tempdir().expect("temp");
    let (input, output) = (
        directory.path().join("in.txt"),
        directory.path().join("out.txt"),
    );
    std::fs::write(&input, text).expect("input");
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root") = Some(directory.path().to_path_buf());
    let rules = redactify_lib::presets::rules_for(preset).expect("a preset");
    set_rules_impl(rules, &session).expect("rules");
    let request: RedactionRequest = serde_json::from_value(json!({
        "document_id": input, "output_path": output, "password": null, "mode": "irreversible",
        "replacement_tag": "~", "replacement_mode": {"kind": "fixed", "value": "~"},
        "format_options": {}, "ocr_enabled": false,
        "residual_warnings_enabled": false, "residual_name_threshold": 2,
    }))
    .expect("request");
    apply_redactions(request, "job", &session).expect("job");
    std::fs::read_to_string(&output).expect("output")
}

#[test]
fn each_spelling_is_removed_whole_and_look_alikes_stay() {
    // `<PK>` keeps a key header out of the file, which the source review forbids.
    let table = include_str!("../../tests/data/preset_variants.json")
        .replace("<PK>", concat!("PRIVATE", " KEY"));
    let cases: Vec<(String, String, String)> = serde_json::from_str(&table).expect("cases");
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(preset, text, left)| {
            let found = redact(preset, text);
            (found != *left).then(|| format!("{preset}: {found:?} is not {left:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A custom preset saved by an earlier release holds the pattern the built-in
/// rule had then. It must still load, and only under its own id and label.
#[test]
fn a_saved_rule_with_an_earlier_built_in_pattern_still_loads() {
    let mut rule: RedactionRule = redactify_lib::presets::rules_for("financial")
        .expect("financial")
        .into_iter()
        .find(|rule| rule.id.ends_with("fin-invoice"))
        .expect("the invoice rule");
    rule.pattern = r"\b(?:INV|INVOICE)[- ]?\d{3,10}\b".to_string();
    set_rules_impl(
        vec![rule.clone()],
        &Session::with_folder(std::env::temp_dir()),
    )
    .expect("the earlier pattern");
    rule.id = "mine".to_string();
    assert!(set_rules_impl(vec![rule], &Session::with_folder(std::env::temp_dir())).is_err());
}
