//! Drift guard for the exported preset JSON files (decision D-08).
//!
//! `presets/*.json` is generated from the compiled tables in `presets.rs`
//! (see `examples/export_presets.rs`). This test fails if a file is missing,
//! carries a stale schema version, or no longer matches the compiled tables —
//! so a hand edit cannot silently drift away from the one source of truth.

use redactify_lib::presets::PRESETS;

use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn presets_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("manifest has a parent")
        .join("presets")
}

fn expected_document(preset_id: &str) -> Value {
    let preset = PRESETS
        .iter()
        .find(|preset| preset.id == preset_id)
        .unwrap_or_else(|| panic!("no preset {preset_id}"));
    let rules = redactify_lib::presets::rules_for(preset_id).expect("preset materialises");
    serde_json::json!({
        "schema_version": 1,
        "id": preset.id,
        "name": preset.name,
        "description": preset.description,
        "rules": rules,
    })
}

#[test]
fn every_preset_is_exported_and_matches_the_compiled_tables() {
    let dir = presets_dir();
    assert!(
        dir.is_dir(),
        "presets/ directory is missing; run `cargo run --example export_presets`"
    );

    for preset in PRESETS {
        let path = dir.join(format!("{}.json", preset.id));
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{} is missing: {error}", path.display()));
        let actual: Value = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));

        let expected = expected_document(preset.id);
        assert_eq!(
            actual, expected,
            "{} has drifted from the compiled tables; regenerate with `cargo run --example export_presets`",
            path.display()
        );
    }
}

#[test]
fn exported_files_carry_the_current_schema_version() {
    for entry in fs::read_dir(presets_dir()).expect("read presets dir") {
        let path = entry.expect("read entry").path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read preset file");
        let value: Value = serde_json::from_str(&text).expect("parse preset file");
        assert_eq!(
            value.get("schema_version").and_then(Value::as_u64),
            Some(1),
            "{} must be regenerated when the schema version changes",
            path.display()
        );
    }
}

#[test]
fn exported_rule_ids_use_the_preset_prefix() {
    for preset in PRESETS {
        let path = presets_dir().join(format!("{}.json", preset.id));
        let text = fs::read_to_string(&path).expect("read preset file");
        let value: Value = serde_json::from_str(&text).expect("parse preset file");
        let rules = value
            .get("rules")
            .and_then(Value::as_array)
            .expect("rules array");
        for rule in rules {
            let id = rule.get("id").and_then(Value::as_str).expect("rule id");
            assert!(
                id.starts_with(&format!("preset:{}:", preset.id)),
                "rule id {id} in {} must use the preset:<preset>:<rule> prefix",
                path.display()
            );
        }
    }
}
