//! Rule matching (TRD section 16).
//!
//! Literal, phrase and regex matching, with Unicode-aware case folding and an
//! optional word boundary. A syntactically valid but backtracking-prone regex
//! is bounded rather than refused, because the requirement is that the
//! application must not hang (TRD section 19).

// `fancy_regex` wraps the `regex` crate and adds the look-arounds the
// authoritative Python preset patterns use (TRD 73). Plain patterns compile
// through the same `regex` internals, so behaviour for every existing rule
// is unchanged; `regex::escape` is still used for literal rules.
use fancy_regex::{Regex, RegexBuilder};

use crate::engine::normalize::normalize;
use crate::engine::pipeline::CancelToken;
use crate::error::{RedactifyError, Result};
use crate::models::{DocumentLocation, MatchType, RedactionRule};

/// Practical pattern size limit (TRD section 19).
pub const MAX_PATTERN_LEN: usize = 4_096;

/// Backtracking steps one match call may take (TRD 19, DEV-5). A
/// pattern that needs more is stopped with `REGEX_ERROR` instead of running
/// on. Set explicitly rather than inherited, so a library upgrade cannot
/// silently raise or remove it.
pub const BACKTRACK_LIMIT: usize = 1_000_000;
/// Compiled size limit for the linear-time engine a plain pattern runs on.
pub const COMPILED_SIZE_LIMIT: usize = 10 * (1 << 20);
/// Lazy-DFA cache limit for that engine.
pub const DFA_SIZE_LIMIT: usize = 2 * (1 << 20);

/// Compile a pattern with the explicit execution limits above.
fn build(pattern: &str) -> Result<Regex> {
    RegexBuilder::new(pattern)
        .backtrack_limit(BACKTRACK_LIMIT)
        .delegate_size_limit(COMPILED_SIZE_LIMIT)
        .delegate_dfa_size_limit(DFA_SIZE_LIMIT)
        .build()
        .map_err(match_error)
}

/// Map an error raised while matching. A backtracking limit is reported in
/// words the user can act on; the pattern is never echoed.
fn match_error(error: fancy_regex::Error) -> RedactifyError {
    match error {
        fancy_regex::Error::RuntimeError(fancy_regex::RuntimeError::BacktrackLimitExceeded) => {
            RedactifyError::RegexError(
                "a regex rule needed too much backtracking on this document and was stopped. \
                 Simplify nested repetition such as (a+)+ or remove look-arounds."
                    .to_string(),
            )
        }
        other => RedactifyError::RegexError(other.to_string()),
    }
}

/// A raw match, before overlap resolution.
#[derive(Debug, Clone)]
pub struct MatchSpan {
    pub start: usize,
    pub end: usize,
    pub rule_id: String,
    pub text: String,
    pub priority: u32,
    pub match_type: MatchType,
    pub confidence: f32,
    pub location: DocumentLocation,
}

/// Compile a rule into a regex.
///
/// An empty literal pattern is reported as `Ok(None)` so the caller can skip
/// it safely; an invalid regex is an error.
pub fn compile_rule(rule: &RedactionRule) -> Result<Option<Regex>> {
    // A preset rule's pattern is a regular expression, like `presets::rules_for`
    // builds it. Treating it as literal text made every built-in preset rule the
    // frontend sent match nothing (TRD 59.8 investigation).
    if matches!(rule.match_type, MatchType::Regex | MatchType::Preset) {
        if rule.pattern.is_empty() {
            return Err(RedactifyError::RegexError(
                "pattern is empty; a regex rule must match something".to_string(),
            ));
        }
        if rule.pattern.len() > MAX_PATTERN_LEN {
            return Err(RedactifyError::ResourceLimitExceeded);
        }
        // Execution is bounded by the explicit limits in `build` (DEV-5).
        // fancy-regex: multi-line and case-insensitivity travel as inline
        // flags. The builder's case_insensitive is unreliable once a (?m)
        // prefix meets a word boundary (probe1b matched 1 of 4), while the
        // inline (?im) form matches all four (probe2), so the flags are
        // written into the pattern.
        let flags = if !rule.case_sensitive {
            "(?im)"
        } else {
            "(?m)"
        };
        let compiled = build(&format!("{flags}{}", rule.pattern))?;
        return Ok(Some(compiled));
    }

    if rule.pattern.trim().is_empty() {
        return Ok(None);
    }

    // The pattern is normalised the same way the content is, so a rule written
    // as `e` + U+0301 (NFD) matches `é` in the document (TRD section 16). A
    // regex pattern is left alone: rewriting it could change its syntax.
    let normalized_pattern = normalize(&rule.pattern).text;

    // Literal text is escaped so a pattern containing regex metacharacters is
    // matched as text, which is what a user typing "a|b" expects.
    let mut body = regex::escape(&normalized_pattern);
    if rule.whole_word {
        body = whole_word_wrap(&normalized_pattern, &body);
    }

    let flags = if !rule.case_sensitive {
        "(?im)"
    } else {
        "(?m)"
    };
    let compiled = build(&format!("{flags}{body}"))?;
    Ok(Some(compiled))
}

