//! AI-assisted reversible redaction end to end (TRD 1.3 sections 40-48).
//!
//! The workflow under test: redact with placeholders, write the recovery
//! container, hand the sanitised document to an "external tool" (simulated
//! here by editing the text), reconcile the returned document, and restore
//! the approved placeholders into a separate output.

use std::path::Path;

use redactify_lib::engine::pipeline::{run_pipeline, CancelToken, PipelineOptions};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::error::RedactifyError;
use redactify_lib::formats::select_adapter;
use redactify_lib::models::{MatchType, RedactionRule, RuleCategory};
use redactify_lib::placeholder::PlaceholderConfig;
use redactify_lib::reconciliation::{self, PlaceholderStatus, ReconciliationStatus};
use redactify_lib::recovery::{
    create_recovery_file, read_recovery_file, RecoveryMode, REHYDRATION_PAYLOAD_VERSION,
    WRITTEN_PAYLOAD_VERSION,
};
use redactify_lib::restoration::{
    ai_assisted_restore, ConflictDecision, RestorationDecision, RestorationStatus,
};

const PASSWORD: &str = "correct horse battery staple";

fn rule(id: &str, pattern: &str, label: &str) -> RedactionRule {
    RedactionRule {
        id: id.to_string(),
        name: format!("rule-{id}"),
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

fn ai_options() -> PipelineOptions {
    PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        reversible: true,
        rehydration_capable: true,
        placeholder_config: PlaceholderConfig::default(),
        ..Default::default()
    }
}

fn text_of(path: &Path) -> String {
    let mut adapter = select_adapter(path).expect("an adapter for the file");
    adapter.open().expect("the file opens");
    adapter
        .segments()
        .into_iter()
        .map(|segment| segment.content)
        .collect::<Vec<_>>()
        .join("\n")
}

const ORIGINAL: &str = "Jane Smith works at Acme Corp.\nThe invoice was 5000 dollars.\nContact Jane Smith for the Acme Corp account.";

#[test]
fn the_full_ai_assisted_workflow_restores_approved_placeholders() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    std::fs::write(&input, ORIGINAL).unwrap();

    let rules = vec![
        rule("r-person", "Jane Smith", "PERSON"),
        rule("r-org", "Acme Corp", "ORG"),
        rule("r-amount", "5000 dollars", "CURRENCY"),
    ];

    // 1. Redact into placeholders (TRD 1.3 sections 40 and 48.2).
    let outcome = run_pipeline(&input, &output, &rules, &ai_options(), &CancelToken::new())
        .expect("the redaction runs");
    assert_eq!(
        outcome.placeholders.len(),
        3,
        "one entity per distinct value"
    );
    for summary in &outcome.placeholders {
        assert!(summary.placeholder.starts_with("[RDT-"), "{summary:?}");
        assert_eq!(summary.occurrence_count > 0, true, "{summary:?}");
    }

    let redacted_text = std::fs::read_to_string(&output).unwrap();
    assert!(
        !redacted_text.contains("Jane Smith"),
        "the value must be gone"
    );
    assert!(
        redacted_text.contains("RDT-"),
        "the placeholder must be present"
    );

    // The source document is untouched (TRD 1.3 section 76 constraint 11).
    assert_eq!(std::fs::read_to_string(&input).unwrap(), ORIGINAL);

    // 2. The recovery container carries a version 3 payload with the
    // placeholder mapping (TRD 1.3 section 48.2).
    let container = directory.path().join("sanitised.rcpt");
    let mapping = outcome
        .recovery_mapping
        .expect("an AI-assisted job keeps its mapping");
    create_recovery_file(&container, &mapping, PASSWORD).unwrap();

    let payload = read_recovery_file(&container, PASSWORD).unwrap();
    assert_eq!(payload.format_version, WRITTEN_PAYLOAD_VERSION);
    assert_eq!(payload.recovery_mode, RecoveryMode::RehydrationCapable);
    assert!(payload.recovery_id.is_some());
    let stored = payload.placeholder_mapping.as_ref().expect("the mapping");
    assert_eq!(stored.entities.len(), 3);
    assert!(stored
        .entities
        .iter()
        .all(|entity| !entity.original_value.is_empty()));

    // 3. Simulate the external AI tool: it rewrites the document, keeps one
    // placeholder, duplicates another, alters a third, and invents an
    // unknown one (TRD 1.3 sections 45.3-45.7).
    let person = &outcome.placeholders[0].placeholder;
    let org = &outcome.placeholders[1].placeholder;
    let amount = &outcome.placeholders[2].placeholder;
    // Altered: the brackets and the last sequence digit are lost. Derived
    // from the real placeholder, so the test does not depend on which number
    // the generator handed out (D-71 made the counter global).
    let altered_org = org.trim_matches(|c| c == '[' || c == ']')[..org.len() - 3].to_string();
    let returned_text = redacted_text
        .replace(person, &format!("{person} {person} twice")) // additional occurrence
        .replace(org, &altered_org);
    let returned_text = format!("{returned_text}\nAlso see RDT-ORG-0999."); // unknown
    let returned = directory.path().join("returned.txt");
    std::fs::write(&returned, &returned_text).unwrap();

    // 4. Reconciliation reports every case and leaks no value
    // (TRD 1.3 sections 45.4-45.9).
    let mut adapter = select_adapter(&returned).unwrap();
    adapter.open().unwrap();
    let segments = adapter.segments();
    let report = reconciliation::analyse(&segments, &adapter.unsupported_content(), &payload)
        .expect("the analysis runs");
    let as_json = serde_json::to_string(&report).unwrap();
    assert!(!as_json.contains("Jane Smith"));
    assert!(!as_json.contains("Acme Corp"));

    let status_of = |placeholder: &str| {
        report
            .results
            .iter()
            .find(|result| result.placeholder == placeholder)
            .map(|result| result.status)
            .unwrap_or_else(|| panic!("no result for {placeholder}"))
    };
    assert_eq!(status_of(person), PlaceholderStatus::DuplicateOccurrence);
    assert_eq!(status_of(org), PlaceholderStatus::Altered);
    assert_eq!(status_of(amount), PlaceholderStatus::ExactMatch);
    assert!(report
        .results
        .iter()
        .any(|result| result.placeholder == "RDT-ORG-0999"
            && result.status == PlaceholderStatus::Unknown));
    assert_eq!(report.status, ReconciliationStatus::RequiresUserReview);

    // 5. Restoration with an explicit confirmation of the altered identifier
    // (TRD 1.3 sections 46.2-46.4).
    let restored_path = directory.path().join("restored.txt");
    let decisions = vec![RestorationDecision {
        placeholder: org.clone(),
        candidate: Some(altered_org.clone()),
        decision: ConflictDecision::ConfirmAssociation,
    }];
    let report = ai_assisted_restore(
        &returned,
        &restored_path,
        &payload,
        &decisions,
        &redactify_lib::restoration::RestorationApproval::all(&payload),
        &CancelToken::new(),
    )
    .expect("the restoration runs");

    assert_eq!(report.status, RestorationStatus::Complete);
    assert!(report.verification_passed);
    assert_eq!(report.restored_entities, 3);
    // Every expected occurrence came back, plus the AI's additional ones:
    // 4 person (2 original + 2 from the duplication), 2 organisation via the
    // confirmed candidate, and 1 currency.
    assert_eq!(report.restored_occurrences, 7);

    let restored_text = std::fs::read_to_string(&restored_path).unwrap();
    assert!(restored_text.contains("Jane Smith"));
    assert!(restored_text.contains("Acme Corp"));
    assert!(restored_text.contains("5000 dollars"));
    // The AI's own addition survived (TRD 1.3 section 46.3).
    assert!(restored_text.contains("twice"));
    assert!(restored_text.contains("Also see"));
    // The restored placeholders are gone; the unknown one stays exactly as
    // the returned document has it (TRD 1.3 section 45.5).
    assert!(!restored_text.contains(person));
    assert!(!restored_text.contains(org));
    assert!(restored_text.contains("RDT-ORG-0999"));

    // The returned document is unchanged (TRD 1.3 section 46.3).
    assert_eq!(std::fs::read_to_string(&returned).unwrap(), returned_text);
    assert_eq!(std::fs::read_to_string(&input).unwrap(), ORIGINAL);
}

