//! TRD 1.4 sections 40.2 and 48.4 (D-166): a label may contain hyphens, so a
//! recovery file whose tags do must still open. Command path.

use redactify_lib::models::RedactionRule;
use redactify_lib::service::{
    apply_redactions, restore_document, set_rules, RedactionRequest, RestoreRequest, Session,
};

const PASSWORD: &str = "correct-horse-battery";

#[test]
fn a_reversible_job_restores_every_hyphenated_label() {
    let presets = redactify_lib::presets::as_json();
    let mut labels: Vec<String> = presets["presets"]
        .as_array()
        .expect("presets")
        .iter()
        .flat_map(|preset| preset["rules"].as_array().expect("rules"))
        .filter_map(|rule| rule["label"].as_str())
        .filter(|label| label.contains('-'))
        .map(String::from)
        .collect();
    labels.sort();
    labels.dedup();
    assert!(labels.contains(&"AU-POSTCODE".to_string()));
    // A user's own label may also end in a number.
    labels.push("SITE-2".into());

    let directory = tempfile::tempdir().expect("a temp directory");
    let path = |name: &str| directory.path().join(name).to_string_lossy().to_string();
    let source: String = (0..labels.len())
        .map(|i| format!("Item secretvalue{i:03} here.\n"))
        .collect();
    std::fs::write(path("in.txt"), &source).expect("the source");

    let session = Session::with_folder(std::env::temp_dir());
    let rules = labels
        .iter()
        .enumerate()
        .map(|(i, label)| RedactionRule {
            id: format!("r{i}"),
            name: label.clone(),
            pattern: format!("secretvalue{i:03}"),
            enabled: true,
            label: Some(label.clone()),
            ..Default::default()
        })
        .collect();
    set_rules(rules, &session).expect("the rules");
    let request: RedactionRequest = serde_json::from_value(serde_json::json!({
        "document_id": path("in.txt"), "output_path": path("out.txt"), "password": PASSWORD,
        "mode": "reversible", "replacement_tag": "[RDT]",
        "replacement_mode": { "kind": "labelled", "prefix": "RDT" },
        "placeholder_config": {
            "prefix": "RDT", "separator": "-", "sequence_width": 4, "categories": {},
        },
    }))
    .expect("the request");
    apply_redactions(request, "job", &session).expect("the job");
    let redacted = std::fs::read_to_string(path("out.txt")).expect("the output");
    assert!(!redacted.contains("secretvalue"));
    for label in &labels {
        assert!(redacted.contains(&format!("[RDT-{label}-")), "{label}");
    }

    restore_document(
        RestoreRequest {
            redacted_path: path("out.txt"),
            recovery_path: path("out.txt.rcpt"),
            password: PASSWORD.into(),
            output_path: path("back.txt"),
        },
        &session,
    )
    .expect("the recovery file opens");
    let restored = std::fs::read_to_string(path("back.txt")).expect("the restored file");
    // The job's provenance line may follow (D-115); it is not under test here.
    assert!(restored.starts_with(&source), "{restored}");
    assert!(!restored.contains("[RDT-"), "{restored}");
}
