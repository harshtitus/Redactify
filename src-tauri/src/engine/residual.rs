//! Residual-risk warnings (TRD 1.4 section 59.7).
//!
//! The first version is three deterministic checks over the REDACTED text:
//!
//! * **W1 person names** — person candidates (the §59.3 candidate detector)
//!   and user reference-list values that survive redaction and repeat at
//!   least a configurable number of times. Values an enabled rule already
//!   covers are excluded: the warning is for what the rules MISSED.
//! * **W2 dates near redactions** — a surviving match of an enabled
//!   date-classified rule inside the same sentence as a written tag.
//! * **W3 low-confidence OCR** — OCR words read below a fixed 0.80
//!   confidence, where detection is least reliable.
//!
//! Every warning is informational: it never blocks the job and never names a
//! value. The interface states that Redactify reduces disclosure risk but
//! cannot guarantee anonymity or complete detection.

use serde::{Deserialize, Serialize};

use crate::engine::candidates::{find_candidates, CandidateKind, CandidateOptions};
use crate::engine::matcher::{find_matches, find_matches_compiled, CompiledRules};
use crate::engine::pipeline::CancelToken;
use crate::models::RedactionRule;
use crate::Result;

/// The kind of residual risk a warning describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResidualWarningKind {
    /// A person-shaped value the enabled rules did not cover (W1).
    PersonName,
    /// A reference-list value that survived redaction (W1).
    ReferenceListValue,
    /// An unredacted date in the same sentence as a redaction (W2).
    DateNearRedaction,
    /// OCR text read below the confidence floor (W3).
    LowConfidenceOcr,
}

/// One residual-risk warning.
///
/// The message never quotes the value: it names the kind, the location and a
/// count, so a warning can be persisted in a recovery container without
/// becoming a second copy of the text it flags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResidualWarning {
    pub kind: ResidualWarningKind,
    pub message: String,
    pub location: String,
}

/// How the residual-risk pass runs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResidualRiskOptions {
    /// The settings toggle (§59.7): warnings can be switched off, default on.
    pub enabled: bool,
    /// W1: a surviving person candidate must repeat at least this many times
    /// (configurable, default 2).
    pub person_threshold: usize,
    /// W3: the fixed OCR confidence floor (TRD section 59.7: 0.80).
    pub ocr_confidence_floor: f32,
}

impl Default for ResidualRiskOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            person_threshold: 2,
            ocr_confidence_floor: 0.80,
        }
    }
}

/// One OCR word read below the confidence floor, reported by an adapter.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LowConfidenceOcrWord {
    pub segment_id: String,
    pub location: String,
    pub confidence: f32,
}

/// One redacted segment, as the residual pass sees it.
pub struct SegmentInput<'a> {
    pub segment_id: &'a str,
    pub location: &'a str,
    /// The text as it was WRITTEN to the output: tags in place of values.
    pub replaced_text: &'a str,
}

/// The rules W2 runs: every enabled rule the user classified as a date rule.
///
/// A rule is date-classified when its name or label names a date. The TRD's
/// rule (section 59.7) is that only dates matched by enabled date rules are flagged, so a
/// job with no date rule produces no W2 warnings at all.
fn date_rules(rules: &[RedactionRule]) -> Vec<&RedactionRule> {
    rules
        .iter()
        .filter(|rule| rule.enabled)
        .filter(|rule| {
            let named = rule.name.to_lowercase().contains("date")
                || rule
                    .label
                    .as_deref()
                    .is_some_and(|label| label.to_lowercase().contains("date"));
            named
        })
        .collect()
}

/// A sentence is a line, or a run ended by `.`, `!` or `?` followed by
/// whitespace or the end of the text. Abbreviation-heavy sentences may split
/// early, which only makes the check MORE sensitive, never less.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        let ends = match byte {
            b'.' | b'!' | b'?' => bytes
                .get(index + 1)
                .is_none_or(|next| next.is_ascii_whitespace()),
            b'\n' => true,
            _ => false,
        };
        if ends {
            let sentence = &text[start..=index];
            if !sentence.trim().is_empty() {
                out.push(sentence);
            }
            start = index + 1;
        }
    }
    if start < text.len() && !text[start..].trim().is_empty() {
        out.push(&text[start..]);
    }
    out
}