/// TRD 1.3 section 45.6: altered identifiers are not restored without an
/// explicit confirmation, and the report is Partial while one is unresolved.
#[test]
fn an_altered_placeholder_without_a_decision_stays_unresolved() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    std::fs::write(&input, "Jane Smith signed here.").unwrap();

    let outcome = run_pipeline(
        &input,
        &output,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &ai_options(),
        &CancelToken::new(),
    )
    .unwrap();
    let container = directory.path().join("s.rcpt");
    create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), PASSWORD).unwrap();
    let payload = read_recovery_file(&container, PASSWORD).unwrap();

    let person = &outcome.placeholders[0].placeholder;
    let returned_text = std::fs::read_to_string(&output)
        .unwrap()
        .replace(person, "RDT-PERSON-01");
    let returned = directory.path().join("returned.txt");
    std::fs::write(&returned, &returned_text).unwrap();

    // Without a decision the placeholder stays unresolved: nothing is
    // restored, no output is written, and the report says so
    // (TRD 1.3 sections 46.3 and 46.5).
    let restored_path = directory.path().join("restored.txt");
    let report = ai_assisted_restore(
        &returned,
        &restored_path,
        &payload,
        &[],
        &redactify_lib::restoration::RestorationApproval::all(&payload),
        &CancelToken::new(),
    )
    .expect("a report is produced even when nothing is approved");
    assert_eq!(report.status, RestorationStatus::Partial);
    assert_eq!(report.unresolved_entities, 1);
    assert_eq!(report.restored_entities, 0);
    assert!(!restored_path.exists(), "no output was written");
    assert!(report
        .warnings
        .iter()
        .any(|warning| warning.contains("No placeholder was restored")));
}

