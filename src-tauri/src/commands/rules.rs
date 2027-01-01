//! Rule and preset commands (TRD section 8, PRD FR-005..FR-015).

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::document::Session;
use crate::engine::matcher::compile_rule;
use crate::engine::replacement::label_discloses_pattern;
use crate::error::{RedactifyError, Result};
use crate::models::RedactionRule;

/// Result of validating a rule (PRD FR-008).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleValidation {
    pub valid: bool,
    pub error: Option<String>,
}

/// Validate a rule without storing it.
///
/// Rejecting an empty pattern and compiling the regex before it is ever used
/// is what protects the engine from a pathological or malformed expression.
#[tauri::command]
pub fn validate_rule(
    rule: RedactionRule,
    session: State<'_, Session>,
) -> std::result::Result<RuleValidation, crate::error::ErrorPayload> {
    validate_rule_in_session(rule, &session).map_err(Into::into)
}

/// Validate a rule after filling in a sealed candidate pattern (DEV-1).
pub fn validate_rule_in_session(rule: RedactionRule, session: &Session) -> Result<RuleValidation> {
    let rule = match unseal(rule, session) {
        Ok(rule) => rule,
        Err(error) => {
            return Ok(RuleValidation {
                valid: false,
                error: Some(error.to_string()),
            })
        }
    };
    Ok(validate_rule_impl(&rule))
}

/// Fill in the pattern of a rule built from a candidate (TRD 17, DEV-1).
///
/// The frontend never holds a candidate's value: it sends the sealed id
/// `scan_candidates` issued and an empty pattern. A rule with a typed pattern
/// is left as it is. A sealed id the session no longer holds is refused, so an
/// empty pattern can never reach the engine.
pub fn unseal(mut rule: RedactionRule, session: &Session) -> Result<RedactionRule> {
    if !rule.pattern.is_empty() {
        return Ok(rule);
    }
    match crate::commands::candidates::sealed_value(&rule.id, session)? {
        Some(value) => {
            rule.pattern = value;
            Ok(rule)
        }
        None if rule
            .id
            .starts_with(crate::commands::candidates::CANDIDATE_RULE_PREFIX) =>
        {
            Err(RedactifyError::InvalidRule(
                "This candidate is no longer available. Scan the document again.".to_string(),
            ))
        }
        None => Ok(rule),
    }
}

/// Blank the pattern of every sealed candidate rule before it leaves (DEV-1).
fn reseal(mut rule: RedactionRule, session: &Session) -> Result<RedactionRule> {
    if let Some(value) = crate::commands::candidates::sealed_value(&rule.id, session)? {
        if value == rule.pattern {
            rule.pattern = String::new();
        }
    }
    Ok(rule)
}

fn unseal_all(rules: Vec<RedactionRule>, session: &Session) -> Result<Vec<RedactionRule>> {
    rules
        .into_iter()
        .map(|rule| unseal(rule, session))
        .collect()
}

/// Validate one rule without touching a session (PRD FR-008).
///
/// Rejecting an empty pattern and compiling the regex before it is ever used
/// is what protects the engine from a pathological or malformed expression.
pub fn validate_rule_impl(rule: &RedactionRule) -> RuleValidation {
    if rule.pattern.trim().is_empty() {
        return RuleValidation {
            valid: false,
            error: Some("A rule must have a non-empty match value.".to_string()),
        };
    }
    if let Err(error) = validate_rule_label(rule) {
        return RuleValidation {
            valid: false,
            error: Some(error.to_string()),
        };
    }
    if let Err(error) = validate_rule_fields(rule) {
        return RuleValidation {
            valid: false,
            error: Some(error.to_string()),
        };
    }
    match compile_rule(rule) {
        Ok(_) => RuleValidation {
            valid: true,
            error: None,
        },
        Err(error) => RuleValidation {
            valid: false,
            error: Some(error.to_string()),
        },
    }
}

/// Suggest a coarse semantic label for a pattern (PRD section 9.4).
///
/// The suggestion is only a starting value for the label field: the user can
/// override it, so a `None` from the engine simply means the field stays empty.
#[tauri::command]
pub fn suggest_label(
    pattern: String,
    context: String,
) -> std::result::Result<Option<String>, crate::error::ErrorPayload> {
    suggest_label_impl(&pattern, &context).map_err(Into::into)
}

/// Suggest a label for one pattern without touching a session.
pub fn suggest_label_impl(pattern: &str, context: &str) -> Result<Option<String>> {
    if pattern.trim().is_empty() {
        return Err(RedactifyError::InvalidRule(
            "A rule must have a non-empty match value.".to_string(),
        ));
    }
    let suggestion = crate::engine::semantic::derive_semantic_label(pattern, context);
    Ok(safe_suggestion(suggestion, pattern))
}

/// Apply the same guards to a suggestion as to a user-typed label.
///
/// A suggested label is written into the document exactly like a typed one, so
/// a suggestion that would disclose the pattern or overflow a tag must never
/// reach the frontend. Rather than an error, it is withheld: the field just
/// stays empty and the engine keeps its fallback.
fn safe_suggestion(suggestion: Option<String>, pattern: &str) -> Option<String> {
    let label = suggestion?;
    if label_discloses_pattern(&label, pattern) || label.chars().count() > MAX_LABEL_LEN {
        return None;
    }
    Some(label)
}

/// Add a rule to the active set.
#[tauri::command]
pub fn add_rule(
    rule: RedactionRule,
    session: State<'_, Session>,
) -> std::result::Result<Vec<String>, crate::error::ErrorPayload> {
    add_rule_impl(rule, &session).map_err(Into::into)
}

/// Add a rule to the active set (PRD FR-007).
pub fn add_rule_impl(rule: RedactionRule, session: &Session) -> Result<Vec<String>> {
    let rule = unseal(rule, session)?;
    let mut guard = session
        .rules
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;

    if rule.pattern.trim().is_empty() {
        return Err(RedactifyError::InvalidRule(
            "A rule must have a non-empty match value.".to_string(),
        ));
    }
    compile_rule(&rule)?;
    validate_rule_label(&rule)?;
    validate_rule_fields(&rule)?;

    // Duplicate rule ids would make the overlap tie-break non-deterministic.
    if guard.iter().any(|existing| existing.id == rule.id) {
        return Err(RedactifyError::InvalidRule(
            "A rule with that identifier already exists.".to_string(),
        ));
    }

    guard.push(rule);
    Ok(guard.iter().map(|rule| rule.id.clone()).collect())
}