/// Is the candidate value already covered by an enabled rule?
///
/// The value is run through the same matcher the job used: any match at all
/// means the rule machinery owns this value, so its survival is not a missed
/// detection the warning exists to name.
fn covered_by_rules(value: &str, rules: &CompiledRules<'_>, cancel: &CancelToken) -> bool {
    find_matches_compiled(value, rules, cancel)
        .map(|matches| !matches.is_empty())
        .unwrap_or(false)
}

/// Assess the redacted output and return the residual-risk warnings.
///
/// The order is fixed (W1, then W2, then W3) so the same document always
/// produces the same list: the warnings are persisted, and a stable order is
/// what makes two runs comparable.
pub fn assess(
    segments: &[SegmentInput<'_>],
    written_tags: &[String],
    rules: &[RedactionRule],
    reference_values: &[String],
    low_confidence: &[LowConfidenceOcrWord],
    opts: &ResidualRiskOptions,
    cancel: &CancelToken,
) -> Result<Vec<ResidualWarning>> {
    if !opts.enabled {
        return Ok(Vec::new());
    }
    let mut warnings = Vec::new();
    // Compiled once: W1 tests every candidate and reference value against
    // every rule.
    let compiled = CompiledRules::new(rules);

    // W1: surviving person candidates and reference-list values.
    let candidate_opts = CandidateOptions {
        min_score: 0.5,
        kinds: vec![CandidateKind::Person],
        max_results: 0,
        // W1 does not use the keyword window; it serves review only (TRD 59.5).
        keyword_window: 0,
        extra_keywords: Vec::new(),
        name_sequences: false,
    };
    for segment in segments {
        cancel.check()?;
        // Lower-cased once per segment for every count below.
        let lowered = segment.replaced_text.to_lowercase();
        let candidates = find_candidates(&[segment.replaced_text], &candidate_opts);
        for candidate in candidates {
            // The candidate's own count counts CONTEXT hits (honorifics,
            // labels), not occurrences; the warning is about repetition, so
            // the value is recounted in the redacted text itself.
            let occurrences = count_whole_word_lowered(&lowered, &candidate.value);
            if occurrences < opts.person_threshold {
                continue;
            }
            if covered_by_rules(&candidate.value, &compiled, cancel) {
                continue;
            }
            warnings.push(ResidualWarning {
                kind: ResidualWarningKind::PersonName,
                message: format!(
                    "the name-like value at {} appears {} times but is not covered by any enabled rule; review whether it must be redacted",
                    segment.location, occurrences
                ),
                location: segment.location.to_string(),
            });
        }

        for value in reference_values {
            if value.trim().is_empty() {
                continue;
            }
            let count = count_whole_word_lowered(&lowered, value);
            if count >= opts.person_threshold.max(1) && !covered_by_rules(value, &compiled, cancel)
            {
                warnings.push(ResidualWarning {
                    kind: ResidualWarningKind::ReferenceListValue,
                    message: format!(
                        "a reference-list value appears {} times at {} and is not covered by any enabled rule; review whether it must be redacted",
                        count, segment.location
                    ),
                    location: segment.location.to_string(),
                });
            }
        }
    }

    // W2: an unredacted date in the same sentence as a written tag.
    let dates = date_rules(rules);
    if !dates.is_empty() && !written_tags.is_empty() {
        for segment in segments {
            cancel.check()?;
            for sentence in sentences(segment.replaced_text) {
                let has_tag = written_tags
                    .iter()
                    .any(|tag| sentence.contains(tag.as_str()));
                if !has_tag {
                    continue;
                }
                let has_date = dates.iter().any(|rule| {
                    !find_matches(sentence, std::slice::from_ref(*rule), cancel)
                        .map(|matches| matches.is_empty())
                        .unwrap_or(true)
                });
                if has_date {
                    warnings.push(ResidualWarning {
                        kind: ResidualWarningKind::DateNearRedaction,
                        message: format!(
                            "an unredacted date shares a sentence with a redaction at {}; dates next to redacted values can re-identify them",
                            segment.location
                        ),
                        location: segment.location.to_string(),
                    });
                }
            }
        }
    }

    // W3: low-confidence OCR, aggregated per segment.
    let mut per_segment: std::collections::BTreeMap<&str, (usize, &str)> =
        std::collections::BTreeMap::new();
    for word in low_confidence {
        if word.confidence < opts.ocr_confidence_floor {
            let entry = per_segment
                .entry(word.segment_id.as_str())
                .or_insert((0, word.location.as_str()));
            entry.0 += 1;
        }
    }
    for (count, location) in per_segment.values() {
        warnings.push(ResidualWarning {
            kind: ResidualWarningKind::LowConfidenceOcr,
            message: format!(
                "{count} OCR words at {location} were read below {:.2} confidence; detection there is less reliable and values may have been missed",
                opts.ocr_confidence_floor
            ),
            location: (*location).to_string(),
        });
    }

    Ok(warnings)
}

/// Case-insensitive whole-word occurrence count, mirroring the Python
/// reference-list matcher so both engines count the same way.
///
/// `lowered` is the text already lower-cased: a segment checked against many
/// values (a reference list holds up to 100 000) is lower-cased once rather
/// than once per value.
fn count_whole_word_lowered(lowered: &str, value: &str) -> usize {
    let needle = value.trim().to_lowercase();
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0usize;
    let mut from = 0usize;
    while let Some(found) = lowered[from..].find(&needle) {
        let start = from + found;
        let end = start + needle.len();
        let before_ok = lowered[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = lowered[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            count += 1;
        }
        from = end;
    }
    count
}

/// A short human-readable location for a warning ("page 3", "paragraph 5").
///
/// Warnings are persisted, so the text is fixed and never carries a value.
pub fn describe_location(location: &crate::models::DocumentLocation) -> String {
    use crate::models::DocumentLocation::*;
    match location {
        TextOffset { start, .. } => format!("text offset {start}"),
        Pdf { page, .. } => format!("page {page}"),
        Spreadsheet { sheet, cell } => format!("sheet {sheet} cell {cell}"),
        Word { paragraph, .. } => format!("paragraph {paragraph}"),
        PowerPoint { slide, shape } => format!("slide {slide} shape {shape}"),
        Image { page, .. } => match page {
            Some(page) => format!("image on page {page}"),
            None => "image".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MatchType, RuleCategory};

    fn rule(id: &str, pattern: &str, name: &str) -> RedactionRule {
        RedactionRule {
            id: id.to_string(),
            name: name.to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Regex,
            case_sensitive: false,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        }
    }

    fn segment<'a>(text: &'a str) -> SegmentInput<'a> {
        SegmentInput {
            segment_id: "s1",
            location: "page 1",
            replaced_text: text,
        }
    }

    #[test]
    fn a_repeated_surviving_person_name_is_flagged() {
        // TRD 1.4 section 59.7 W1: a name the rules missed, twice.
        let text = "Name: Jane Smith. Then Jane Smith left again.";
        let warnings = assess(
            &[segment(text)],
            &[],
            &[],
            &[],
            &[],
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert!(warnings
            .iter()
            .any(|w| w.kind == ResidualWarningKind::PersonName));
    }

    #[test]
    fn a_single_occurrence_is_below_the_default_threshold() {
        let warnings = assess(
            &[segment("Jane Smith called once.")],
            &[],
            &[],
            &[],
            &[],
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert!(!warnings
            .iter()
            .any(|w| w.kind == ResidualWarningKind::PersonName));
    }

    #[test]
    fn a_name_an_enabled_rule_covers_is_not_flagged() {
        // TRD section 59.7: values matched by an enabled rule are excluded.
        let rules = vec![rule("r1", "Jane Smith", "name rule")];
        let text = "Name: Jane Smith. Then Jane Smith left again.";
        let warnings = assess(
            &[segment(text)],
            &[],
            &rules,
            &[],
            &[],
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert!(!warnings
            .iter()
            .any(|w| w.kind == ResidualWarningKind::PersonName));
    }

    #[test]
    fn a_reference_list_value_that_survives_is_flagged() {
        let text = "Contact alice.wonder@example.org or alice.wonder@example.org.";
        let warnings = assess(
            &[segment(text)],
            &[],
            &[],
            &["alice.wonder@example.org".to_string()],
            &[],
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert!(warnings
            .iter()
            .any(|w| w.kind == ResidualWarningKind::ReferenceListValue));
    }

    #[test]
    fn a_date_in_the_same_sentence_as_a_tag_is_flagged() {
        // TRD 1.4 section 59.7 W2: only dates matched by enabled
        // date rules count.
        let rules = vec![rule("r-date", r"\b\d{2}/\d{2}/\d{4}\b", "Invoice date")];
        let text = "On 12/03/2024 the [RDT-SSN-0001] was filed.";
        let warnings = assess(
            &[segment(text)],
            &["[RDT-SSN-0001]".to_string()],
            &rules,
            &[],
            &[],
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert!(warnings
            .iter()
            .any(|w| w.kind == ResidualWarningKind::DateNearRedaction));
    }

    #[test]
    fn no_date_rule_produces_no_date_warning() {
        let text = "On 12/03/2024 the [RDT-SSN-0001] was filed.";
        let warnings = assess(
            &[segment(text)],
            &["[RDT-SSN-0001]".to_string()],
            &[],
            &[],
            &[],
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert!(!warnings
            .iter()
            .any(|w| w.kind == ResidualWarningKind::DateNearRedaction));
    }

    #[test]
    fn a_date_far_from_any_tag_is_not_flagged() {
        let rules = vec![rule("r-date", r"\b\d{2}/\d{2}/\d{4}\b", "Invoice date")];
        // Two sentences: the date is not in the tagged sentence.
        let text = "The [RDT-SSN-0001] was filed. It happened on 12/03/2024.";
        let warnings = assess(
            &[segment(text)],
            &["[RDT-SSN-0001]".to_string()],
            &rules,
            &[],
            &[],
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert!(!warnings
            .iter()
            .any(|w| w.kind == ResidualWarningKind::DateNearRedaction));
    }

    #[test]
    fn low_confidence_ocr_words_are_aggregated_per_segment() {
        // TRD 1.4 section 59.7 W3: fixed floor 0.80.
        let low = vec![
            LowConfidenceOcrWord {
                segment_id: "s1".to_string(),
                location: "page 2".to_string(),
                confidence: 0.42,
            },
            LowConfidenceOcrWord {
                segment_id: "s1".to_string(),
                location: "page 2".to_string(),
                confidence: 0.55,
            },
            LowConfidenceOcrWord {
                segment_id: "s1".to_string(),
                location: "page 2".to_string(),
                confidence: 0.95,
            },
        ];
        let warnings = assess(
            &[segment("text")],
            &[],
            &[],
            &[],
            &low,
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        let ocr: Vec<_> = warnings
            .iter()
            .filter(|w| w.kind == ResidualWarningKind::LowConfidenceOcr)
            .collect();
        assert_eq!(ocr.len(), 1, "one warning per segment, not per word");
        assert!(ocr[0].message.contains("2 OCR words"));
    }

    #[test]
    fn the_toggle_silences_every_warning() {
        // TRD section 59.7: the settings switch disables the whole pass.
        let opts = ResidualRiskOptions {
            enabled: false,
            ..ResidualRiskOptions::default()
        };
        let low = vec![LowConfidenceOcrWord {
            segment_id: "s1".to_string(),
            location: "page 1".to_string(),
            confidence: 0.1,
        }];
        let warnings = assess(
            &[segment("Jane Smith met Jane Smith.")],
            &[],
            &[],
            &[],
            &low,
            &opts,
            &CancelToken::new(),
        )
        .unwrap();
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_warning_never_quotes_the_value() {
        // The messages are persisted in the recovery container, so they must
        // not become a second copy of the text they flag.
        let text = "Name: Jane Smith. Then Jane Smith left again.";
        let warnings = assess(
            &[segment(text)],
            &[],
            &[],
            &["Jane Smith".to_string()],
            &[],
            &ResidualRiskOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        for warning in &warnings {
            assert!(
                !warning.message.contains("Jane Smith"),
                "a warning must not quote the value: {}",
                warning.message
            );
        }
    }
}