/// TRD 1.3 section 46.4: a decision the mapping cannot resolve is refused,
/// not silently ignored.
#[test]
fn a_decision_for_an_unknown_placeholder_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    std::fs::write(&input, "Jane Smith signed here.").unwrap();

    let outcome = run_pipeline(
        &input,
        &output,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &ai_options(),
        &CancelToken::new(),
    )
    .unwrap();
    let container = directory.path().join("s.rcpt");
    create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), PASSWORD).unwrap();
    let payload = read_recovery_file(&container, PASSWORD).unwrap();

    let restored_path = directory.path().join("restored.txt");
    let result = ai_assisted_restore(
        &output,
        &restored_path,
        &payload,
        &[RestorationDecision {
            placeholder: "RDT-ORG-0999".to_string(),
            candidate: None,
            decision: ConflictDecision::ConfirmAssociation,
        }],
        &redactify_lib::restoration::RestorationApproval::all(&payload),
        &CancelToken::new(),
    );
    assert!(matches!(
        result,
        Err(RedactifyError::InvalidRestorationRequest(_))
    ));
}

/// TRD 1.4 sections 38.1.1.1, 40.4 and 41.2 (owner decision D-71): a
/// reversible labelled job numbers distinct VALUES with one counter in
/// document order, case variants under a case-insensitive rule share one
/// placeholder, and restoring puts each occurrence back with its OWN case.
#[test]
fn reversible_placeholders_follow_the_value_key_and_restore_each_case() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    let original = "Proposal from Acme Corp.\nThe PROPOSAL was signed; see proposal notes.";
    std::fs::write(&input, original).unwrap();

    let rules = vec![
        rule("r-doc", "proposal", "DOC"),
        rule("r-org", "Acme Corp", "ORG"),
    ];
    let outcome = run_pipeline(&input, &output, &rules, &ai_options(), &CancelToken::new())
        .expect("the redaction runs");

    // Three spellings of one value are ONE placeholder; the organisation is a
    // second value and gets the NEXT number from the same counter.
    let placeholders: Vec<&str> = outcome
        .placeholders
        .iter()
        .map(|summary| summary.placeholder.as_str())
        .collect();
    assert_eq!(placeholders, vec!["[RDT-DOC-0001]", "[RDT-ORG-0002]"]);
    let redacted = std::fs::read_to_string(&output).unwrap();
    assert_eq!(redacted.matches("[RDT-DOC-0001]").count(), 3, "{redacted}");
    // TRD 1.4 section 71.1: verification confirmed every expected placeholder
    // is present in the saved output.
    let report = outcome
        .verification
        .as_ref()
        .expect("a verification report");
    assert!(
        !report
            .warnings
            .iter()
            .any(|warning| warning.message.contains("expected placeholder")),
        "{:?}",
        report.warnings
    );

    // Restore through the container: every occurrence gets its own case back.
    let container = directory.path().join("s.rcpt");
    create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), PASSWORD).unwrap();
    let payload = read_recovery_file(&container, PASSWORD).unwrap();
    let restored = directory.path().join("restored.txt");
    let report = ai_assisted_restore(
        &output,
        &restored,
        &payload,
        &[],
        &redactify_lib::restoration::RestorationApproval::all(&payload),
        &CancelToken::new(),
    )
    .expect("the restoration runs");
    assert_eq!(report.status, RestorationStatus::Complete);
    assert_eq!(std::fs::read_to_string(&restored).unwrap(), original);
}