/// Check the optional rule fields of TRD 1.4 section 13.0.2 (DEF-5 option
/// A). A field a rule cannot honour is refused rather than ignored, so
/// a rule never looks more capable than it is.
pub fn validate_rule_fields(rule: &RedactionRule) -> Result<()> {
    if rule.rule_version == Some(0) {
        return Err(RedactifyError::InvalidRule(
            "A rule version starts at 1.".to_string(),
        ));
    }
    if let Some(name) = rule.validator.as_deref() {
        if crate::presets::validator_from_name(name).is_none() {
            return Err(RedactifyError::InvalidRule(
                "Unknown validator. Use luhn, tfn, abn or bsb.".to_string(),
            ));
        }
    }
    if let Some(list) = rule.reference_list.as_deref() {
        let well_formed = !list.is_empty()
            && list.chars().count() <= 64
            && list
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !well_formed {
            return Err(RedactifyError::InvalidRule(
                "A reference-list name is 1 to 64 letters, digits, '-' or '_'.".to_string(),
            ));
        }
    }
    if rule.context.is_some() {
        return Err(RedactifyError::InvalidRule(
            "Context rules are not supported in this release.".to_string(),
        ));
    }
    Ok(())
}

/// The longest label accepted, so a tag cannot dominate the text it replaces.
pub const MAX_LABEL_LEN: usize = crate::engine::replacement::MAX_LABEL_LEN;

/// The label check for a whole rule. A built-in preset rule's label is fixed in
/// the preset table and names a kind of value (`INVOICE`, `PASSWORD`) that its
/// own pattern may mention, so the disclosure check does not apply to it.
/// Without this, Financial, Credentials, Legal and Project could not be enabled.
fn validate_rule_label(rule: &RedactionRule) -> Result<()> {
    if crate::presets::is_built_in_rule(rule) {
        return Ok(());
    }
    validate_label(rule.label.as_deref(), &rule.pattern)
}

/// Check a rule's label, if it has one.
///
/// An absent label (None) is accepted and means the rule has no label.
/// An empty or whitespace-only label is rejected with InvalidRule.
/// A label is written inside `[REDACTED-...-NNNN]`, so a character that could
/// end the tag early, or a newline that could break a line, is refused. This is
/// the check that stops a label injecting text into the document.
fn validate_label(label: Option<&str>, pattern: &str) -> Result<()> {
    let Some(label) = label else {
        return Ok(());
    };
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(RedactifyError::InvalidRule(
            "A label must not be empty. Leave the label out for a rule with no label.".to_string(),
        ));
    }

    if trimmed.chars().count() > MAX_LABEL_LEN {
        return Err(RedactifyError::InvalidRule(format!(
            "A label must be at most {MAX_LABEL_LEN} characters."
        )));
    }

    if let Some(bad) = trimmed
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || *c == '-'))
    {
        return Err(RedactifyError::InvalidRule(format!(
            "A label may contain only letters, digits and hyphens; found {bad:?}."
        )));
    }

    // A label is written into the document, so one that reproduces the pattern
    // prints the value it is meant to hide. A rule for `total` labelled `TOTAL`
    // writes `[REDACTED-TOTAL-0001]`, which still reads as `total`: the
    // redaction appears to have failed, and the value is genuinely disclosed.
    if label_discloses_pattern(trimmed, pattern) {
        return Err(RedactifyError::InvalidRule(
            "A label must not contain the value it replaces, or the value is \
             still readable in the document. Use a word for the kind of value, \
             such as SSN or ACCOUNT."
                .to_string(),
        ));
    }

    Ok(())
}

/// Validate a whole rule set before it is stored.
///
/// Extracted from the command so it can be tested without a Tauri `State`. The
/// whole set is checked before anything is stored, so a single bad rule cannot
/// leave the session half-updated.
fn validate_rule_set(rules: &[RedactionRule]) -> Result<()> {
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();

    for rule in rules {
        if rule.pattern.trim().is_empty() {
            return Err(RedactifyError::InvalidRule(
                "A rule must have a non-empty match value.".to_string(),
            ));
        }
        compile_rule(rule)?;
        validate_rule_label(rule)?;
        validate_rule_fields(rule)?;
        if !seen.insert(rule.id.as_str()) {
            return Err(RedactifyError::InvalidRule(format!(
                "Duplicate rule identifier: {}.",
                rule.id
            )));
        }
    }

    Ok(())
}

/// Replace the entire active rule set.
///
/// The frontend owns the rule list and sends the desired state, rather than
/// issuing add/remove pairs. That keeps the UI and the session from drifting:
/// with separate mutations a dropped or reordered call leaves the engine
/// applying a rule the user has switched off, which is a redaction they did not
/// ask for.
#[tauri::command]
pub fn set_rules(
    rules: Vec<RedactionRule>,
    session: State<'_, Session>,
) -> std::result::Result<Vec<String>, crate::error::ErrorPayload> {
    set_rules_impl(rules, &session).map_err(Into::into)
}

/// Replace the active rule set (PRD FR-007).
pub fn set_rules_impl(rules: Vec<RedactionRule>, session: &Session) -> Result<Vec<String>> {
    let rules = unseal_all(rules, session)?;
    validate_rule_set(&rules)?;

    let mut guard = session
        .rules
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;

    guard.clear();
    guard.extend(rules);

    Ok(guard.iter().map(|rule| rule.id.clone()).collect())
}

/// The rules currently registered with the engine.
#[tauri::command]
pub fn list_rules(
    session: State<'_, Session>,
) -> std::result::Result<Vec<RedactionRule>, crate::error::ErrorPayload> {
    list_rules_impl(&session).map_err(Into::into)
}

/// The rules currently registered with the engine.
pub fn list_rules_impl(session: &Session) -> Result<Vec<RedactionRule>> {
    let guard = session
        .rules
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    guard
        .into_iter()
        .map(|rule| reseal(rule, session))
        .collect()
}

#[cfg(test)]
mod tests {
    /// D-179: with a folder chosen, preset files outside it are refused.
    #[test]
    fn preset_paths_outside_the_chosen_folder_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let file = outside.path().join("p.json");
        std::fs::write(&file, r#"{"schema":1,"name":"P","rules":[]}"#).unwrap();
        let path = file.to_str().unwrap();
        let session = Session::in_temp();
        *session.allowed_root.lock().unwrap() = Some(root.path().to_path_buf());
        let refused = |r: Result<()>| matches!(r, Err(RedactifyError::PathNotPermitted));
        assert!(refused(
            inspect_preset_file_impl(path, &session).map(|_| ())
        ));
        assert!(refused(
            import_custom_preset_impl(path, &session).map(|_| ())
        ));
        session
            .custom_presets
            .lock()
            .unwrap()
            .insert("Mine".to_string(), Vec::new());
        let out = outside.path().join("out.json");
        assert!(refused(export_custom_preset_impl(
            "Mine",
            out.to_str().unwrap(),
            &session
        )));
        assert!(!out.exists());
    }

    use super::*;
    use crate::models::{MatchType, RuleCategory};

    fn rule(id: &str, pattern: &str) -> RedactionRule {
        RedactionRule {
            id: id.to_string(),
            name: id.to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Preset,
            case_sensitive: false,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: RuleCategory::Pii,
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        }
    }

