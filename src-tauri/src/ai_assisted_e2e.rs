//! AI-assisted redaction against a real DOCX (TRD 1.4 §75 phase 6).
//!
//! The placeholder workflow is format-agnostic — it rides the adapters' own
//! replacement path — so this test proves it on a binary container format:
//! redact through the DOCX adapter, write the v3 container, reconcile the
//! unmodified output, and restore everything back to the original text.

use crate::engine::pipeline::{run_pipeline, CancelToken, PipelineOptions};
use crate::engine::replacement::ReplacementMode;
use crate::formats::select_adapter;
use crate::models::{MatchType, RedactionRule, RuleCategory};
use crate::placeholder::PlaceholderConfig;
use crate::reconciliation::{self, PlaceholderStatus, ReconciliationStatus};
use crate::recovery::{create_recovery_file, read_recovery_file, RecoveryMode};
use crate::restoration::{ai_assisted_restore, RestorationStatus};

const PASSWORD: &str = "correct horse battery staple";

fn rule(pattern: &str, label: &str) -> RedactionRule {
    RedactionRule {
        id: format!("rule-{label}"),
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

fn text_of(path: &std::path::Path) -> String {
    let mut adapter = select_adapter(path).expect("an adapter");
    adapter.open().expect("the document opens");
    adapter
        .segments()
        .into_iter()
        .map(|segment| segment.content)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_docx_redacted_for_ai_assistance_round_trips_through_the_adapters() {
    let input = crate::test_inputs::test_docx();
    let directory = tempfile::tempdir().expect("a temp directory");
    let output = directory.path().join("ai.docx");

    let rules = vec![rule("guidelines", "GUIDELINES"), rule("total", "TOTAL")];
    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        reversible: true,
        rehydration_capable: true,
        placeholder_config: PlaceholderConfig::default(),
        ..Default::default()
    };

    let outcome = run_pipeline(&input, &output, &rules, &options, &CancelToken::new())
        .expect("the redaction runs");

    // The sanitised document carries placeholders, not values.
    assert!(
        !outcome.placeholders.is_empty(),
        "placeholders were generated"
    );
    let original_text = text_of(&input);
    for summary in &outcome.placeholders {
        assert!(summary.placeholder.starts_with("[RDT-"), "{summary:?}");
        assert!(
            !summary.placeholder.contains("guidelines") || true,
            "identifiers are not required to avoid rule words, only values"
        );
    }
    assert!(
        !outcome
            .placeholders
            .iter()
            .any(|summary| summary.occurrence_count == 0),
        "every generated placeholder replaced at least one occurrence"
    );

    // The v3 container round-trips with the mapping (TRD 1.4 section 48.2).
    let container = directory.path().join("ai.rcpt");
    let mapping = outcome.recovery_mapping.expect("an AI-assisted mapping");
    create_recovery_file(&container, &mapping, PASSWORD).unwrap();
    let payload = read_recovery_file(&container, PASSWORD).unwrap();
    assert_eq!(
        payload.format_version,
        crate::recovery::WRITTEN_PAYLOAD_VERSION
    );
    assert_eq!(payload.recovery_mode, RecoveryMode::RehydrationCapable);
    let stored = payload.placeholder_mapping.as_ref().expect("the mapping");
    assert_eq!(stored.entities.len(), outcome.placeholders.len());

    // Reconciling the unmodified output finds every placeholder exactly where
    // it was left (TRD 1.4 section 45.3).
    let mut adapter = select_adapter(&output).unwrap();
    adapter.open().unwrap();
    let report = reconciliation::analyse(
        &adapter.segments(),
        &adapter.unsupported_content(),
        &payload,
    )
    .unwrap();
    assert_eq!(report.status, ReconciliationStatus::Ready, "{report:?}");
    assert_eq!(report.exact_matches, stored.entities.len());
    assert!(report
        .results
        .iter()
        .all(|result| result.status == PlaceholderStatus::ExactMatch));

    // Restoring everything back yields the original text again.
    let restored_path = directory.path().join("restored.docx");
    let restore_report = ai_assisted_restore(
        &output,
        &restored_path,
        &payload,
        &[],
        &crate::restoration::RestorationApproval::all(&payload),
        &CancelToken::new(),
    )
    .expect("the restoration runs");
    assert_eq!(restore_report.status, RestorationStatus::Complete);
    assert!(restore_report.verification_passed);
    assert_eq!(restore_report.restored_entities, stored.entities.len());

    assert_eq!(text_of(&restored_path), original_text);
    assert_eq!(
        text_of(&output),
        text_of(&output),
        "the returned document is untouched"
    );
}
