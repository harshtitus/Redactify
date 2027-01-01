//! Requirement: TRD §57 (preset schema), §14 (rule match types).
//!
//! A built-in preset rule reaches the engine from the frontend with
//! `match_type: "preset"` (`expandPresetRule`). Its pattern is a regular
//! expression, as `presets::rules_for` and the evidence code treat it, so it
//! must match as one. Command path, synthetic data only.

use redactify_lib::commands::document::Session;
use redactify_lib::commands::redaction::scan_document_impl;
use redactify_lib::commands::rules::set_rules_impl;
use redactify_lib::models::RedactionRule;
use redactify_lib::service::open_document;
use serde_json::json;

/// The SSN rule exactly as `load_presets` returns it, expanded the way the
/// frontend does it.
fn ssn_rule_as_the_frontend_sends_it() -> RedactionRule {
    let presets = redactify_lib::presets::as_json();
    let pii = presets["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "pii")
        .unwrap();
    let rule = pii["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "preset:pii:pii-ssn")
        .unwrap();
    serde_json::from_value(json!({
        "id": rule["id"], "name": rule["name"], "pattern": rule["pattern"],
        "match_type": "preset", "case_sensitive": false, "whole_word": false, "enabled": true,
        "replacement": null, "category": rule["category"], "priority": 0, "confidence": null,
        "label": rule["label"],
    }))
    .unwrap()
}

#[test]
fn a_built_in_preset_rule_matches_as_a_pattern() {
    let directory = tempfile::tempdir().expect("temp");
    let input = directory.path().join("doc.txt");
    std::fs::write(&input, "SSN 123-45-6789 and 987-65-4321, not 12-34.").expect("input");
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root") = Some(directory.path().to_path_buf());
    open_document(input.to_str().expect("utf-8"), &session).expect("open");
    set_rules_impl(vec![ssn_rule_as_the_frontend_sends_it()], &session).expect("rules");
    let result = scan_document_impl(input.to_str().unwrap(), "job-preset", &session).expect("scan");
    assert_eq!(
        result.matches.len(),
        2,
        "both SSN-shaped values match, the short number does not"
    );
}

/// Every built-in preset rule, expanded as the frontend does it (case-sensitive,
/// as `presets::rules_for` and the Python reference have them), must leave
/// ordinary prose alone. Ignoring case, the SWIFT shape matches any eight-letter
/// word.
#[test]
fn built_in_preset_rules_leave_ordinary_prose_alone() {
    let presets = redactify_lib::presets::as_json();
    let rules: Vec<RedactionRule> = presets["presets"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|preset| preset["rules"].as_array().unwrap().clone())
        .map(|rule| {
            serde_json::from_value(json!({
                "id": rule["id"], "name": rule["name"], "pattern": rule["pattern"],
                "match_type": "preset", "case_sensitive": true, "whole_word": false, "enabled": true,
                "replacement": null, "category": rule["category"], "priority": 0, "confidence": null,
                "label": rule["label"],
            }))
            .unwrap()
        })
        .collect();
    let directory = tempfile::tempdir().expect("temp");
    let input = directory.path().join("prose.txt");
    std::fs::write(
        &input,
        "Everyone enjoyed the building tour yesterday. We project steady growth next year.",
    )
    .expect("input");
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root") = Some(directory.path().to_path_buf());
    open_document(input.to_str().expect("utf-8"), &session).expect("open");
    set_rules_impl(rules, &session).expect("every built-in rule compiles");
    let result = scan_document_impl(input.to_str().unwrap(), "job-prose", &session).expect("scan");
    let ids: Vec<&str> = result.matches.iter().map(|m| m.rule_id.as_str()).collect();
    assert!(ids.is_empty(), "{ids:?}");
}

/// Each built-in preset can be enabled as a whole, and only an unchanged
/// built-in rule is excused the label check.
#[test]
fn every_built_in_preset_can_be_enabled_and_only_unchanged_rules_are_excused() {
    let presets = redactify_lib::presets::as_json();
    for preset in presets["presets"].as_array().unwrap() {
        let rules = redactify_lib::presets::rules_for(preset["id"].as_str().unwrap()).unwrap();
        set_rules_impl(rules, &Session::with_folder(std::env::temp_dir()))
            .unwrap_or_else(|e| panic!("{}: {e}", preset["id"]));
    }
    let mut forged = redactify_lib::presets::rules_for("financial")
        .unwrap()
        .remove(0);
    forged.id = "preset:financial:fin-invoice".to_string();
    forged.pattern = "secretvalue".to_string();
    forged.label = Some("secretvalue".to_string());
    assert!(set_rules_impl(vec![forged], &Session::with_folder(std::env::temp_dir())).is_err());
}