    /// A regex rule. A preset rule's pattern is a regex too; only a literal or
    /// phrase rule has its pattern escaped, so only those cannot be invalid.
    fn regex_rule(id: &str, pattern: &str) -> RedactionRule {
        RedactionRule {
            match_type: MatchType::Regex,
            ..rule(id, pattern)
        }
    }

    #[test]
    fn accepts_a_well_formed_rule_set() {
        let rules = vec![rule("preset:pii:ssn", r"\b\d{3}-\d{2}-\d{4}\b")];
        assert!(validate_rule_set(&rules).is_ok());
    }

    #[test]
    fn accepts_an_empty_rule_set() {
        // Clearing every rule is legitimate; the redaction command is what
        // refuses to run with nothing to apply.
        assert!(validate_rule_set(&[]).is_ok());
    }

    #[test]
    fn rejects_an_empty_pattern() {
        let rules = vec![rule("bad", "   ")];
        assert!(validate_rule_set(&rules).is_err());
    }

    #[test]
    fn rejects_a_regex_that_does_not_compile() {
        let rules = vec![regex_rule("bad", r"([unclosed")];
        assert!(validate_rule_set(&rules).is_err());
    }

    #[test]
    fn a_preset_pattern_is_compiled_as_a_regular_expression() {
        // TRD 59.8: a preset rule's pattern is a regex, so a good one is accepted
        // and a malformed one is refused. (Before, preset patterns were escaped
        // as literal text, so `([unclosed` was accepted and no preset matched.)
        assert!(validate_rule_set(&[rule("preset:pii:ok", r"\b\d{3}-\d{2}\b")]).is_ok());
        assert!(validate_rule_set(&[rule("preset:pii:bad", r"([unclosed")]).is_err());
    }

    #[test]
    fn rejects_a_duplicate_identifier() {
        // Duplicate ids would make the overlap tie-break non-deterministic.
        let rules = vec![
            rule("preset:pii:ssn", r"\d{3}-\d{2}-\d{4}"),
            rule("preset:pii:ssn", r"\d{2}-\d{7}"),
        ];
        assert!(validate_rule_set(&rules).is_err());
    }

    #[test]
    fn a_bad_rule_is_rejected_before_any_rule_is_stored() {
        // The set is validated as a whole, so a good rule followed by a bad one
        // must not be partially accepted. The error is a `RegexError` because
        // the failure surfaces from `compile_rule`, which is the same rejection
        // the `validate_rule` command reports to the frontend.
        let rules = vec![
            rule("preset:pii:ssn", r"\d{3}-\d{2}-\d{4}"),
            regex_rule("bad", r"([unclosed"),
        ];
        let error = validate_rule_set(&rules).expect_err("should reject");
        assert!(
            matches!(error, RedactifyError::RegexError(_)),
            "expected a RegexError, got {error:?}"
        );
    }

    #[test]
    fn a_label_with_a_closing_bracket_is_rejected() {
        // A `]` would terminate the tag early and inject text into the
        // document, so it can never be accepted.
        assert!(validate_label(Some("BAD]INJECT"), "x").is_err());
    }

    #[test]
    fn a_label_with_a_newline_is_rejected() {
        assert!(validate_label(Some("BAD\nINJECT"), "x").is_err());
    }

    #[test]
    fn a_label_longer_than_thirty_two_characters_is_rejected() {
        let long = "A".repeat(33);
        assert!(validate_label(Some(&long), "x").is_err());
    }

    /// An empty or whitespace-only label is rejected with InvalidRule.
    /// An absent label (None) is accepted.
    #[test]
    fn an_empty_label_is_rejected() {
        let err = validate_label(Some(""), "x").expect_err("empty label must be rejected");
        assert!(matches!(err, RedactifyError::InvalidRule(_)));

        let err =
            validate_label(Some("   "), "x").expect_err("whitespace-only label must be rejected");
        assert!(matches!(err, RedactifyError::InvalidRule(_)));

        // Absent label is still accepted
        assert!(validate_label(None, "x").is_ok());
    }

    #[test]
    fn an_absent_label_is_accepted() {
        assert!(validate_label(None, "x").is_ok());
    }

    /// add_rule_impl refuses a rule with an empty label and leaves the session unchanged.
    #[test]
    fn add_rule_refuses_an_empty_label() {
        let session = Session::in_temp();
        let rule = RedactionRule {
            id: "r1".to_string(),
            name: "test".to_string(),
            pattern: "SECRET".to_string(),
            match_type: crate::models::MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: crate::models::RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: Some("   ".to_string()),
            ..Default::default()
        };

        let result = add_rule_impl(rule, &session);
        assert!(matches!(result, Err(RedactifyError::InvalidRule(_))));
        assert!(session.rules.lock().expect("rules").is_empty());
    }

