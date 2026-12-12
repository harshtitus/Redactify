//! Replacement application (TRD section 20).
//!
//! Spans are applied right-to-left so earlier offsets stay valid, and each
//! span is applied exactly once. Replacement text is never re-scanned, so a
//! replacement that itself contains a match cannot trigger another rule.

use crate::engine::matcher::MatchSpan;

/// The fixed tag written when a job sets none, and the fallback when a labelled
/// rule has no usable label (TRD 1.4 sections 38.1 and 73: default `[RDT]`).
pub const DEFAULT_TAG: &str = "[RDT]";

/// How a match is replaced.
///
/// Every variant is either a unit variant or a struct variant, and none is a
/// newtype. That is not a style choice: serde cannot internally tag a newtype
/// variant that wraps a primitive, so `Character(char)` and `Fixed(String)`
/// would fail to serialise at all -- including `Fixed`, the default mode. A
/// struct variant keeps the single `{"kind": ...}` map shape for every mode.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ReplacementMode {
    /// One blanking character per matched character. Preserves document
    /// length, and preserves newlines so line structure survives.
    ///
    /// TRD section 38.1 names this `Blank` and specifies a space as the fill:
    /// a space is invisible, so the document reads as a gap rather than as a
    /// field of blocks that draw attention to where the secret was.
    Blank {
        /// The character written for each matched character.
        fill: char,
    },
    /// A literal tag such as `[REDACTED]`.
    Fixed {
        /// The exact text written in place of a match.
        value: String,
    },
    /// A tag naming the kind of value and numbering the distinct values:
    /// `[REDACTED-SSN-0001]`, `[REDACTED-CARD-NO-0002]`.
    ///
    /// The prefix travels with the mode rather than with the job, because the
    /// prefix is part of what the tag looks like and TRD section 38.1 defines
    /// it here. An empty prefix is valid and produces `[SSN-0001]`.
    ///
    /// The label and number are supplied per span by [`labelled_tag`], because
    /// they depend on the rule that matched, which [`replacement_for`] does not
    /// receive. For a labelled job the pipeline applies each tag itself and does not call
    /// [`apply_spans`].
    Labelled {
        /// What the tag starts with, before the label. Defaults to
        /// [`DEFAULT_LABEL_PREFIX`]; may be empty.
        #[serde(default = "default_labelled_prefix")]
        prefix: String,
    },
}

/// Build the tag for a labelled replacement.
///
/// A rule with no label, or one that is empty after trimming, falls back to the
/// default tag rather than writing a malformed one such as `[REDACTED--0001]`
/// (TRD section 38.1.1).
///
/// The number is written verbatim: it is formatted by the registry, so this
/// must not re-format it.
///
/// Validation (in `commands::rules::validate_label`) rejects an empty or
/// whitespace-only label, so the fallback to `DEFAULT_TAG` for an empty label
/// is defensive and not reachable through validated paths (`add_rule`,
/// `set_rules`, `validate_rule`).
pub fn labelled_tag(prefix: &str, label: Option<&str>, number: &str) -> String {
    match label.map(str::trim) {
        Some(label) if !label.is_empty() && prefix.is_empty() => format!("[{label}-{number}]"),
        Some(label) if !label.is_empty() => format!("[{prefix}-{label}-{number}]"),
        _ => DEFAULT_TAG.to_string(),
    }
}

/// The prefix a labelled tag starts with unless the user sets another.
/// TRD 1.4 section 40.2: the labelled tag
/// prefix is `RDT`, and the fixed tag is `[RDT]` ([`DEFAULT_TAG`]).
pub const DEFAULT_LABEL_PREFIX: &str = "RDT";

/// The longest label a tag accepts (TRD section 13.0.1), so a tag cannot dominate
/// the text it replaces. Defined here rather than in the command layer because
/// label derivation in the engine is bounded by the same limit.
pub const MAX_LABEL_LEN: usize = 32;

/// The prefix a deserialised `Labelled` mode falls back to.
fn default_labelled_prefix() -> String {
    DEFAULT_LABEL_PREFIX.to_string()
}

