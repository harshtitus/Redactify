//! Number assignment for labelled redaction (TRD section 38.1.1.1).
//!
//! The number identifies a **distinct value**, not an occurrence: two
//! occurrences of the same value, matched by the same rule, receive the same
//! number. A reader of the redacted document can therefore see that two gaps
//! were the same value without learning either.
//!
//! A number is assigned by position of first appearance and nothing else. It
//! must never be derived from the value, because a low-entropy value such as a
//! postcode could then be recovered by enumerating candidates and comparing
//! numbers.
//!
//! The counter is **global**, not per label, so every number in a document is
//! unique. Two tags both reading `0001` would imply the two values were the
//! same, which they are not.

use std::collections::HashMap;

/// The smallest width of a number, zero padded.
const NUMBER_WIDTH: usize = 4;

/// The identity key of a matched value (TRD 1.4 section 38.1.1.1).
///
/// Token identity is the normalised VALUE, not the rule or label that matched
/// it: the same text matched under two rules carries one tag. Case is folded
/// (Unicode *simple* case folding, not `to_lowercase()`, which differs for
/// `İ`, `ς`, U+0345 and U+1FBE) unless the rule is case-sensitive; whitespace
/// runs are collapsed and edge punctuation stripped, so "Jane Smith",
/// "Jane  Smith" and "Jane Smith." are one entity.
///
/// Shared by irreversible labelled numbering ([`LabelNumbers`]) and reversible
/// placeholder generation, so the two paths cannot disagree about what counts
/// as one value (TRD section 38.1.1.1).
pub fn value_key(value: &str, case_sensitive: bool) -> String {
    let base = base_key(value);
    if case_sensitive {
        base
    } else {
        super::normalize::simple_case_fold(&base)
    }
}

/// The value key before any case folding: Unicode NFC, whitespace runs
/// collapsed, edge non-alphanumerics stripped (TRD 1.4 section 38.1.1.1 rule 4,
/// DEV-10).
pub fn base_key(value: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let composed: String = value.nfc().collect();
    let collapsed: String = composed.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_string()
}

/// Every span's value key for one job, and the rules that matched each key
/// (TRD 1.4 section 38.1.1.1 rules 2 and 4; DEV-10).
///
/// Case is folded for a value only when **every** rule that matched it is
/// case-insensitive; otherwise every occurrence of it compares exactly. The
/// decision is made per folded value across the whole job, so the same text
/// under a case-sensitive and a case-insensitive rule gets one key, not two.
#[derive(Debug, Default)]
pub struct ValueKeys {
    by_span: HashMap<(String, usize, usize), String>,
    rules_by_key: HashMap<String, Vec<String>>,
}

impl ValueKeys {
    /// Decide each match's value key across the whole job (TRD 38.1.1.1). One
    /// case-sensitive rule on a value makes its key case-sensitive.
    pub fn resolve(
        per_segment: &[(String, Vec<crate::engine::matcher::MatchSpan>)],
        rules: &[crate::models::RedactionRule],
    ) -> Self {
        let case_sensitive = |rule_id: &str| {
            rules
                .iter()
                .find(|rule| rule.id == rule_id)
                .is_some_and(|rule| rule.case_sensitive)
        };
        // Pass 1: does any rule that matched this folded value compare exactly?
        let mut exact: HashMap<String, bool> = HashMap::new();
        for (_, spans) in per_segment {
            for span in spans {
                let folded = super::normalize::simple_case_fold(&base_key(&span.text));
                *exact.entry(folded).or_insert(false) |= case_sensitive(&span.rule_id);
            }
        }
        // Pass 2: the key, and the rules behind it.
        let mut keys = Self::default();
        for (segment_id, spans) in per_segment {
            for span in spans {
                let base = base_key(&span.text);
                let folded = super::normalize::simple_case_fold(&base);
                let key = if exact.get(&folded).copied().unwrap_or(false) {
                    format!("s:{base}")
                } else {
                    format!("i:{folded}")
                };
                let matched = keys.rules_by_key.entry(key.clone()).or_default();
                if !matched.contains(&span.rule_id) {
                    matched.push(span.rule_id.clone());
                }
                keys.by_span
                    .insert((segment_id.clone(), span.start, span.end), key);
            }
        }
        keys
    }

    /// The key of one span; `None` only for a span this was not built from.
    pub fn key_of(&self, segment_id: &str, start: usize, end: usize) -> Option<&str> {
        self.by_span
            .get(&(segment_id.to_string(), start, end))
            .map(String::as_str)
    }