/// D-71 with an EMPTY prefix (TRD 1.4 section 13.0.1): the tag reads
/// `[DOC-0001]`, and reconciliation still finds it.
#[test]
fn an_empty_prefix_writes_bare_label_tags_that_reconcile() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    std::fs::write(&input, "The proposal is attached.").unwrap();

    let mut options = ai_options();
    options.placeholder_config.prefix = String::new();
    let outcome = run_pipeline(
        &input,
        &output,
        &[rule("r-doc", "proposal", "DOC")],
        &options,
        &CancelToken::new(),
    )
    .expect("the redaction runs");
    // D-115 (owner-approved test change): the output ends with the job's
    // provenance marker (DEF-14).
    let nonce = outcome
        .recovery_mapping
        .as_ref()
        .and_then(|mapping| mapping.job_nonce.clone())
        .expect("a rehydration job has a nonce");
    assert_eq!(
        std::fs::read_to_string(&output).unwrap(),
        format!("The [DOC-0001] is attached.\nredactify-job:{nonce}")
    );

    let container = directory.path().join("s.rcpt");
    create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), PASSWORD).unwrap();
    let payload = read_recovery_file(&container, PASSWORD).unwrap();
    let mut adapter = select_adapter(&output).unwrap();
    adapter.open().unwrap();
    let report = reconciliation::analyse(&adapter.segments(), &[], &payload).unwrap();
    assert_eq!(report.exact_matches, 1, "{report:?}");
}