/// Wrap an escaped literal so it only matches a whole word.
///
/// The natural spelling, `(?<!\w)text(?!\w)`, is a look-around, which the
/// `regex` crate does not support: emitting it made every whole-word rule fail
/// to compile. `\b` is the supported equivalent, but it only means "not
/// adjacent to a word character" when the adjacent pattern character is itself
/// a word character.
///
/// So the assertion is added per side, and only where it is meaningful:
///
/// * `guide`   -> `\bguide\b`   (both ends are word characters)
/// * `a|b`     -> `\ba\|b\b`    (`a` and `b` are word characters; it still
///   matches inside `a|b|c`, because `|` is a boundary)
/// * `(a)`     -> `\(a\)`       (neither end is a word character)
///
/// Adding a boundary next to a non-word character would require the text to
/// contain a word character there, which is the opposite of what was asked for.
fn whole_word_wrap(original: &str, escaped: &str) -> String {
    let starts_with_word = original
        .chars()
        .next()
        .is_some_and(|character| character.is_alphanumeric() || character == '_');
    let ends_with_word = original
        .chars()
        .next_back()
        .is_some_and(|character| character.is_alphanumeric() || character == '_');

    let mut body = escaped.to_string();
    if starts_with_word {
        body = format!(r"\b{body}");
    }
    if ends_with_word {
        body = format!(r"{body}\b");
    }
    body
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Widen `[start, end)` to the word characters on either side of it.
fn word_bounds(text: &str, start: usize, end: usize) -> (usize, usize) {
    let start = text[..start]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word_char(*c))
        .last()
        .map_or(start, |(index, _)| index);
    let end = text[end..]
        .char_indices()
        .find(|(_, c)| !is_word_char(*c))
        .map_or(text.len(), |(index, _)| end + index);
    (start, end)
}