    /// The rule whose label a value is written with (TRD 38.1.1.1): among the rules
    /// that matched its key and that `eligible` accepts, the highest
    /// `priority`, ties broken by the smallest rule id.
    pub fn winner<'a>(
        &self,
        key: &str,
        rules: &'a [crate::models::RedactionRule],
        eligible: impl Fn(&crate::models::RedactionRule) -> bool,
    ) -> Option<&'a crate::models::RedactionRule> {
        let matched = self.rules_by_key.get(key)?;
        rules
            .iter()
            .filter(|rule| matched.contains(&rule.id) && eligible(rule))
            .max_by(|a, b| a.priority.cmp(&b.priority).then_with(|| b.id.cmp(&a.id)))
    }
}

/// Assigns a stable number to each distinct normalised value (TRD 38.1.1.1).
#[derive(Default)]
pub struct LabelNumbers {
    /// Keyed by the normalised value alone: whitespace runs collapsed and
    /// edge punctuation stripped, after simple case folding for
    /// case-insensitive rules. The same text under two labels is one entry,
    /// and "Jane Smith", "Jane  Smith" and "Jane Smith." are one entity
    /// (TRD 1.4 section 79).
    assigned: HashMap<String, usize>,
    /// How many pairs have been seen, which is what the next number is.
    next: usize,
    /// Numbers the source document already uses in tag-shaped text; never
    /// assigned, so a written tag cannot repeat existing text (TRD 40.5,
    /// DEV-9).
    reserved: std::collections::HashSet<usize>,
    /// How many reserved numbers were skipped.
    skipped: usize,
}

impl LabelNumbers {
    /// The number for this `(label, value)` pair, assigning one if it is new.
    ///
    /// The comparison is on the matched text as it appears in the document:
    /// exact for a case-sensitive rule, case-folded otherwise, so `Proposal`
    /// and `PROPOSAL` share a number under a case-insensitive rule
    /// (TRD section 38.1.1.1, rule 4).
    pub fn number_for(&mut self, label: &str, value: &str, case_sensitive: bool) -> String {
        // The label parameter is kept for signature compatibility but is not
        // part of the identity key (TRD 38.1.1.1).
        let _ = &label;
        self.number_for_key(&value_key(value, case_sensitive))
    }

    /// The number for a key from [`ValueKeys`], assigning one if it is new.
    pub fn number_for_key(&mut self, key: &str) -> String {
        let key = key.to_string();
        let number = match self.assigned.get(&key) {
            Some(existing) => *existing,
            None => {
                self.next += 1;
                while self.reserved.contains(&self.next) {
                    self.skipped += 1;
                    self.next += 1;
                }
                self.assigned.insert(key, self.next);
                self.next
            }
        };

        format!("{number:0width$}", width = NUMBER_WIDTH)
    }