/// TRD 1.3 section 45.6: an ambiguous candidate must remain unresolved, even
/// when the user asks to confirm one.
#[test]
fn an_ambiguous_placeholder_cannot_be_confirmed() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    std::fs::write(&input, "Jane Smith signed here.").unwrap();

    let outcome = run_pipeline(
        &input,
        &output,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &ai_options(),
        &CancelToken::new(),
    )
    .unwrap();
    let container = directory.path().join("s.rcpt");
    create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), PASSWORD).unwrap();
    let payload = read_recovery_file(&container, PASSWORD).unwrap();

    let person = &outcome.placeholders[0].placeholder;
    // Two close candidates for one expected identifier. Both must carry the
    // configured prefix and end in digits: the reconciliation only considers
    // identifiers shaped like this configuration's own.
    let returned_text = std::fs::read_to_string(&output)
        .unwrap()
        .replace(person, "RDT-PERSON-0002 RDT-PERSON-0003");
    let returned = directory.path().join("returned.txt");
    std::fs::write(&returned, &returned_text).unwrap();

    let mut adapter = select_adapter(&returned).unwrap();
    adapter.open().unwrap();
    let report = reconciliation::analyse(&adapter.segments(), &[], &payload).unwrap();
    let result = report
        .results
        .iter()
        .find(|result| result.placeholder == *person)
        .unwrap();
    assert_eq!(result.status, PlaceholderStatus::Ambiguous);
    assert_eq!(result.candidate_matches.len(), 2);

    let restored_path = directory.path().join("restored.txt");
    let result = ai_assisted_restore(
        &returned,
        &restored_path,
        &payload,
        &[RestorationDecision {
            placeholder: person.clone(),
            candidate: Some(result.candidate_matches[0].clone()),
            decision: ConflictDecision::ConfirmAssociation,
        }],
        &redactify_lib::restoration::RestorationApproval::all(&payload),
        &CancelToken::new(),
    );
    assert!(matches!(
        result,
        Err(RedactifyError::InvalidRestorationRequest(_))
    ));
}

/// TRD 1.3 section 48.3: a standard container is never silently interpreted
/// as an AI-assisted one.
#[test]
fn a_standard_container_is_refused_by_the_ai_workflow() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    std::fs::write(&input, "Jane Smith signed here.").unwrap();

    // A standard reversible job writes a version 2 payload.
    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Labelled {
            prefix: "REDACTED".to_string(),
        },
        reversible: true,
        ..Default::default()
    };
    let outcome = run_pipeline(
        &input,
        &output,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &options,
        &CancelToken::new(),
    )
    .unwrap();
    let container = directory.path().join("s.rcpt");
    create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), PASSWORD).unwrap();
    let payload = read_recovery_file(&container, PASSWORD).unwrap();
    assert_eq!(payload.format_version, WRITTEN_PAYLOAD_VERSION); // D-69: standard jobs write format 3 too
    assert_eq!(payload.recovery_mode, RecoveryMode::Standard);

    let restored_path = directory.path().join("restored.txt");
    let result = ai_assisted_restore(
        &output,
        &restored_path,
        &payload,
        &[],
        &redactify_lib::restoration::RestorationApproval::all(&payload),
        &CancelToken::new(),
    );
    assert!(matches!(result, Err(RedactifyError::InvalidRecoveryFile)));
}

/// TRD 1.3 section 40.4: the grouping policy is explicitly configured. With
/// `per_occurrence`, every occurrence of a value becomes its own entity and
/// receives its own placeholder - identical text is never silently one
/// identity unless the policy says so.
#[test]
fn the_grouping_policy_is_honoured() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    std::fs::write(&input, "Jane Smith met Jane Smith.").unwrap();

    // Per-rule-value (default): one entity for "Jane Smith" (2 occurrences).
    let default_outcome = run_pipeline(
        &input,
        &output,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &ai_options(),
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(default_outcome.placeholders.len(), 1);
    assert_eq!(default_outcome.placeholders[0].occurrence_count, 2);

    // Per-occurrence: two entities, one per occurrence.
    let per_occurrence_options = PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        reversible: true,
        rehydration_capable: true,
        placeholder_config: PlaceholderConfig {
            grouping_policy: "per_occurrence".to_string(),
            ..PlaceholderConfig::default()
        },
        ..Default::default()
    };
    let output2 = directory.path().join("sanitised2.txt");
    let per_occurrence_outcome = run_pipeline(
        &input,
        &output2,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &per_occurrence_options,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(per_occurrence_outcome.placeholders.len(), 2);
    assert!(per_occurrence_outcome
        .placeholders
        .iter()
        .all(|summary| summary.occurrence_count == 1));
}

