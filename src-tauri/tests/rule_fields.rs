//! TRD 1.4 section 13.0.2 (DEF-5 option A): the optional rule fields
//! `rule_version`, `validator`, `reference_list` and `context` are checked
//! wherever a rule is accepted, and a custom rule's validator sets its match
//! confidence. Command path, synthetic data only.

use redactify_lib::commands::document::Session;
use redactify_lib::commands::redaction::scan_document_impl;
use redactify_lib::commands::rules::{add_rule_impl, set_rules_impl, validate_rule_impl};
use redactify_lib::models::{ContextRule, MatchType, RedactionRule};
use redactify_lib::service::open_document;

fn rule(id: &str) -> RedactionRule {
    RedactionRule {
        id: id.to_string(),
        name: id.to_string(),
        pattern: r"\b\d{4} \d{4} \d{4} \d{4}\b".to_string(),
        match_type: MatchType::Regex,
        case_sensitive: true,
        enabled: true,
        ..Default::default()
    }
}

#[test]
fn malformed_optional_fields_are_refused_on_every_path() {
    let cases: Vec<RedactionRule> = vec![
        RedactionRule {
            rule_version: Some(0),
            ..rule("v0")
        },
        RedactionRule {
            validator: Some("lunh".to_string()),
            ..rule("typo")
        },
        RedactionRule {
            reference_list: Some("staff list!".to_string()),
            ..rule("list")
        },
        RedactionRule {
            context: Some(ContextRule::default()),
            ..rule("ctx")
        },
    ];
    for bad in cases {
        assert!(!validate_rule_impl(&bad).valid, "{}", bad.id);
        let session = Session::with_folder(std::env::temp_dir());
        assert!(add_rule_impl(bad.clone(), &session).is_err(), "{}", bad.id);
        assert!(
            set_rules_impl(vec![bad.clone()], &session).is_err(),
            "{}",
            bad.id
        );
    }
    let good = RedactionRule {
        rule_version: Some(2),
        validator: Some("Luhn".to_string()),
        reference_list: Some("staff_2026".to_string()),
        ..rule("good")
    };
    assert!(validate_rule_impl(&good).valid);
}

#[test]
fn a_custom_rules_validator_sets_the_match_confidence() {
    let directory = tempfile::tempdir().expect("temp");
    let input = directory.path().join("cards.txt");
    // 4111 1111 1111 1111 passes Luhn; 4111 1111 1111 1112 does not.
    std::fs::write(
        &input,
        "Card 4111 1111 1111 1111 and 4111 1111 1111 1112.\n",
    )
    .expect("input");
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root") = Some(directory.path().to_path_buf());
    open_document(input.to_str().expect("utf-8"), &session).expect("open");
    set_rules_impl(
        vec![RedactionRule {
            validator: Some("luhn".to_string()),
            ..rule("card")
        }],
        &session,
    )
    .expect("rules");
    let result = scan_document_impl(input.to_str().unwrap(), "job-def5", &session).expect("scan");
    let mut confidences: Vec<f32> = result
        .matches
        .iter()
        .map(|m| m.confidence.expect("a confidence"))
        .collect();
    confidences.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(confidences, [0.75, 0.95]);
}