    /// Reserve the number of every tag-shaped token in the document with this
    /// prefix (TRD 40.5, DEV-9). Returns how many tokens were found.
    pub fn reserve_document_tokens<'a>(
        &mut self,
        contents: impl IntoIterator<Item = &'a str>,
        prefix: &str,
    ) -> usize {
        let mut found = 0;
        for content in contents {
            for token in crate::placeholder::collision::identifier_tokens(
                content,
                prefix,
                "-",
                crate::placeholder::identifier::MAX_IDENTIFIER_LEN,
            ) {
                found += 1;
                let bare = crate::placeholder::identifier::unbracketed(&token);
                if let Some(number) = bare
                    .rsplit('-')
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    self.reserved.insert(number);
                }
            }
        }
        found
    }

    /// How many reserved numbers were skipped while numbering.
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// How many distinct pairs have been seen.
    #[cfg(test)] // housekeeping 2026-11-29: only tests call this
    pub fn distinct_count(&self) -> usize {
        self.assigned.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_occurrences_of_one_value_share_a_number() {
        let mut numbers = LabelNumbers::default();

        let first = numbers.number_for("SSN", "123-45-6789", true);
        let second = numbers.number_for("SSN", "123-45-6789", true);

        assert_eq!(first, "0001");
        assert_eq!(second, "0001");
    }

    #[test]
    fn a_distinct_value_gets_the_next_number() {
        let mut numbers = LabelNumbers::default();

        assert_eq!(numbers.number_for("SSN", "123-45-6789", true), "0001");
        assert_eq!(numbers.number_for("SSN", "987-65-4321", true), "0002");
    }

    #[test]
    fn numbering_follows_first_appearance_not_sorted_order() {
        let mut numbers = LabelNumbers::default();

        // The larger value appears first, so it gets 0001.
        assert_eq!(numbers.number_for("SSN", "999-99-9999", true), "0001");
        assert_eq!(numbers.number_for("SSN", "111-11-1111", true), "0002");
    }

    #[test]
    fn the_same_text_under_two_labels_gets_one_number() {
        // TRD 1.4 section 38.1.1.1: token identity is the
        // normalised value, not the (label, value) pair. The same text
        // matched under two different rules carries one token, so a reader
        // can see the two redactions were the same text.
        let mut numbers = LabelNumbers::default();

        let as_ssn = numbers.number_for("SSN", "123456789", true);
        let as_tfn = numbers.number_for("AU-TFN", "123456789", true);

        assert_eq!(as_ssn, "0001");
        assert_eq!(as_tfn, "0001");
    }

    #[test]
    fn a_different_value_gets_a_different_number() {
        // The counter is global, so every number in a document is unique. Two
        // tags both reading `0001` would imply the two values were the same,
        // which they are not.
        let mut numbers = LabelNumbers::default();

        assert_eq!(numbers.number_for("SSN", "X", true), "0001");
        assert_eq!(numbers.number_for("CARD-NO", "Y", true), "0002");
    }

    #[test]
    fn every_number_in_a_document_is_unique() {
        // TRD 38.1.1.1: the number identifies the distinct VALUE, so each distinct
        // value gets exactly one number no matter how many labels matched it.
        let mut numbers = LabelNumbers::default();
        let mut seen = std::collections::HashSet::new();

        for value in ["a", "b", "c"] {
            let number = numbers.number_for("L", value, true);
            assert!(seen.insert(number.clone()), "{number} was reused");
            for label in ["SSN", "CARD-NO", "EMAIL"] {
                assert_eq!(numbers.number_for(label, value, true), number);
            }
        }
    }

    #[test]
    fn comparison_is_case_sensitive() {
        let mut numbers = LabelNumbers::default();

        assert_eq!(numbers.number_for("L", "abc", true), "0001");
        assert_eq!(numbers.number_for("L", "ABC", true), "0002");
    }

    #[test]
    fn a_case_insensitive_rule_folds_case() {
        let mut numbers = LabelNumbers::default();

        assert_eq!(numbers.number_for("L", "Proposal", false), "0001");
        assert_eq!(numbers.number_for("L", "PROPOSAL", false), "0001");
        assert_eq!(numbers.number_for("L", "proposals", false), "0002");
    }

    #[test]
    fn comparison_does_not_ignore_whitespace() {
        let mut numbers = LabelNumbers::default();

        assert_eq!(numbers.number_for("L", "123-45-6789", true), "0001");
        assert_eq!(numbers.number_for("L", "123 45 6789", true), "0002");
    }

    #[test]
    fn numbering_is_not_capped() {
        let mut numbers = LabelNumbers::default();
        for index in 0..10_000 {
            numbers.number_for("L", &format!("value-{index}"), true);
        }

        assert_eq!(numbers.number_for("L", "value-10000", true), "10001");
    }

    #[test]
    fn numbers_are_zero_padded_to_four_digits() {
        let mut numbers = LabelNumbers::default();
        assert_eq!(numbers.number_for("L", "a", true), "0001");
        assert_eq!(numbers.number_for("L", "b", true), "0002");
    }

    #[test]
    fn the_same_input_produces_the_same_numbers() {
        // Numbering must be deterministic, or two runs over one document
        // produce different output.
        let run = || {
            let mut numbers = LabelNumbers::default();
            vec![
                numbers.number_for("A", "one", true),
                numbers.number_for("B", "two", true),
                numbers.number_for("A", "one", true),
                numbers.number_for("A", "three", true),
            ]
        };

        assert_eq!(run(), run());
    }

    #[test]
    fn a_number_is_not_derived_from_the_value() {
        // Two different values must never collide merely because they hash
        // alike; the number comes from order of appearance only.
        let mut numbers = LabelNumbers::default();

        let first = numbers.number_for("L", "AAAA", true);
        let second = numbers.number_for("L", "BBBB", true);

        assert_ne!(first, second, "distinct values must not share a number");
    }

    #[test]
    fn the_distinct_count_tracks_pairs_not_calls() {
        let mut numbers = LabelNumbers::default();
        numbers.number_for("A", "x", true);
        numbers.number_for("A", "x", true);
        numbers.number_for("A", "y", true);

        assert_eq!(numbers.distinct_count(), 2);
    }
}