/// An unrecognised grouping policy is refused before any document is written.
#[test]
fn an_unknown_grouping_policy_is_refused() {
    let mut config = PlaceholderConfig::default();
    config.grouping_policy = "magic".to_string();
    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        reversible: true,
        rehydration_capable: true,
        placeholder_config: config,
        ..Default::default()
    };
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("out.txt");
    std::fs::write(&input, "Jane Smith").unwrap();

    let result = run_pipeline(
        &input,
        &output,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &options,
        &CancelToken::new(),
    );
    assert!(matches!(result, Err(RedactifyError::InvalidSettings(_))));
    assert!(!output.exists());
}

/// TRD 1.3 section 76 constraint 16: a malformed user configuration is
/// refused before any document is written.
#[test]
fn a_malformed_placeholder_configuration_is_refused() {
    let mut config = PlaceholderConfig::default();
    config.separator = "--".to_string();
    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        reversible: true,
        rehydration_capable: true,
        placeholder_config: config,
        ..Default::default()
    };
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("out.txt");
    std::fs::write(&input, "Jane Smith").unwrap();

    let result = run_pipeline(
        &input,
        &output,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &options,
        &CancelToken::new(),
    );
    assert!(matches!(result, Err(RedactifyError::InvalidSettings(_))));
    assert!(!output.exists(), "no document may be written");
}

/// WP2 / D-F2 B: `rehydrate_document` is the CONOPS-vocabulary alias for the
/// AI-assisted restore flow; both entry points must behave identically.
#[test]
fn wp2_rehydrate_document_aliases_the_restore_flow() {
    use redactify_lib::commands::ai_assisted::{
        ai_assisted_restore_impl, rehydrate_document_impl, AiRestoreRequest,
    };
    use redactify_lib::commands::document::Session;

    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.txt");
    let output = directory.path().join("sanitised.txt");
    std::fs::write(&input, "Jane Smith signed here.").unwrap();

    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        reversible: true,
        rehydration_capable: true,
        placeholder_config: PlaceholderConfig::default(),
        ..Default::default()
    };
    let outcome = run_pipeline(
        &input,
        &output,
        &[rule("r-person", "Jane Smith", "PERSON")],
        &options,
        &CancelToken::new(),
    )
    .unwrap();
    let container = directory.path().join("s.rcpt");
    create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), PASSWORD).unwrap();
    let payload = read_recovery_file(&container, PASSWORD).unwrap();

    let make_request = |restored: &str| AiRestoreRequest {
        returned_path: output.to_string_lossy().to_string(),
        recovery_path: container.to_string_lossy().to_string(),
        password: PASSWORD.into(),
        output_path: restored.to_string(),
        decisions: Vec::new(),
        approval: redactify_lib::restoration::RestorationApproval::all(&payload),
    };

    let session = Session::default();
    let via_restore = ai_assisted_restore_impl(
        &make_request(directory.path().join("a.txt").to_str().unwrap()),
        "job-alias-1",
        &session,
    )
    .expect("restore flow runs");
    let via_rehydrate = rehydrate_document_impl(
        &make_request(directory.path().join("b.txt").to_str().unwrap()),
        "job-alias-2",
        &session,
    )
    .expect("alias flow runs");

    assert_eq!(via_restore.report.status, via_rehydrate.report.status);
    assert_eq!(
        via_restore.report.restored_entities,
        via_rehydrate.report.restored_entities
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("a.txt")).unwrap(),
        std::fs::read_to_string(directory.path().join("b.txt")).unwrap(),
        "both entry points produce the same restored document"
    );
    let _ = payload;
}