/// Find every match of every rule in `text`.
pub fn find_matches(
    text: &str,
    rules: &[RedactionRule],
    cancel: &CancelToken,
) -> Result<Vec<MatchSpan>> {
    // Matching runs on the NFC form so a rule written `é` matches a document
    // that stores `e` + U+0301 (TRD section 16, UI spec section 23). Every span
    // is mapped back to the original bytes before it leaves this function, so a
    // caller writing a replacement edits the document it was given and not the
    // normalized copy.
    let normalized = normalize(text);
    let haystack = normalized.text.as_str();

    let mut spans = Vec::new();

    for rule in rules.iter().filter(|rule| rule.enabled) {
        cancel.check()?;
        let Some(pattern) = compile_rule(rule)? else {
            continue;
        };

        // A rule may nominate a capture group, so only the value is redacted
        // and a label such as "password=" survives. ``find_iter`` does not
        // expose groups, so ``captures_iter`` is used when a group is wanted.
        let value_group = crate::presets::value_group_for(&rule.id);

        if let Some(group) = value_group {
            for captured in pattern.captures_iter(haystack) {
                cancel.check()?;
                // fancy-regex yields Result<Captures>: an error is a pattern
                // fault, mapped like a compile fault (it cannot be a text
                // fault, so failing the job is the safe outcome).
                let captures = captured.map_err(match_error)?;
                let Some(found) = captures.get(group) else {
                    continue;
                };
                if found.end() == found.start() {
                    continue;
                }
                let (start, end) = normalized.original_range(found.start(), found.end());
                if start >= end {
                    continue;
                }
                spans.push(MatchSpan {
                    start,
                    end,
                    rule_id: rule.id.clone(),
                    text: text[start..end].to_string(),
                    priority: rule.priority,
                    match_type: rule.match_type,
                    confidence: rule.confidence.unwrap_or(1.0),
                    location: DocumentLocation::TextOffset { start, end },
                });
            }
            continue;
        }

        // A literal or phrase rule that is not whole-word covers the whole
        // word it falls inside, so `proposal` redacts all of `proposals`
        // instead of leaving a trailing `s` beside the tag.
        let extend =
            !rule.whole_word && matches!(rule.match_type, MatchType::Literal | MatchType::Phrase);
        let mut previous_end = 0;
        for found in pattern.find_iter(haystack) {
            cancel.check()?;
            let found = found.map_err(match_error)?;
            if found.end() == found.start() {
                // A zero-width match has nothing to redact.
                continue;
            }
            let (start, end) = if extend {
                word_bounds(haystack, found.start(), found.end())
            } else {
                (found.start(), found.end())
            };
            if extend && start < previous_end {
                // A second occurrence inside a word already covered.
                continue;
            }
            previous_end = end;
            let (start, end) = normalized.original_range(start, end);
            if start >= end {
                continue;
            }
            spans.push(MatchSpan {
                start,
                end,
                rule_id: rule.id.clone(),
                text: text[start..end].to_string(),
                priority: rule.priority,
                match_type: rule.match_type,
                confidence: rule.confidence.unwrap_or(1.0),
                location: DocumentLocation::TextOffset { start, end },
            });
        }
    }

    Ok(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn literal(id: &str, pattern: &str) -> RedactionRule {
        RedactionRule {
            id: id.to_string(),
            name: id.to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: Default::default(),
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        }
    }

    #[test]
    fn a_literal_covers_the_whole_word_it_falls_inside() {
        let cancel = CancelToken::new();
        let rule = literal("r", "proposal");
        let spans = find_matches(
            "Proposals, counterproposal and proposal.",
            &[RedactionRule {
                case_sensitive: false,
                ..rule
            }],
            &cancel,
        )
        .expect("matches");
        let texts: Vec<&str> = spans.iter().map(|span| span.text.as_str()).collect();
        assert_eq!(texts, ["Proposals", "counterproposal", "proposal"]);
        assert_eq!((spans[0].start, spans[0].end), (0, 9));
    }

    #[test]
    fn a_repeat_inside_one_word_is_one_span() {
        let cancel = CancelToken::new();
        let spans = find_matches("abab ab", &[literal("r", "ab")], &cancel).expect("matches");
        let texts: Vec<&str> = spans.iter().map(|span| span.text.as_str()).collect();
        assert_eq!(texts, ["abab", "ab"]);
    }

    #[test]
    fn word_extension_respects_multibyte_characters() {
        let cancel = CancelToken::new();
        let spans =
            find_matches("é café naïveté", &[literal("r", "af")], &cancel).expect("matches");
        assert_eq!(spans[0].text, "café");
    }

    #[test]
    fn a_regex_rule_is_not_widened() {
        let cancel = CancelToken::new();
        let mut rule = literal("r", "propos");
        rule.match_type = MatchType::Regex;
        let spans = find_matches("proposals", &[rule], &cancel).expect("matches");
        assert_eq!(spans[0].text, "propos");
    }

    #[test]
    fn literal_matches_all_occurrences() {
        let cancel = CancelToken::new();
        let spans = find_matches("SECRET and SECRET", &[literal("s", "SECRET")], &cancel).unwrap();
        assert_eq!(spans.len(), 2);
    }

    /// A rule written in NFC matches content stored in NFD, and the span still
    /// names the ORIGINAL bytes (TRD section 16, UI spec section 23).
    #[test]
    fn an_nfc_rule_matches_nfd_content_and_reports_the_original_bytes() {
        // The document stores `e` + U+0301 (NFD); the rule is written `é`.
        let cancel = CancelToken::new();
        let rule = literal("r", "caf\u{e9}");
        let spans = find_matches("a cafe\u{0301} here", &[rule], &cancel).expect("matches");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "cafe\u{0301}");
        assert_eq!(
            (spans[0].start, spans[0].end),
            (2, 8),
            "the span must cover both source characters, not the normalized bytes"
        );
    }

    /// The reverse: a rule written in NFD matches content stored in NFC.
    #[test]
    fn an_nfd_rule_matches_nfc_content() {
        let cancel = CancelToken::new();
        let rule = literal("r", "cafe\u{0301}");
        let spans = find_matches("a caf\u{e9} here", &[rule], &cancel).expect("matches");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "caf\u{e9}");
        assert_eq!((spans[0].start, spans[0].end), (2, 7));
    }

    /// Text that is already NFC behaves exactly as before normalisation was
    /// added, so no existing job changes meaning (TRD section 64).
    #[test]
    fn ascii_matching_is_unchanged_by_normalisation() {
        let cancel = CancelToken::new();
        let spans =
            find_matches("a Proposal here", &[literal("r", "Proposal")], &cancel).expect("matches");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "Proposal");
        assert_eq!((spans[0].start, spans[0].end), (2, 10));
    }

    #[test]
    fn metacharacters_are_literal() {
        let cancel = CancelToken::new();
        let spans = find_matches("alt: a|b", &[literal("s", "a|b")], &cancel).unwrap();
        assert_eq!(spans.len(), 1);
    }

    #[test]
    fn invalid_regex_is_reported() {
        let mut rule = literal("s", "[abc");
        rule.match_type = MatchType::Regex;
        assert!(matches!(
            compile_rule(&rule),
            Err(RedactifyError::RegexError(_))
        ));
    }

    #[test]
    fn empty_literal_is_skipped() {
        assert!(compile_rule(&literal("s", "")).unwrap().is_none());
    }

    /// A whole-word literal rule must compile.
    ///
    /// The obvious spelling, `(?<!\w)word(?!\w)`, is a look-around, which the
    /// `regex` crate does not support. Emitting it made every whole-word rule
    /// fail to compile, and the failure surfaced as a redaction that silently
    /// matched the wrong thing.
    #[test]
    fn whole_word_literal_compiles() {
        let mut rule = literal("w", "guidelines");
        rule.whole_word = true;

        let compiled = compile_rule(&rule).expect("a whole-word rule must compile");
        assert!(compiled.is_some());
    }

    #[test]
    fn whole_word_matches_every_standalone_occurrence() {
        let cancel = CancelToken::new();
        let mut rule = literal("w", "guidelines");
        rule.whole_word = true;

        // The helper builds a case-sensitive rule, so only the exact-case
        // occurrences count.
        let spans = find_matches("guidelines for the guidelines apply", &[rule], &cancel).unwrap();
        assert_eq!(spans.len(), 2);
    }

    #[test]
    fn whole_word_respects_case_insensitivity_when_asked() {
        let cancel = CancelToken::new();
        let mut rule = literal("w", "guidelines");
        rule.whole_word = true;
        rule.case_sensitive = false;

        let spans = find_matches("Guidelines for the guidelines apply", &[rule], &cancel).unwrap();
        assert_eq!(spans.len(), 2, "a case-insensitive rule matches both cases");
    }

    /// The exact strings from the reported document, where `total` survived.
    #[test]
    fn total_matches_every_occurrence_from_the_reported_document() {
        let cancel = CancelToken::new();
        let text = "\nTotal requested funding:  500,000 $ \nTotal co-funding:  500,000 $ \n\
divided by total population)\na total of ~250";
        let mut rule = literal("total", "total");
        rule.whole_word = true;
        rule.case_sensitive = false;

        let spans = find_matches(text, &[rule], &cancel).unwrap();

        assert_eq!(spans.len(), 4, "every occurrence must match: {spans:?}");
        assert_eq!(spans[0].text, "Total");
        assert_eq!(spans[1].text, "Total");
        assert_eq!(spans[2].text, "total");
        assert_eq!(spans[3].text, "total");
    }

    /// A pattern that starts or ends with a non-word character must still match.
    ///
    /// A boundary assertion next to a non-word character would require a word
    /// character there, which is the opposite of what was asked for, so the
    /// assertion is only added where the pattern has a word character.
    #[test]
    fn whole_word_handles_a_pattern_with_non_word_characters() {
        let cancel = CancelToken::new();
        let mut rule = literal("w", "a|b");
        rule.whole_word = true;

        let spans = find_matches("alt: a|b and a|b|c", &[rule], &cancel).unwrap();
        assert_eq!(spans.len(), 2, "both occurrences should match");
    }

    #[test]
    fn whole_word_does_not_match_inside_a_longer_word() {
        let cancel = CancelToken::new();
        let mut rule = literal("w", "guide");
        rule.whole_word = true;

        // "guidelines" contains "guide" but is not the whole word.
        let spans = find_matches("the guidelines apply", &[rule], &cancel).unwrap();
        assert!(
            spans.is_empty(),
            "a whole-word rule must not match a prefix"
        );
    }

    #[test]
    fn whole_word_still_matches_a_standalone_word() {
        let cancel = CancelToken::new();
        let mut rule = literal("w", "guide");
        rule.whole_word = true;

        let spans = find_matches("read the guide carefully", &[rule], &cancel).unwrap();
        assert_eq!(spans.len(), 1);
    }

    #[test]
    fn value_group_redacts_only_the_value() {
        // The label must survive so the document stays readable.
        let cancel = CancelToken::new();
        let mut rule = literal(
            "preset:credential:cred-password-assignment",
            r"(?i)password\s*[:=]\s*([^\s\[\]\u{2588}]\S*)",
        );
        rule.match_type = MatchType::Regex;

        let spans = find_matches("Password: hunter2", &[rule], &cancel).unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "hunter2");
    }

    #[test]
    fn value_group_does_not_match_the_redaction_placeholder() {
        // A second pass over the tool's own output must find nothing, or the
        // verifier reports a residual match that is not one.
        let cancel = CancelToken::new();
        let mut rule = literal(
            "preset:credential:cred-password-assignment",
            r"(?i)password\s*[:=]\s*([^\s\[\]\u{2588}]\S*)",
        );
        rule.match_type = MatchType::Regex;

        for placeholder in [
            "Password: [REDACTED]",
            "Password: [PII]",
            "Password: \u{2588}\u{2588}\u{2588}",
        ] {
            let spans = find_matches(placeholder, &[rule.clone()], &cancel).unwrap();
            assert!(
                spans.is_empty(),
                "placeholder {placeholder:?} was re-detected"
            );
        }
    }
}