    /// set_rules_impl refuses a rule set containing an empty label and leaves existing rules unchanged.
    #[test]
    fn set_rules_refuses_an_empty_label() {
        let session = Session::in_temp();
        // First add a valid rule
        let valid_rule = RedactionRule {
            id: "r1".to_string(),
            name: "valid".to_string(),
            pattern: "VALID-PATTERN".to_string(),
            match_type: crate::models::MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: crate::models::RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: Some("VALID-LABEL".to_string()),
            ..Default::default()
        };
        add_rule_impl(valid_rule, &session).expect("valid rule added");

        // Now try to set rules with an empty label
        let bad_rules = vec![RedactionRule {
            id: "r2".to_string(),
            name: "bad".to_string(),
            pattern: "BAD".to_string(),
            match_type: crate::models::MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: crate::models::RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: Some("".to_string()),
            ..Default::default()
        }];

        let result = set_rules_impl(bad_rules, &session);
        assert!(matches!(result, Err(RedactifyError::InvalidRule(_))));

        // The original rule should still be there
        let rules = session.rules.lock().expect("rules");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].id, "r1");
    }

    /// validate_rule_impl reports an empty label as invalid.
    #[test]
    fn validate_rule_reports_an_empty_label() {
        let rule = RedactionRule {
            id: "r1".to_string(),
            name: "test".to_string(),
            pattern: "SECRET".to_string(),
            match_type: crate::models::MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: crate::models::RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: Some("".to_string()),
            ..Default::default()
        };

        let result = validate_rule_impl(&rule);
        assert!(!result.valid);
        assert!(result.error.is_some());
        let error = result.error.unwrap();
        assert!(
            error.contains("label"),
            "error should mention label: {}",
            error
        );
    }

    #[test]
    fn a_well_formed_label_is_accepted() {
        for label in [
            "SSN",
            "AU-TFN",
            "CARD-NO",
            "API-KEY",
            "A1",
            "CONNECTION-STRING",
        ] {
            assert!(
                validate_label(Some(label), "unrelated-pattern").is_ok(),
                "{label} should be accepted"
            );
        }
    }

    /// The reported defect: a rule for `total` labelled `TOTAL` writes
    /// `[REDACTED-TOTAL-0001]`, so the document still reads as `total`.
    #[test]
    fn a_label_that_repeats_the_pattern_is_rejected() {
        assert!(validate_label(Some("TOTAL"), "total").is_err());
    }

    #[test]
    fn a_label_that_repeats_the_pattern_in_another_case_is_rejected() {
        assert!(validate_label(Some("total"), "TOTAL").is_err());
        assert!(validate_label(Some("ToTaL"), "total").is_err());
    }

    #[test]
    fn a_label_containing_the_pattern_is_rejected() {
        // `[REDACTED-ACCOUNT-NO-0001]` for the pattern `account` still prints
        // the word.
        assert!(validate_label(Some("ACCOUNT-NO"), "account").is_err());
    }

    #[test]
    fn a_label_the_pattern_contains_is_rejected() {
        // The pattern `my-total-amount` labelled `TOTAL` discloses `total`.
        assert!(validate_label(Some("TOTAL"), "my-total-amount").is_err());
    }

    #[test]
    fn separators_do_not_hide_a_disclosing_label() {
        // `T-O-T-A-L` reads as `total` just as plainly.
        assert!(validate_label(Some("T-O-T-A-L"), "total").is_err());
        assert!(validate_label(Some("TOTAL"), "t o t a l").is_err());
    }

    #[test]
    fn a_label_naming_the_kind_of_value_is_accepted() {
        // This is the point of the feature: a noun for the category, which
        // says what was removed without repeating it.
        assert!(validate_label(Some("AMOUNT"), "total").is_ok());
        assert!(validate_label(Some("SSN"), r"\d{3}-\d{2}-\d{4}").is_ok());
        assert!(validate_label(Some("EMAIL"), r"[\w.]+@[\w.]+").is_ok());
    }

    #[test]
    fn a_pattern_with_no_comparable_text_does_not_reject_a_label() {
        // `\d+` normalises to nothing, so there is no value to compare with
        // and the label cannot be a leak of it.
        assert!(validate_label(Some("NUMBER"), r"\d+").is_ok());
    }

    #[test]
    fn the_reported_rule_set_is_rejected() {
        let mut reported = rule("rule-total", "total");
        reported.label = Some("TOTAL".to_string());

        assert!(
            validate_rule_set(&[reported]).is_err(),
            "a label that prints the value must not reach the engine"
        );
    }

    #[test]
    fn a_rule_set_with_a_bad_label_is_rejected() {
        let mut bad = rule("preset:pii:ssn", r"\d{3}-\d{2}-\d{4}");
        bad.label = Some("BAD]INJECT".to_string());

        assert!(validate_rule_set(&[bad]).is_err());
    }

    #[test]
    fn a_label_suggestion_refuses_an_empty_pattern() {
        let error = suggest_label_impl("", "some document text").expect_err("should reject");
        assert!(
            matches!(error, RedactifyError::InvalidRule(ref message)
                if message.contains("non-empty match value")),
            "expected the empty-pattern error, got {error:?}"
        );
    }

    #[test]
    fn a_label_suggestion_refuses_a_whitespace_pattern() {
        assert!(suggest_label_impl("   ", "some document text").is_err());
    }

    #[test]
    fn a_suggestion_that_discloses_the_pattern_is_withheld() {
        // The engine can only return what it returns, so the guard is factored
        // out and tested with constructed labels: the same check a typed label
        // goes through, applied to the suggested one.
        assert_eq!(safe_suggestion(Some("TOTAL".to_string()), "total"), None);
        assert_eq!(
            safe_suggestion(Some("ACCOUNT-NO".to_string()), "account"),
            None
        );
    }

    #[test]
    fn a_suggestion_longer_than_thirty_two_characters_is_withheld() {
        let long = "A".repeat(MAX_LABEL_LEN + 1);
        assert_eq!(safe_suggestion(Some(long), "total"), None);
    }

    #[test]
    fn a_safe_suggestion_is_passed_through() {
        assert_eq!(
            safe_suggestion(Some("AMOUNT".to_string()), "total"),
            Some("AMOUNT".to_string())
        );
    }

    #[test]
    fn an_absent_suggestion_stays_none() {
        assert_eq!(safe_suggestion(None, "total"), None);
    }

    // ------------------------------------------------------------------
    // FR-015: delete, rename, import and export of custom presets
    // ------------------------------------------------------------------

    /// Each test points the configuration directory at its own sandbox, so a
    /// preset read or write never reaches the developer's real configuration.
    struct ConfigSandbox(
        std::path::PathBuf,
        #[allow(dead_code)] // held only for its Drop
        std::sync::MutexGuard<'static, ()>,
    );

    impl ConfigSandbox {
        fn new(tag: &str) -> Self {
            // REDACTIFY_CONFIG_DIR is process-global, so the tests that use it
            // take turns: cargo runs tests in parallel threads.
            static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let dir =
                std::env::temp_dir().join(format!("redactify-fr015-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::env::set_var("REDACTIFY_CONFIG_DIR", &dir);
            Self(dir, guard)
        }
    }

    impl Drop for ConfigSandbox {
        fn drop(&mut self) {
            std::env::remove_var("REDACTIFY_CONFIG_DIR");
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn a_saved_preset(tag: &str, name: &str) -> (Session, ConfigSandbox) {
        let sandbox = ConfigSandbox::new(tag);
        let session = Session::in_temp();
        save_custom_preset_impl(name, vec![rule("r1", "total")], &session).unwrap();
        (session, sandbox)
    }

    #[test]
    fn a_preset_cannot_borrow_a_reserved_rule_id() {
        let _sandbox = ConfigSandbox::new("reserved");
        let session = Session::in_temp();
        for id in ["preset:pii:pii-ssn", "candidate-1", "reference:x"] {
            assert!(
                save_custom_preset_impl("Mine", vec![rule(id, "total")], &session).is_err(),
                "{id} was accepted"
            );
        }
    }

    #[test]
    fn a_custom_preset_can_be_deleted() {
        let (session, _sandbox) = a_saved_preset("delete", "Mine");
        delete_custom_preset_impl("Mine", &session).unwrap();
        assert!(!list_custom_presets_impl(&session)
            .unwrap()
            .contains(&"Mine".to_string()));
        // The deletion reached the disk too: a fresh session must not see it.
        let cold = Session::in_temp();
        assert!(!list_custom_presets_impl(&cold)
            .unwrap()
            .contains(&"Mine".to_string()));
    }

    /// Audit 2026-12-22, faults 3 and 4: after a restart the saved presets
    /// were missing, the next save overwrote the file with only itself, and a
    /// saved rule came back without its match type and case setting.
    #[test]
    fn saved_presets_and_their_settings_survive_a_restart() {
        let (_first_run, _sandbox) = a_saved_preset("restart", "A");
        let restarted = Session::in_temp();
        let shown = load_presets_impl(&restarted).unwrap();
        let a = shown["presets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|preset| preset["id"] == "custom:A")
            .expect("the saved preset is shown after a restart");
        assert_eq!(a["rules"][0]["match_type"], "preset");
        assert_eq!(a["rules"][0]["case_sensitive"], false);
        assert_eq!(a["rules"][0]["whole_word"], false);

        // Saving or deleting after the restart keeps the presets saved before it.
        save_custom_preset_impl("B", vec![rule("r2", "proposal")], &restarted).unwrap();
        let on_disk = crate::storage::load_custom_presets();
        assert!(on_disk.contains_key("A") && on_disk.contains_key("B"));
        delete_custom_preset_impl("B", &Session::in_temp()).unwrap();
        assert!(crate::storage::load_custom_presets().contains_key("A"));
    }

    #[test]
    fn deleting_an_unknown_preset_is_reported_not_silent() {
        let (session, _sandbox) = a_saved_preset("delete-unknown", "Mine");
        assert!(delete_custom_preset_impl("Other", &session).is_err());
        // The named preset survives a failed delete.
        assert!(list_custom_presets_impl(&session)
            .unwrap()
            .contains(&"Mine".to_string()));
    }

    #[test]
    fn a_built_in_preset_cannot_be_deleted() {
        let session = Session::in_temp();
        assert!(delete_custom_preset_impl("pii", &session).is_err());
    }

    #[test]
    fn a_custom_preset_can_be_renamed() {
        let (session, _sandbox) = a_saved_preset("rename", "Old name");
        rename_custom_preset_impl("Old name", "New name", &session).unwrap();
        let names = list_custom_presets_impl(&session).unwrap();
        assert!(names.contains(&"New name".to_string()));
        assert!(!names.contains(&"Old name".to_string()));
        // The rules travelled with the name.
        let cold = Session::in_temp();
        let presets = crate::storage::load_custom_presets();
        assert!(presets.contains_key("New name"));
        assert_eq!(presets["New name"].len(), 1);
        let _ = cold;
    }

    #[test]
    fn a_rename_to_an_existing_name_is_refused_and_keeps_both() {
        let (session, _sandbox) = a_saved_preset("rename-clash", "First");
        save_custom_preset_impl("Second", vec![rule("r2", "proposal")], &session).unwrap();
        assert!(rename_custom_preset_impl("Second", "First", &session).is_err());
        let names = list_custom_presets_impl(&session).unwrap();
        assert!(names.contains(&"First".to_string()) && names.contains(&"Second".to_string()));
    }

    #[test]
    fn a_rename_to_an_empty_name_is_refused() {
        let (session, _sandbox) = a_saved_preset("rename-empty", "Mine");
        assert!(rename_custom_preset_impl("Mine", "   ", &session).is_err());
    }

    #[test]
    fn a_preset_can_be_exported_and_imported_again() {
        let (session, _sandbox) = a_saved_preset("roundtrip", "Travelling");
        let dir =
            std::env::temp_dir().join(format!("redactify-fr015-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("travelling.json");
        export_custom_preset_impl("Travelling", &file.to_string_lossy(), &session).unwrap();

        // A different session imports the file under its recorded name.
        let fresh = Session::in_temp();
        let imported = import_custom_preset_impl(&file.to_string_lossy(), &fresh).unwrap();
        assert_eq!(imported, "Travelling");
        assert!(list_custom_presets_impl(&fresh)
            .unwrap()
            .contains(&"Travelling".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_exported_preset_carries_its_schema_and_rules() {
        let (session, _sandbox) = a_saved_preset("export-shape", "Shaped");
        let dir =
            std::env::temp_dir().join(format!("redactify-fr015-shape-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shaped.json");
        export_custom_preset_impl("Shaped", &file.to_string_lossy(), &session).unwrap();
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(value["schema"], 1);
        assert_eq!(value["kind"], "redactify-preset");
        assert_eq!(value["name"], "Shaped");
        assert_eq!(value["rules"][0]["pattern"], "total");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_import_validates_its_rules() {
        let (session, _sandbox) = a_saved_preset("import-validate", "Good");
        let dir = std::env::temp_dir().join(format!("redactify-fr015-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("bad.json");
        // An empty label is rejected at validation time (TRD 57), so the import
        // must refuse the file rather than store the rule.
        std::fs::write(
            &file,
            r#"{"name": "Bad", "rules": [{"id": "r1", "name": "r1", "pattern": "total",
                 "match_type": "literal", "case_sensitive": false, "whole_word": false,
                 "enabled": true, "label": ""}]}"#,
        )
        .unwrap();
        assert!(import_custom_preset_impl(&file.to_string_lossy(), &session).is_err());
        assert!(!list_custom_presets_impl(&session)
            .unwrap()
            .contains(&"Bad".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_import_refuses_a_traversal_path() {
        let (session, _sandbox) = a_saved_preset("import-traversal", "Good");
        assert!(import_custom_preset_impl("dir/../bad.json", &session).is_err());
        assert!(import_custom_preset_impl("./bad.json", &session).is_err());
    }

    #[test]
    fn an_import_refuses_a_non_json_file() {
        let (session, _sandbox) = a_saved_preset("import-ext", "Good");
        let dir = std::env::temp_dir().join(format!("redactify-fr015-ext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("preset.txt");
        std::fs::write(&file, "{}").unwrap();
        assert!(import_custom_preset_impl(&file.to_string_lossy(), &session).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The built-in presets plus any the user saved (PRD FR-011..FR-014).
///
/// Custom presets are merged in here rather than returned by a second command,
/// so the preset list the UI renders is always the whole picture. Without this
/// the "Saved Presets" tab had no source at all and could never show anything.
#[tauri::command]
pub fn load_presets(
    session: State<'_, Session>,
) -> std::result::Result<serde_json::Value, crate::error::ErrorPayload> {
    load_presets_impl(&session).map_err(Into::into)
}

/// The user's saved presets, read from disk into the session on first use.
///
/// Every change is written through to disk, so a session that holds none
/// reads them from disk. Reading the session alone lost every saved preset on
/// restart, and the next save then overwrote the file with only the new one
/// (audit 2026-12-22, fault 3).
fn custom_presets(
    session: &Session,
) -> Result<std::sync::MutexGuard<'_, std::collections::HashMap<String, Vec<RedactionRule>>>> {
    let mut guard = session
        .custom_presets
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    if guard.is_empty() {
        guard.extend(crate::storage::load_custom_presets());
    }
    Ok(guard)
}

/// The built-in presets plus any the user saved (PRD FR-011..FR-014).
pub fn load_presets_impl(session: &Session) -> Result<serde_json::Value> {
    let mut value = crate::presets::as_json();
    value["presets_folder"] = crate::preset_words::folder()
        .map_or(serde_json::Value::Null, |path| {
            path.to_string_lossy().into_owned().into()
        });
    if let Some(presets) = value
        .get_mut("presets")
        .and_then(|node| node.as_array_mut())
    {
        for preset in presets {
            let id = preset["id"].as_str().unwrap_or_default().to_string();
            let category = preset["rules"][0]["category"]
                .as_str()
                .unwrap_or("pii")
                .to_string();
            let extra = crate::preset_words::load(&id, &category);
            preset["extra_words"] = extra.words.into();
            preset["extra_words_problem"] = extra.problem.into();
            if let Some(rules) = preset["rules"].as_array_mut() {
                rules.extend(extra.rules);
            }
        }
    }

    let custom = custom_presets(session)?.clone();

    if let Some(presets) = value
        .get_mut("presets")
        .and_then(|node| node.as_array_mut())
    {
        let mut names: Vec<&String> = custom.keys().collect();
        names.sort();
        for name in names {
            let Some(rules) = custom.get(name) else {
                continue;
            };
            presets.push(serde_json::json!({
                "id": format!("custom:{name}"),
                "name": name,
                "description": "A preset you saved.",
                "protected": false,
                "rules": rules
                    .iter()
                    .map(|rule| serde_json::json!({
                        "id": rule.id,
                        "name": rule.name,
                        "pattern": rule.pattern,
                        // Without these the window rebuilt every saved rule as
                        // a case-sensitive preset pattern (audit fault 4).
                        "match_type": rule.match_type,
                        "case_sensitive": rule.case_sensitive,
                        "whole_word": rule.whole_word,
                        "category": format!("{:?}", rule.category).to_lowercase(),
                        "label": rule.label.clone().unwrap_or_default(),
                    }))
                    .collect::<Vec<_>>(),
            }));
        }
    }

    Ok(value)
}

/// Store a custom preset (PRD FR-014).
#[tauri::command]
pub fn save_custom_preset(
    name: String,
    rules: Vec<RedactionRule>,
    session: State<'_, Session>,
) -> std::result::Result<(), crate::error::ErrorPayload> {
    save_custom_preset_impl(&name, rules, &session).map_err(Into::into)
}

/// Store a custom preset (PRD FR-014).
pub fn save_custom_preset_impl(
    name: &str,
    rules: Vec<RedactionRule>,
    session: &Session,
) -> Result<()> {
    if crate::presets::is_protected(name) {
        return Err(RedactifyError::InvalidRule(
            "Built-in presets cannot be modified.".to_string(),
        ));
    }
    if name.trim().is_empty() {
        return Err(RedactifyError::InvalidRule(
            "A preset must have a name.".to_string(),
        ));
    }
    // A saved preset is written to disk, so a sealed candidate rule is stored
    // with its value: the user chose to keep it (TRD 54.6).
    let rules = unseal_all(rules, session)?;
    for rule in &rules {
        // These namespaces belong to built-in presets, candidates and
        // reference lists; a borrowed ID would replace or drop those rules.
        if ["preset:", "candidate-", "reference:"]
            .iter()
            .any(|p| rule.id.starts_with(p))
        {
            return Err(RedactifyError::InvalidRule(
                "A saved preset cannot use a reserved rule ID.".to_string(),
            ));
        }
        compile_rule(rule)?;
        // An empty or whitespace-only label is rejected at validation time
        // (TRD 57), so a saved or imported preset cannot smuggle one into the
        // session through the preset path instead of the rule path.
        validate_rule_label(rule)?;
        validate_rule_fields(rule)?;
    }

    let mut guard = custom_presets(session)?;
    guard.insert(name.to_string(), rules);
    // Written through to disk so a saved preset survives a restart. Holding it
    // only in the session made the feature look like it worked and then lose
    // the preset on the next launch.
    crate::storage::save_custom_presets(&guard)?;
    Ok(())
}

/// The user's custom preset names.
#[tauri::command]
pub fn list_custom_presets(
    session: State<'_, Session>,
) -> std::result::Result<Vec<String>, crate::error::ErrorPayload> {
    list_custom_presets_impl(&session).map_err(Into::into)
}

/// The user's custom preset names.
pub fn list_custom_presets_impl(session: &Session) -> Result<Vec<String>> {
    let mut names: Vec<String> = custom_presets(session)?.keys().cloned().collect();
    names.sort();
    Ok(names)
}

/// Delete a custom preset (PRD FR-015).
#[tauri::command]
pub fn delete_custom_preset(
    name: String,
    session: State<'_, Session>,
) -> std::result::Result<(), crate::error::ErrorPayload> {
    delete_custom_preset_impl(&name, &session).map_err(Into::into)
}

/// Delete a custom preset (PRD FR-015).
pub fn delete_custom_preset_impl(name: &str, session: &Session) -> Result<()> {
    if crate::presets::is_protected(name) {
        return Err(RedactifyError::InvalidRule(
            "Built-in presets cannot be deleted.".to_string(),
        ));
    }
    let mut guard = custom_presets(session)?;
    if guard.remove(name).is_none() {
        return Err(RedactifyError::InvalidRule(format!(
            "No custom preset named {name:?}."
        )));
    }
    crate::storage::save_custom_presets(&guard)?;
    Ok(())
}

/// Rename a custom preset (PRD FR-015).
#[tauri::command]
pub fn rename_custom_preset(
    old_name: String,
    new_name: String,
    session: State<'_, Session>,
) -> std::result::Result<(), crate::error::ErrorPayload> {
    rename_custom_preset_impl(&old_name, &new_name, &session).map_err(Into::into)
}

/// Rename a custom preset (PRD FR-015).
pub fn rename_custom_preset_impl(old_name: &str, new_name: &str, session: &Session) -> Result<()> {
    if crate::presets::is_protected(old_name) || crate::presets::is_protected(new_name) {
        return Err(RedactifyError::InvalidRule(
            "Built-in presets cannot be renamed.".to_string(),
        ));
    }
    if new_name.trim().is_empty() {
        return Err(RedactifyError::InvalidRule(
            "A preset must have a name.".to_string(),
        ));
    }
    let mut guard = custom_presets(session)?;
    let Some(rules) = guard.remove(old_name) else {
        return Err(RedactifyError::InvalidRule(format!(
            "No custom preset named {old_name:?}."
        )));
    };
    if guard.contains_key(new_name) {
        // Put the original back: a failed rename must not destroy the preset.
        guard.insert(old_name.to_string(), rules);
        return Err(RedactifyError::InvalidRule(format!(
            "A custom preset named {new_name:?} already exists."
        )));
    }
    guard.insert(new_name.to_string(), rules);
    crate::storage::save_custom_presets(&guard)?;
    Ok(())
}

/// Import a custom preset from a JSON file (PRD FR-015).
///
/// The path is one the user picked in the file dialog; the command still
/// refuses a path that is not a plain existing file, and a preset whose rules
/// fail validation, so a malformed file cannot smuggle a rule into the
/// session.
#[tauri::command]
pub fn import_custom_preset(
    path: String,
    session: State<'_, Session>,
) -> std::result::Result<String, crate::error::ErrorPayload> {
    import_custom_preset_impl(&path, &session).map_err(Into::into)
}

/// Import a custom preset from a JSON file (PRD FR-015).
/// A preset file's SHA-256 and whether the user pinned it (TRD 1.4 section
/// 59.6; DEF-17 option A). A pin says only "this exact file is one I
/// chose to trust"; it says nothing about who made the file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PresetFileInfo {
    pub sha256: String,
    pub trusted: bool,
}

fn preset_file_sha256(path: &str, session: &Session) -> Result<String> {
    use sha2::{Digest, Sha256};
    let file = preset_import_path(path)?;
    super::within_root(&file, super::session_root(session)?.as_deref())?;
    let size = std::fs::metadata(&file)
        .map_err(|_| RedactifyError::IoError)?
        .len();
    if size > MAX_PRESET_IMPORT_BYTES {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    let bytes = std::fs::read(&file).map_err(|_| RedactifyError::IoError)?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Hash a preset file and look it up in the trust pins.
pub fn inspect_preset_file_impl(path: &str, session: &Session) -> Result<PresetFileInfo> {
    let sha256 = preset_file_sha256(path, session)?;
    let trusted = crate::storage::load_settings()
        .trusted_preset_hashes
        .contains(&sha256);
    Ok(PresetFileInfo { sha256, trusted })
}

/// Pin a preset file's current SHA-256.
pub fn trust_preset_file_impl(path: &str, session: &Session) -> Result<PresetFileInfo> {
    let sha256 = preset_file_sha256(path, session)?;
    let mut settings = crate::storage::load_settings();
    if !settings.trusted_preset_hashes.contains(&sha256) {
        if settings.trusted_preset_hashes.len() >= crate::commands::settings::MAX_TRUSTED_PRESETS {
            return Err(RedactifyError::ResourceLimitExceeded);
        }
        settings.trusted_preset_hashes.push(sha256.clone());
        crate::commands::settings::validate_settings(&settings)?;
        crate::storage::save_settings(&settings)?;
    }
    Ok(PresetFileInfo {
        sha256,
        trusted: true,
    })
}

/// Remove one pin. Removing a pin that is not there is not an error.
pub fn untrust_preset_hash_impl(sha256: &str) -> Result<()> {
    let mut settings = crate::storage::load_settings();
    let before = settings.trusted_preset_hashes.len();
    settings.trusted_preset_hashes.retain(|pin| pin != sha256);
    if settings.trusted_preset_hashes.len() != before {
        crate::storage::save_settings(&settings)?;
    }
    Ok(())
}

/// Tauri command: a preset file's hash and whether it is trusted (TRD 59.6).
#[tauri::command]
pub fn inspect_preset_file(
    path: String,
    session: tauri::State<'_, Session>,
) -> std::result::Result<PresetFileInfo, crate::error::ErrorPayload> {
    inspect_preset_file_impl(&path, &session).map_err(Into::into)
}

/// Tauri command: show the folder of the user's words files in the system's file
/// manager (TRD 59.8). It takes no path, so the frontend can open no other
/// folder.
#[tauri::command(async)]
pub fn open_presets_folder() -> std::result::Result<(), crate::error::ErrorPayload> {
    open_presets_folder_impl().map_err(Into::into)
}

/// Create the words folder if it is missing and start the file manager on it.
fn open_presets_folder_impl() -> Result<()> {
    let folder = crate::preset_words::folder().ok_or(RedactifyError::IoError)?;
    std::fs::create_dir_all(&folder)?;
    file_manager(&dunce::canonicalize(&folder)?).spawn()?;
    Ok(())
}

/// The system's file manager with `folder` as its only argument.
fn file_manager(folder: &std::path::Path) -> std::process::Command {
    // By full path, so a program of the same name elsewhere is never run.
    #[cfg(windows)]
    let program = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()),
    )
    .join("explorer.exe");
    #[cfg(target_os = "macos")]
    let program = "/usr/bin/open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "/usr/bin/xdg-open";
    let mut command = std::process::Command::new(program); // source-review: justified D-172, the file manager by full path with the presets folder as its only argument
    command.arg(folder);
    command
}

/// Tauri command: pin a preset file's SHA-256 as trusted (TRD 59.6).
#[tauri::command]
pub fn trust_preset_file(
    path: String,
    session: tauri::State<'_, Session>,
) -> std::result::Result<PresetFileInfo, crate::error::ErrorPayload> {
    trust_preset_file_impl(&path, &session).map_err(Into::into)
}

/// Tauri command: remove a trusted preset pin (TRD 59.6).
#[tauri::command]
pub fn untrust_preset_hash(sha256: String) -> std::result::Result<(), crate::error::ErrorPayload> {
    untrust_preset_hash_impl(&sha256).map_err(Into::into)
}

/// Import a custom preset file after checking its size and rules (TRD 57).
/// Returns the preset's id.
pub fn import_custom_preset_impl(path: &str, session: &Session) -> Result<String> {
    let file = preset_import_path(path)?;
    super::within_root(&file, super::session_root(session)?.as_deref())?;
    // DEV-8 (TRD 57): bounded before it is read, so an oversized file is never
    // loaded into memory.
    let size = std::fs::metadata(&file)
        .map_err(|_| RedactifyError::IoError)?
        .len();
    if size > MAX_PRESET_IMPORT_BYTES {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    let text = std::fs::read_to_string(&file).map_err(|_| RedactifyError::IoError)?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| RedactifyError::InvalidDocument)?;
    // A file without `schema` is read as version 1; any other version is
    // refused rather than guessed at.
    match value.get("schema") {
        None => {}
        Some(version) if version.as_u64() == Some(PRESET_SCHEMA_VERSION) => {}
        Some(_) => return Err(RedactifyError::InvalidDocument),
    }
    if value
        .get("rules")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|rules| rules.len() > MAX_PRESET_IMPORT_RULES)
    {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    let name = match value.get("name").and_then(serde_json::Value::as_str) {
        Some(name) if !name.trim().is_empty() => name.trim().to_string(),
        _ => file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("imported")
            .to_string(),
    };
    let rules: Vec<RedactionRule> = serde_json::from_value(
        value
            .get("rules")
            .cloned()
            .ok_or(RedactifyError::InvalidDocument)?,
    )
    .map_err(|_| RedactifyError::InvalidDocument)?;
    save_custom_preset_impl(&name, rules, session)?;
    Ok(name)
}

/// Import limits (TRD 1.4 sections 13.0.2, 54.6 and 57; DEV-8).
pub const MAX_PRESET_IMPORT_BYTES: u64 = 1 << 20;
/// The most rules an imported preset file may hold.
pub const MAX_PRESET_IMPORT_RULES: usize = 1_000;
/// The preset file schema exports write and import accepts.
pub const PRESET_SCHEMA_VERSION: u64 = 1;

/// The file an import reads, refused unless it is a plain existing file.
///
/// A dialog hands the command an absolute path, but the command does not trust
/// its shape: a `..` component, a directory or a non-JSON name is rejected
/// before anything is read.
fn preset_import_path(path: &str) -> Result<std::path::PathBuf> {
    let file = std::path::PathBuf::from(path);
    if file.components().any(|component| {
        matches!(
            component,
            std::path::Component::ParentDir | std::path::Component::CurDir
        )
    }) {
        return Err(RedactifyError::PathNotPermitted);
    }
    if !file.is_file() {
        return Err(RedactifyError::InvalidDocument);
    }
    if file.extension().and_then(|ext| ext.to_str()) != Some("json") {
        return Err(RedactifyError::InvalidDocument);
    }
    Ok(file)
}

/// Export a custom preset to a JSON file (PRD FR-015).
#[tauri::command]
pub fn export_custom_preset(
    name: String,
    path: String,
    session: State<'_, Session>,
) -> std::result::Result<(), crate::error::ErrorPayload> {
    export_custom_preset_impl(&name, &path, &session).map_err(Into::into)
}

/// Export a custom preset to a JSON file (PRD FR-015).
pub fn export_custom_preset_impl(name: &str, path: &str, session: &Session) -> Result<()> {
    if crate::presets::is_protected(name) {
        return Err(RedactifyError::InvalidRule(
            "Built-in presets cannot be exported.".to_string(),
        ));
    }
    let rules = custom_presets(session)?
        .get(name)
        .cloned()
        .ok_or_else(|| RedactifyError::InvalidRule(format!("No custom preset named {name:?}.")))?;

    let file = std::path::PathBuf::from(path);
    if file.components().any(|component| {
        matches!(
            component,
            std::path::Component::ParentDir | std::path::Component::CurDir
        )
    }) {
        return Err(RedactifyError::PathNotPermitted);
    }
    if file.is_dir() {
        return Err(RedactifyError::PathNotPermitted);
    }
    super::validate_output_path(path, super::session_root(session)?.as_deref())?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|_| RedactifyError::IoError)?;
    }
    let payload = serde_json::json!({
        "schema": 1,
        "kind": "redactify-preset",
        "name": name,
        "rules": rules,
    });
    let text = serde_json::to_string_pretty(&payload).map_err(|_| RedactifyError::IoError)?;
    std::fs::write(&file, text).map_err(|_| RedactifyError::IoError)?;
    Ok(())
}

#[cfg(test)]
mod dev1_sealed_rules {
    //! TRD 17 / 54.6 (DEV-1): a candidate rule reaches the backend with
    //! an empty pattern and leaves it the same way.
    use super::*;
    use crate::models::{MatchType, RuleCategory};

    fn sealed(id: &str, label: Option<&str>) -> RedactionRule {
        RedactionRule {
            id: id.to_string(),
            name: "Email candidate (20 characters)".to_string(),
            pattern: String::new(),
            match_type: MatchType::Literal,
            case_sensitive: false,
            whole_word: true,
            enabled: true,
            replacement: None,
            category: RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: label.map(str::to_string),
            ..Default::default()
        }
    }

    fn session_with(id: &str, value: &str) -> Session {
        let session = Session::in_temp();
        session
            .candidate_values
            .lock()
            .expect("the lock")
            .insert(id.to_string(), value.to_string());
        session
    }

    #[test]
    fn set_rules_fills_the_pattern_and_list_rules_blanks_it() {
        let session = session_with("candidate-0-0", "ali.khan@example.org");
        set_rules_impl(vec![sealed("candidate-0-0", Some("EMAIL"))], &session)
            .expect("a sealed rule is accepted");
        assert_eq!(
            session.rules.lock().expect("the lock")[0].pattern,
            "ali.khan@example.org",
            "the engine gets the value"
        );
        let listed = list_rules_impl(&session).expect("listed");
        assert_eq!(listed[0].pattern, "", "the frontend does not");
    }

    #[test]
    fn an_unknown_sealed_id_is_refused() {
        let session = Session::in_temp();
        let error = set_rules_impl(vec![sealed("candidate-7-3", None)], &session)
            .expect_err("nothing to fill in");
        assert_eq!(error.code(), "INVALID_RULE");
        let validation =
            validate_rule_in_session(sealed("candidate-7-3", None), &session).expect("runs");
        assert!(!validation.valid);
    }

    #[test]
    fn the_label_check_runs_on_the_sealed_value() {
        let session = session_with("candidate-0-1", "Aurora");
        let validation =
            validate_rule_in_session(sealed("candidate-0-1", Some("AURORA")), &session)
                .expect("runs");
        assert!(
            !validation.valid,
            "a label that prints the value is refused"
        );
        let validation =
            validate_rule_in_session(sealed("candidate-0-1", Some("PROJECT")), &session)
                .expect("runs");
        assert!(validation.valid, "{:?}", validation.error);
    }
}

#[cfg(test)]
mod dev8_import_limits {
    //! TRD 1.4 sections 13.0.2, 54.6, 57 (DEV-8).
    use super::*;

    fn import(body: &str) -> Result<String> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pack.json");
        std::fs::write(&path, body).unwrap();
        let session = Session::in_temp();
        let result = import_custom_preset_impl(&path.to_string_lossy(), &session);
        // The store is written through to disk; only refusals are asserted
        // here, so nothing is saved by these tests.
        result
    }

    fn rule_json(n: usize) -> String {
        format!(r#"{{"id":"r{n}","name":"r{n}","pattern":"value{n}","match_type":"literal"}}"#)
    }

    #[test]
    fn a_file_over_one_mebibyte_is_refused_before_it_is_read() {
        let body = format!(
            r#"{{"schema":1,"name":"big","rules":[],"pad":"{}"}}"#,
            "x".repeat(1 << 20)
        );
        assert_eq!(import(&body).unwrap_err().code(), "RESOURCE_LIMIT_EXCEEDED");
    }

    #[test]
    fn more_than_a_thousand_rules_is_refused() {
        let rules: Vec<String> = (0..=MAX_PRESET_IMPORT_RULES).map(rule_json).collect();
        let body = format!(
            r#"{{"schema":1,"name":"many","rules":[{}]}}"#,
            rules.join(",")
        );
        assert_eq!(import(&body).unwrap_err().code(), "RESOURCE_LIMIT_EXCEEDED");
    }

    #[test]
    fn an_unknown_schema_version_is_refused() {
        let body = format!(
            r#"{{"schema":2,"name":"future","rules":[{}]}}"#,
            rule_json(1)
        );
        assert_eq!(import(&body).unwrap_err().code(), "INVALID_DOCUMENT");
        let body = format!(
            r#"{{"schema":"1","name":"text","rules":[{}]}}"#,
            rule_json(1)
        );
        assert_eq!(import(&body).unwrap_err().code(), "INVALID_DOCUMENT");
    }
}

#[cfg(test)]
mod presets_folder {
    /// D-172: the program is named by its full path and gets the folder alone.
    #[test]
    fn the_file_manager_gets_the_folder_and_nothing_else() {
        let folder = std::path::Path::new("some folder & more");
        let command = super::file_manager(folder);
        assert!(std::path::Path::new(command.get_program()).is_absolute());
        assert_eq!(command.get_args().collect::<Vec<_>>(), [folder]);
        #[cfg(windows)]
        assert!(std::path::Path::new(command.get_program()).is_file());
    }
}
