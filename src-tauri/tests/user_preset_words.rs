//! TRD 59.8: words a user keeps in `<config>/presets/<preset>.txt` are merged into
//! the matching built-in preset. One test binary, one test: it points the
//! process at a temporary configuration directory. Command path, synthetic data.

use redactify_lib::commands::document::Session;
use redactify_lib::commands::redaction::scan_document_impl;
use redactify_lib::commands::rules::{load_presets_impl, set_rules_impl};
use redactify_lib::models::RedactionRule;
use redactify_lib::service::open_document;
use serde_json::{json, Value};

/// Build a rule from a preset rule the way `expandPresetRule` does in the
/// frontend: the rule's own `match_type` wins, otherwise `preset`.
fn expand(rule: &Value) -> RedactionRule {
    serde_json::from_value(json!({
        "id": rule["id"],
        "name": rule["name"],
        "pattern": rule["pattern"],
        "match_type": rule.get("match_type").cloned().unwrap_or(json!("preset")),
        "case_sensitive": false,
        "whole_word": false,
        "enabled": true,
        "replacement": null,
        "category": rule["category"],
        "priority": 0,
        "confidence": null,
        "label": rule.get("label").cloned().unwrap_or(Value::Null),
    }))
    .expect("a preset rule expands to a rule")
}

fn preset<'a>(presets: &'a Value, id: &str) -> &'a Value {
    presets["presets"]
        .as_array()
        .expect("presets")
        .iter()
        .find(|p| p["id"] == id)
        .expect("preset")
}

fn extra_rules(preset: &Value) -> Vec<RedactionRule> {
    preset["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .filter(|rule| {
            rule["id"]
                .as_str()
                .is_some_and(|id| id.contains(":extra-words-"))
        })
        .map(expand)
        .collect()
}

fn scan_count(text: &str, rules: Vec<RedactionRule>) -> usize {
    let directory = tempfile::tempdir().expect("temp");
    let input = directory.path().join("doc.txt");
    std::fs::write(&input, text).expect("input");
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root") = Some(directory.path().to_path_buf());
    open_document(input.to_str().expect("utf-8"), &session).expect("open");
    set_rules_impl(rules, &session).expect("a words rule set is valid");
    scan_document_impl(input.to_str().unwrap(), "job-d144", &session)
        .expect("scan")
        .matches
        .len()
}

#[test]
fn user_words_are_merged_found_and_bounded() {
    let config = tempfile::tempdir().expect("config");
    std::env::set_var("REDACTIFY_CONFIG_DIR", config.path());
    let folder = config.path().join("presets");

    // The folder is created so the user can find it, even with no files in it.
    let bare = load_presets_impl(&Session::with_folder(std::env::temp_dir())).expect("presets");
    assert!(folder.is_dir(), "the presets folder is created");
    // Each built-in preset gets a starter file that is all comments: it shows
    // the format and what the preset already finds, and adds no words.
    for id in ["pii", "financial", "credential", "legal", "project"] {
        let starter = std::fs::read_to_string(folder.join(format!("{id}.txt"))).expect(id);
        assert!(
            starter.lines().all(|line| line.starts_with('#')),
            "{id}: only comments"
        );
        assert!(starter.contains("one word or phrase per line"), "{id}");
    }
    let pii_starter = std::fs::read_to_string(folder.join("pii.txt")).expect("pii");
    assert!(
        pii_starter.contains("Email"),
        "it lists what the preset already finds"
    );
    assert_eq!(bare["presets_folder"], folder.to_str().unwrap());
    assert_eq!(preset(&bare, "pii")["extra_words"], 0);
    assert!(preset(&bare, "pii")["extra_words_problem"].is_null());
    assert!(extra_rules(preset(&bare, "pii")).is_empty());

    // UW-4: a words file is merged and a scan finds the words.
    std::fs::write(
        folder.join("pii.txt"),
        "\u{feff}# my staff\nZebrafox\n\n  Quiet Harbour  \nzebrafox\na.b\n",
    )
    .expect("pii.txt");
    let merged = load_presets_impl(&Session::with_folder(std::env::temp_dir())).expect("presets");
    assert!(
        std::fs::read_to_string(folder.join("pii.txt"))
            .unwrap()
            .contains("Zebrafox"),
        "a user's file is left alone"
    );
    let pii = preset(&merged, "pii");
    assert_eq!(
        pii["extra_words"], 3,
        "a comment, a blank, padding and a duplicate are dropped"
    );
    assert!(pii["extra_words_problem"].is_null());
    assert!(preset(&merged, "financial")["rules"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| !r["id"].as_str().unwrap().contains("extra")));
    let rules = extra_rules(pii);
    assert_eq!(rules.len(), 1);
    let text = "Zebrafox here. ZEBRAFOX again. zebrafoxes no. Quiet Harbour. a.b but axb.";
    // Zebrafox x2 (whole word, any case), Quiet Harbour, a.b (the dot is literal).
    assert_eq!(scan_count(text, rules.clone()), 4);

    // UW-5: a word equal to the label, and a word that makes the label
    // disclose the pattern, must not make the rule set invalid.
    std::fs::write(
        folder.join("project.txt"),
        "PROJECT-TERM\nproject\n(unclosed\n[x\n",
    )
    .expect("project.txt");
    let tricky = load_presets_impl(&Session::with_folder(std::env::temp_dir())).expect("presets");
    let mut every = Vec::new();
    for id in ["pii", "financial", "credential", "legal", "project"] {
        every.extend(extra_rules(preset(&tricky, id)));
    }
    assert!(!extra_rules(preset(&tricky, "project")).is_empty());
    assert_eq!(scan_count("a (unclosed [x here", every), 2);

    // UW-2: a file over a limit adds nothing and the reason never repeats a word.
    std::fs::write(
        folder.join("legal.txt"),
        "secretword\n".to_string()
            + &(0..2000)
                .map(|n| format!("filler{n}\n"))
                .collect::<String>(),
    )
    .expect("legal.txt");
    let over = load_presets_impl(&Session::with_folder(std::env::temp_dir())).expect("presets");
    let legal = preset(&over, "legal");
    assert_eq!(legal["extra_words"], 0);
    let problem = legal["extra_words_problem"].as_str().expect("a reason");
    assert!(problem.contains("1000"), "{problem}");
    assert!(!problem.contains("secretword") && !problem.contains("filler"));
    assert!(extra_rules(legal).is_empty());

    // A file the app cannot read as text is skipped with a reason, not an error.
    std::fs::write(folder.join("financial.txt"), [0xff, 0xfe, 0x00, 0x80]).expect("financial.txt");
    let bad =
        load_presets_impl(&Session::with_folder(std::env::temp_dir())).expect("presets still load");
    assert!(preset(&bad, "financial")["extra_words_problem"].is_string());

    std::env::remove_var("REDACTIFY_CONFIG_DIR");
}