/// The `Labelled` mode with the default prefix.
///
/// A convenience for callers that do not let the user change the prefix, so
/// they do not each have to spell out `DEFAULT_LABEL_PREFIX`.
pub fn labelled_with_default_prefix() -> ReplacementMode {
    ReplacementMode::Labelled {
        prefix: DEFAULT_LABEL_PREFIX.to_string(),
    }
}

/// Check a labelled-tag prefix (TRD sections 13.0.1 and 38.1.1): empty, or at most
/// 32 ASCII letters, digits and hyphens, so a prefix can never close or break
/// its tag.
///
/// Rejected with [`RedactifyError::InvalidSettings`] rather than `InvalidRule`:
/// the prefix is a setting, not a rule, and TRD section 13.0.1 names this
/// variant. The message names the constraint that failed.
pub fn validate_label_prefix(prefix: &str) -> crate::error::Result<()> {
    if prefix.len() > 32 {
        return Err(crate::error::RedactifyError::InvalidSettings(
            "the label prefix must be at most 32 characters".to_string(),
        ));
    }
    if !prefix
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(crate::error::RedactifyError::InvalidSettings(
            "the label prefix may contain only letters, digits and hyphens".to_string(),
        ));
    }
    Ok(())
}

/// The prefix a mode carries, or the default when the mode is not `Labelled`.
pub fn prefix_of(mode: &ReplacementMode) -> &str {
    match mode {
        ReplacementMode::Labelled { prefix } => prefix,
        _ => DEFAULT_LABEL_PREFIX,
    }
}

/// Whether `pattern` holds any letter or digit of its own, as opposed to only
/// class escapes (`\d`, `\w`, `\s`, `\b`), their `{n,m}` counts and punctuation.
fn has_literal_text(pattern: &str) -> bool {
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            if c.is_alphanumeric() {
                return true;
            }
            continue;
        }
        match chars.next() {
            Some('d' | 'D' | 'w' | 'W' | 's' | 'S' | 'b' | 'B') => {
                // A count belongs to the escape before it; braces anywhere
                // else are read as text.
                let mut rest = chars.clone();
                if rest.next() == Some('{')
                    && rest
                        .find(|c| !(c.is_ascii_digit() || *c == ','))
                        .is_some_and(|c| c == '}')
                {
                    chars = rest;
                }
            }
            Some(other) if other.is_alphanumeric() => return true,
            _ => {}
        }
    }
    false
}

/// Whether a label would disclose the value it is meant to hide.
///
/// A label is written into the document, so one that reproduces the pattern
/// prints the value it is meant to hide: a rule for `total` labelled `TOTAL`
/// writes `[REDACTED-TOTAL-0001]`, which still reads as `total`.
///
/// Compared with case and separators removed, because `Total`, `T-O-T-A-L` and
/// `total` all disclose the same thing. A pattern with no literal text, such as
/// `\d+`, cannot be compared and is not treated as a leak.
///
/// Shared by rule validation (which refuses such a label) and by label
/// derivation (which falls back rather than deriving one), so the two can
/// never disagree about what is safe.
pub fn label_discloses_pattern(label: &str, pattern: &str) -> bool {
    /// The ASCII-alphanumeric projection of `value` under one case fold.
    fn project(value: &str, fold: fn(&str) -> String) -> String {
        fold(value)
            .chars()
            .filter(|character| character.is_ascii_alphanumeric())
            .collect()
    }

    /// Whether two projections name the same thing, or one contains the other.
    ///
    /// An empty projection is never a match: `str::contains("")` is always
    /// true, so an empty projection would otherwise make a non-ASCII label
    /// "disclose" every non-ASCII pattern.
    fn matches(left: &str, right: &str) -> bool {
        !left.is_empty()
            && !right.is_empty()
            && (left == right || left.contains(right) || right.contains(left))
    }

    if !has_literal_text(pattern) {
        return false;
    }

    // The `to_lowercase` projection, which is what this check has always used.
    if matches(
        &project(label, str::to_lowercase),
        &project(pattern, str::to_lowercase),
    ) {
        return true;
    }

    // The same comparison under Unicode **simple** case folding, which is the
    // fold the numbering key uses (TRD section 38.1.1.1 rule 4). The two folds
    // disagree once the ASCII filter is applied -- `to_lowercase` maps
    // `I-dot-above` (U+0130) to `i`, simple case folding maps `long-s` (U+017F)
    // to `s` -- so a label can disclose a pattern under one and not the other.
    // This is the second fold, tried in addition to the first, so the check is
    // never weaker than a `to_lowercase`-only one.
    matches(
        &project(label, super::normalize::simple_case_fold),
        &project(pattern, super::normalize::simple_case_fold),
    )
}