#[cfg(test)]
mod dev5_bounded_execution {
    //! TRD 19 (DEV-5): a backtracking-prone pattern is stopped, never
    //! left running, and the job reports REGEX_ERROR without crashing.
    use super::*;
    use crate::models::RuleCategory;

    fn regex_rule(pattern: &str) -> RedactionRule {
        RedactionRule {
            id: "evil".to_string(),
            name: "evil".to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Regex,
            case_sensitive: true,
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

    #[test]
    fn a_catastrophic_pattern_is_stopped_quickly_with_a_clear_error() {
        // A back-reference forces the backtracking engine; (a|a)+ over a long
        // run of a's with no match explodes exponentially without a limit.
        let text = format!("{}!", "a".repeat(40));
        let started = std::time::Instant::now();
        let error = find_matches(&text, &[regex_rule(r"^(a|a)+\1b")], &CancelToken::new())
            .expect_err("the limit stops it");
        let elapsed = started.elapsed();
        assert_eq!(error.code(), "REGEX_ERROR");
        assert!(
            error.to_string().contains("too much backtracking"),
            "{error}"
        );
        assert!(
            !error.to_string().contains("aaaa"),
            "the text is not echoed"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(10),
            "took {elapsed:?}"
        );
    }

    #[test]
    fn a_benign_look_around_pattern_still_matches() {
        let spans = find_matches(
            "key=hunter2;",
            &[regex_rule(r"(?<=key=)\w+")],
            &CancelToken::new(),
        )
        .expect("matches");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "hunter2");
    }

    #[test]
    fn the_limits_are_set_explicitly() {
        assert_eq!(BACKTRACK_LIMIT, 1_000_000);
        const { assert!(COMPILED_SIZE_LIMIT > 0 && DFA_SIZE_LIMIT > 0) };
    }
}