impl Default for ReplacementMode {
    fn default() -> Self {
        // Fixed, per TRD section 38.1: a job that does not opt in behaves as
        // before, and the fixed tag is the least surprising replacement.
        Self::Fixed {
            value: DEFAULT_TAG.to_string(),
        }
    }
}

/// The text that replaces a span.
pub fn replacement_for(mode: &ReplacementMode, span: &MatchSpan) -> String {
    match mode {
        ReplacementMode::Blank { fill } => span
            .text
            .chars()
            .map(|character| if character == '\n' { '\n' } else { *fill })
            .collect(),
        ReplacementMode::Fixed { value } => value.clone(),
        // The pipeline applies labelled tags itself, so it does not reach this.
        // The fallback keeps the function total.
        ReplacementMode::Labelled { .. } => DEFAULT_TAG.to_string(),
    }
}

impl ReplacementMode {
    /// The mode's name, for a message that names what was refused.
    pub fn name(&self) -> &'static str {
        match self {
            ReplacementMode::Blank { .. } => "blanking out",
            ReplacementMode::Fixed { .. } => "the fixed tag",
            ReplacementMode::Labelled { .. } => "the labelled tag",
        }
    }
}

/// Apply every span to `text`, returning the new text.
pub fn apply_spans(text: &str, spans: &[MatchSpan], mode: &ReplacementMode) -> String {
    let mut result = text.to_string();
    let mut ordered: Vec<&MatchSpan> = spans.iter().collect();
    ordered.sort_by_key(|span| std::cmp::Reverse(span.start));

    let mut cursor = result.len();
    for span in ordered {
        // Guard against a span that would splice past the cursor, which would
        // corrupt the document. resolve_overlaps should prevent it.
        if span.end > cursor || span.end > result.len() {
            continue;
        }
        let replacement = replacement_for(mode, span);
        result.replace_range(span.start..span.end, &replacement);
        cursor = span.start;
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MatchType;

    #[test]
    fn every_mode_round_trips_through_json() {
        // A mode that cannot be serialised cannot be sent by the frontend.
        // Newtype variants wrapping a primitive fail to serialise under an
        // internally tagged enum, which is why every variant is a unit or
        // struct variant.
        for mode in [
            labelled_with_default_prefix(),
            ReplacementMode::Blank { fill: ' ' },
            ReplacementMode::Fixed {
                value: "[GONE]".to_string(),
            },
        ] {
            let json = serde_json::to_string(&mode).expect("a serialisable mode");
            let back: ReplacementMode = serde_json::from_str(&json).expect("a deserialisable mode");
            assert_eq!(back, mode, "round trip failed for {json}");
        }
    }

    #[test]
    fn the_wire_name_of_the_blank_mode_is_blank() {
        // TRD section 38.1 names the variant `Blank`. The frontend and the
        // settings file both use that name, so it is part of the contract.
        let json = serde_json::to_string(&ReplacementMode::Blank { fill: ' ' }).expect("json");
        assert!(json.contains("\"blank\""), "got: {json}");
    }

    #[test]
    fn blank_writes_a_space_and_preserves_newlines() {
        // TRD section 38.1: one space per matched character, newlines preserved.
        // A block character would be visible in the output; a space is not.
        let written = replacement_for(
            &ReplacementMode::Blank { fill: ' ' },
            &span(0, 6, "abc\nde"),
        );

        assert_eq!(written, "   \n  ");
    }

    #[test]
    fn blank_preserves_length_exactly() {
        let written = replacement_for(
            &ReplacementMode::Blank { fill: ' ' },
            &span(0, 9, "123-45-67"),
        );

        assert_eq!(written.chars().count(), 9);
    }

    #[test]
    fn each_mode_uses_a_single_kind_tagged_map() {
        assert_eq!(
            serde_json::to_string(&ReplacementMode::Fixed {
                value: "[GONE]".to_string()
            })
            .expect("json"),
            r#"{"kind":"fixed","value":"[GONE]"}"#
        );
        assert_eq!(
            serde_json::to_string(&ReplacementMode::Blank { fill: ' ' }).expect("json"),
            r##"{"kind":"blank","fill":" "}"##
        );
    }

    fn span(start: usize, end: usize, text: &str) -> MatchSpan {
        MatchSpan {
            start,
            end,
            rule_id: "r".to_string(),
            text: text.to_string(),
            priority: 0,
            match_type: MatchType::Literal,
            confidence: 1.0,
            location: crate::models::DocumentLocation::TextOffset { start, end },
        }
    }

    #[test]
    fn blank_mode_preserves_length() {
        let text = "The SECRET code";
        let result = apply_spans(
            text,
            &[span(4, 10, "SECRET")],
            &ReplacementMode::Blank { fill: ' ' },
        );

        // The span is 6 characters, so 6 blanks replace it. The expected string
        // is built rather than typed, so the space count cannot be miscounted
        // by eye: "The " + 6 blanks + " code".
        let expected = format!("The {}{}", " ".repeat(6), " code");
        assert_eq!(result, expected);
        assert_eq!(result.chars().count(), text.chars().count());
        assert!(!result.contains("SECRET"));
    }

    #[test]
    fn the_default_mode_is_the_fixed_tag() {
        // TRD section 38.1: "Fixed is the default, so a job that does not opt
        // in behaves as before."
        assert_eq!(
            ReplacementMode::default(),
            ReplacementMode::Fixed {
                value: "[RDT]".to_string(), // TRD 1.4 sections 38.1, 73
            }
        );
    }

    #[test]
    fn fixed_mode_uses_the_tag() {
        let result = apply_spans(
            "The SECRET code",
            &[span(4, 10, "SECRET")],
            &ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            },
        );
        assert_eq!(result, "The [REDACTED] code");
    }

    #[test]
    fn multiple_spans_apply_once_each() {
        let text = "SECRET123 SECRET456";
        let result = apply_spans(
            text,
            &[span(0, 6, "SECRET"), span(10, 16, "SECRET")],
            &ReplacementMode::Blank { fill: ' ' },
        );
        assert_eq!(result, "      123       456");
    }

    #[test]
    fn newlines_are_preserved() {
        let text = "a\nSECRET";
        let result = apply_spans(
            text,
            &[span(2, 8, "SECRET")],
            &ReplacementMode::Blank { fill: ' ' },
        );
        assert_eq!(result, "a\n      ");
    }

    #[test]
    fn a_labelled_tag_uses_the_label_and_number() {
        assert_eq!(
            labelled_tag("REDACTED", Some("SSN"), "0001"),
            "[REDACTED-SSN-0001]"
        );
    }

    #[test]
    fn a_rule_without_a_label_falls_back_to_the_fixed_tag() {
        assert_eq!(labelled_tag("REDACTED", None, "0001"), "[RDT]");
    }

    #[test]
    fn an_empty_label_falls_back_to_the_fixed_tag() {
        assert_eq!(labelled_tag("REDACTED", Some(""), "0001"), "[RDT]");
        assert_eq!(labelled_tag("REDACTED", Some("   "), "0001"), "[RDT]");
    }

    #[test]
    fn a_label_is_trimmed() {
        assert_eq!(
            labelled_tag("REDACTED", Some("  SSN  "), "0001"),
            "[REDACTED-SSN-0001]"
        );
    }

    #[test]
    fn a_labelled_tag_carries_the_number_verbatim() {
        // The number is formatted by the registry, so the tag builder must not
        // re-format it.
        assert_eq!(
            labelled_tag("REDACTED", Some("L"), "10000"),
            "[REDACTED-L-10000]"
        );
    }

    #[test]
    fn an_empty_prefix_drops_the_prefix_segment() {
        assert_eq!(labelled_tag("", Some("NOUN"), "0001"), "[NOUN-0001]");
        assert_eq!(labelled_tag("X", Some("NOUN"), "0002"), "[X-NOUN-0002]");
        assert_eq!(labelled_tag("", None, "0001"), "[RDT]");
    }

    #[test]
    fn a_prefix_is_validated() {
        assert!(validate_label_prefix("").is_ok());
        assert!(validate_label_prefix("REDACTED").is_ok());
        assert!(validate_label_prefix("MY-TAG2").is_ok());
        assert!(validate_label_prefix("A]B").is_err());
        assert!(validate_label_prefix("A B").is_err());
        assert!(validate_label_prefix("É").is_err());
        assert!(validate_label_prefix(&"A".repeat(33)).is_err());
    }

    /// The ordinary case: a label that repeats its pattern discloses it.
    #[test]
    fn a_label_that_repeats_its_pattern_discloses_it() {
        assert!(label_discloses_pattern("TOTAL", "total"));
        assert!(label_discloses_pattern("total", "TOTAL"));
        assert!(label_discloses_pattern("NOUN", "nountion"));
        assert!(!label_discloses_pattern("NOUN", "proposal"));
        assert!(!label_discloses_pattern("SSN", "123-45-6789"));
    }

    /// Two Unicode case folds disagree once the ASCII-alphanumeric filter is
    /// applied, so one fold alone would miss a disclosure the other finds:
    ///
    /// * `to_lowercase` maps `I-dot-above` (U+0130) to `i` + U+0307, so the
    ///   filter keeps the `i`; simple case folding leaves the character alone,
    ///   so the filter drops it.
    /// * Simple case folding maps `long-s` (U+017F) to `s`; `to_lowercase`
    ///   leaves it alone, so the filter drops it.
    ///
    /// The check tests both folds, so it finds a disclosure either way. It is
    /// therefore never weaker than a `to_lowercase`-only check.
    #[test]
    fn both_case_folds_are_tested_for_a_disclosure() {
        // The fold that `to_lowercase` alone would find.
        assert!(
            label_discloses_pattern("\u{130}", "i"),
            "`I-dot-above` lowercases to `i`, so it discloses the pattern `i`"
        );
        // The fold that simple case folding alone would find.
        assert!(
            label_discloses_pattern("\u{17f}", "s"),
            "simple case folding maps `long-s` to `s`, so it discloses `s`"
        );
    }

    /// Two non-ASCII strings project to nothing under the ASCII filter, so they
    /// can never be said to disclose one another -- not even when simple case
    /// folding makes them the same letter.
    ///
    /// This is deliberate and it is the safe direction: the check exists to
    /// refuse a label that prints the value it hides, and a label the reader
    /// cannot read as the value is not that. The alternative -- matching on
    /// empty projections -- would refuse every non-ASCII label outright.
    #[test]
    fn a_non_ascii_pair_does_not_disclose_through_the_ascii_projection() {
        assert!(!label_discloses_pattern("\u{3c2}", "\u{3c3}"));
        assert!(!label_discloses_pattern("\u{3c3}", "\u{3a3}"));
    }

    /// Dotless-i (U+0131) has no case-folding mapping in the default (non-Turkic)
    /// table, so it is a different value from `i` and the two do not disclose
    /// one another.
    #[test]
    fn dotless_i_is_not_the_same_value_as_i() {
        assert!(!label_discloses_pattern("i", "\u{131}"));
        assert!(!label_discloses_pattern("\u{131}", "i"));
    }

    /// A label and a pattern that are both entirely non-ASCII project to
    /// nothing, and two empty projections must not "match": that would refuse
    /// every non-ASCII label for every non-ASCII pattern.
    #[test]
    fn two_empty_projections_do_not_disclose() {
        assert!(!label_discloses_pattern("\u{4e2d}", "\u{6587}"));
        assert!(!label_discloses_pattern("", "proposal"));
        assert!(!label_discloses_pattern("proposal", ""));
        assert!(!label_discloses_pattern("", ""));
    }
}

#[cfg(test)]
mod regex_escape_is_not_a_leak {
    #[test]
    fn a_digit_escape_does_not_refuse_labels_containing_d() {
        for label in ["ID", "CARD"] {
            assert!(
                !super::label_discloses_pattern(label, r"\d+"),
                "{label} was refused for the pattern \\d+, which holds no literal text"
            );
        }
    }
}
