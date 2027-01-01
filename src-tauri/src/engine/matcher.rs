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

/// Starting positions one match call tries in [`find_in_windows`]. Small enough
/// that a harmless rule keeps well inside [`BACKTRACK_LIMIT`].
const SEARCH_WINDOW: usize = 65_536;

/// Where `group` of every match of `pattern` lies in `haystack`; group 0 is the
/// whole match.
///
/// fancy-regex reports a match error per match: it is a pattern fault, never a
/// text fault, so failing the job is the safe outcome.
pub(crate) fn find_all(
    pattern: &Regex,
    group: usize,
    haystack: &str,
    cancel: &CancelToken,
) -> Result<Vec<(usize, usize)>> {
    let mut found = Vec::new();
    let mut take = |hit: Option<fancy_regex::Match<'_>>| {
        found.extend(hit.map(|hit| (hit.start(), hit.end())));
    };
    let mut failure = None;
    // `find_iter` is the cheaper of the two, but it does not expose groups.
    if group == 0 {
        for hit in pattern.find_iter(haystack) {
            cancel.check()?;
            match hit {
                Ok(hit) => take(Some(hit)),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
    } else {
        for captures in pattern.captures_iter(haystack) {
            cancel.check()?;
            match captures {
                Ok(captures) => take(captures.get(group)),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
    }
    let Some(error) = failure else {
        return Ok(found);
    };
    if haystack.len() > SEARCH_WINDOW && is_step_limit(&error) {
        if let Some(found) =
            find_in_windows(pattern.as_str(), group, haystack, SEARCH_WINDOW, cancel)?
        {
            return Ok(found);
        }
    }
    Err(match_error(error))
}

/// What [`find_all`] finds for `pattern`, searched `window` starting positions
/// at a time.
///
/// The backtracking engine spends a step on every starting position it tries,
/// so on a text longer than [`BACKTRACK_LIMIT`] even a harmless look-around rule
/// ran out of steps. Here each match call tries a bounded block of positions and
/// keeps the same limit. Only the starting position is bounded: the call still
/// sees the whole text on both sides, so look-arounds and long matches are
/// unaffected. Empty matches are left out; there is nothing in them to redact.
///
/// `None` when the pattern cannot be wrapped without changing its meaning: it
/// uses `\G`, or ends in a comment that would swallow the wrapper.
fn find_in_windows(
    pattern: &str,
    group: usize,
    haystack: &str,
    window: usize,
    cancel: &CancelToken,
) -> Result<Option<Vec<(usize, usize)>>> {
    if pattern.contains(r"\G") {
        return Ok(None);
    }
    // `\K` puts the start of the match after the skipped positions. The empty
    // last group takes part only when no position of the block matches.
    let Ok(regex) = build(&format!(
        r"\G(?:(?s:.{{0,{}}}?)\K(?:{pattern})|())",
        window - 1
    )) else {
        return Ok(None);
    };
    let nothing_found = regex.captures_len() - 1;
    let after = |from: usize, count: usize| {
        haystack[from..]
            .char_indices()
            .nth(count)
            .map(|(offset, _)| from + offset)
    };
    let mut found = Vec::new();
    let mut next = Some(0);
    while let Some(position) = next {
        cancel.check()?;
        let captures = regex
            .captures_from_pos(haystack, position)
            .map_err(match_error)?;
        next = match captures {
            Some(captures) if captures.get(nothing_found).is_none() => {
                let Some(hit) = captures.get(0) else { break };
                if hit.start() == hit.end() {
                    after(hit.end(), 1)
                } else {
                    found.extend(
                        captures
                            .get(group)
                            .map(|value| (value.start(), value.end())),
                    );
                    Some(hit.end())
                }
            }
            _ => after(position, window),
        };
    }
    Ok(Some(found))
}

/// Map an error raised while matching. A backtracking limit is reported in
/// words the user can act on; the pattern is never echoed.
fn match_error(error: fancy_regex::Error) -> RedactifyError {
    if is_step_limit(&error) {
        return RedactifyError::RegexError(
            "a regex rule needed too much backtracking on this document and was stopped. \
             Simplify nested repetition such as (a+)+ or remove look-arounds."
                .to_string(),
        );
    }
    RedactifyError::RegexError(error.to_string())
}

fn is_step_limit(error: &fancy_regex::Error) -> bool {
    matches!(
        error,
        fancy_regex::Error::RuntimeError(fancy_regex::RuntimeError::BacktrackLimitExceeded)
    )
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

/// A set of rules compiled once and reused for every text a job searches.
///
/// Compiling a rule costs far more than searching a short segment, and a job
/// searches one segment at a time, so recompiling every rule per segment made
/// matching cost (segments x rules) compiles. Each rule here is compiled the
/// first time it is used, in rule order, so a faulty rule fails at the same
/// point it did before and a job with no text compiles nothing.
///
/// The set is owned by the job that built it and dropped with it: compiled
/// literals hold rule values, including job-scoped reference-list values
/// (TRD 59.6), so there is deliberately no process-wide cache.
///
/// Plain literal rules (see [`plain_literal`]) are not compiled one regex
/// each: they share one Aho-Corasick automaton that finds every occurrence of
/// every such literal in a single pass. A job-scoped reference list adds one
/// literal rule per value, up to 100 000 of them (TRD 59.6), which is where
/// one regex per value was slowest. The automaton runs in `Standard` mode with
/// overlapping search, so no occurrence of one literal hides another; each
/// rule's own leftmost, non-overlapping occurrences are then taken from that
/// list, which is exactly what `find_iter` on the escaped literal yields, and
/// spans are produced in rule order as before. Overlap resolution between
/// rules (TRD 18) therefore sees the same input as before.
pub struct CompiledRules<'a> {
    rules: Vec<Entry<'a>>,
    /// The distinct normalised literals, indexed by `Entry::literal`.
    literals: Vec<String>,
    automaton: std::sync::OnceLock<aho_corasick::AhoCorasick>,
}

struct Entry<'a> {
    rule: &'a RedactionRule,
    regex: std::sync::OnceLock<Option<Regex>>,
    /// Set when the rule is a plain literal searched by the automaton.
    literal: Option<usize>,
}

/// The normalised text of a rule that matches as plain, case-sensitive text,
/// or `None` for a rule that must run as a regex.
///
/// Only rules whose regex form is the escaped literal and nothing else
/// qualify: case-insensitive rules need Unicode case folding, which the
/// automaton does not do (it folds ASCII only), whole-word rules add `\b`, and
/// a rule with a value group needs captures. A literal longer than
/// `MAX_PATTERN_LEN` stays a regex, so the compiled-size limit still applies to
/// it as before.
fn plain_literal(rule: &RedactionRule) -> Option<String> {
    if !matches!(rule.match_type, MatchType::Literal | MatchType::Phrase)
        || !rule.case_sensitive
        || rule.whole_word
        || rule.pattern.trim().is_empty()
        || rule.pattern.len() > MAX_PATTERN_LEN
        || crate::presets::value_group_for(&rule.id).is_some()
    {
        return None;
    }
    Some(normalize(&rule.pattern).text)
}

impl<'a> CompiledRules<'a> {
    /// Prepare the enabled rules of `rules`, in order. Nothing is compiled yet.
    pub fn new(rules: &'a [RedactionRule]) -> Self {
        Self::build(rules, true)
    }

    /// The same set with every rule run as its own regex. For tests and the
    /// `bench_matching` example, which compare it with the automaton; the
    /// application never uses it.
    #[doc(hidden)]
    pub fn without_automaton(rules: &'a [RedactionRule]) -> Self {
        Self::build(rules, false)
    }

    fn build(rules: &'a [RedactionRule], use_automaton: bool) -> Self {
        let mut literals = Vec::new();
        let mut index_of = std::collections::HashMap::new();
        let entries = rules
            .iter()
            .filter(|rule| rule.enabled)
            .map(|rule| {
                let literal = plain_literal(rule).filter(|_| use_automaton).map(|text| {
                    *index_of.entry(text.clone()).or_insert_with(|| {
                        literals.push(text);
                        literals.len() - 1
                    })
                });
                Entry {
                    rule,
                    regex: std::sync::OnceLock::new(),
                    literal,
                }
            })
            .collect();
        Self {
            rules: entries,
            literals,
            automaton: std::sync::OnceLock::new(),
        }
    }

    /// The compiled form of entry `index`, compiling it on first use. A compile
    /// error is not stored, so it is reported again by the next caller.
    fn compiled(&self, index: usize) -> Result<Option<&Regex>> {
        let entry = &self.rules[index];
        if let Some(compiled) = entry.regex.get() {
            return Ok(compiled.as_ref());
        }
        let compiled = compile_rule(entry.rule)?;
        Ok(entry.regex.get_or_init(|| compiled).as_ref())
    }

    /// The automaton over every plain literal, built on first use.
    fn automaton(&self) -> Result<&aho_corasick::AhoCorasick> {
        if let Some(automaton) = self.automaton.get() {
            return Ok(automaton);
        }
        // A contiguous NFA: the crate documents the DFA as "very slow to build"
        // with "exorbitant" memory, which a 100 000-value list would pay.
        let built = aho_corasick::AhoCorasick::builder()
            .match_kind(aho_corasick::MatchKind::Standard)
            .kind(Some(aho_corasick::AhoCorasickKind::ContiguousNFA))
            .build(&self.literals)
            .map_err(|_| RedactifyError::ResourceLimitExceeded)?;
        Ok(self.automaton.get_or_init(|| built))
    }

    /// Every literal's leftmost, non-overlapping occurrences in `haystack`,
    /// keyed by literal index: what `find_iter` on each escaped literal
    /// returns, found in one pass.
    fn literal_hits(
        &self,
        haystack: &str,
        cancel: &CancelToken,
    ) -> Result<std::collections::HashMap<usize, Vec<(usize, usize)>>> {
        let mut hits: std::collections::HashMap<usize, Vec<(usize, usize)>> =
            std::collections::HashMap::new();
        for (seen, found) in self
            .automaton()?
            .find_overlapping_iter(haystack)
            .enumerate()
        {
            if seen % 1024 == 0 {
                cancel.check()?;
            }
            hits.entry(found.pattern().as_usize())
                .or_default()
                .push((found.start(), found.end()));
        }
        for occurrences in hits.values_mut() {
            // Overlapping search reports by end position; one literal has one
            // length, so sorting by start keeps the same order, and a greedy
            // left-to-right pass keeps the occurrences `find_iter` keeps.
            occurrences.sort_unstable();
            let mut last_end = 0;
            occurrences.retain(|&(start, end)| {
                let keep = start >= last_end;
                if keep {
                    last_end = end;
                }
                keep
            });
        }
        Ok(hits)
    }
}

/// Find every match of every rule in `text`.
///
/// Compiles the rules for this one call. A caller that searches many texts
/// with the same rules should build a [`CompiledRules`] once and call
/// [`find_matches_compiled`].
pub fn find_matches(
    text: &str,
    rules: &[RedactionRule],
    cancel: &CancelToken,
) -> Result<Vec<MatchSpan>> {
    find_matches_compiled(text, &CompiledRules::new(rules), cancel)
}

/// A segment read with pieces the format keeps apart joined (F38, D-184).
#[derive(Debug, Clone)]
pub struct JoinedView {
    /// The joined text.
    pub text: String,
    /// For each byte of `text`, the offset of that byte in the segment.
    pub map: Vec<usize>,
}

/// [`find_matches_compiled`] over `content`, plus each match of the joined
/// reading that crosses a join, mapped back onto `content`.
pub fn find_matches_joined(
    content: &str,
    view: Option<&JoinedView>,
    rules: &CompiledRules<'_>,
    cancel: &CancelToken,
) -> Result<Vec<MatchSpan>> {
    let mut spans = find_matches_compiled(content, rules, cancel)?;
    let Some(view) = view else {
        return Ok(spans);
    };
    for found in find_matches_compiled(&view.text, rules, cancel)? {
        let Some(last) = view.text[..found.end].chars().next_back() else {
            continue;
        };
        let start = view.map[found.start];
        let end = view.map[found.end - last.len_utf8()] + last.len_utf8();
        if end - start == found.end - found.start {
            continue; // the same text the segment itself was searched in
        }
        spans.push(MatchSpan {
            start,
            end,
            text: content[start..end].to_string(),
            location: DocumentLocation::TextOffset { start, end },
            ..found
        });
    }
    Ok(spans)
}

/// Find every match of every rule of a compiled set in `text`.
pub fn find_matches_compiled(
    text: &str,
    compiled: &CompiledRules<'_>,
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
    // Found once per text, the first time a literal rule is reached.
    let mut literal_hits = None;

    for (index, entry) in compiled.rules.iter().enumerate() {
        let rule = entry.rule;
        cancel.check()?;

        if let Some(literal) = entry.literal {
            if literal_hits.is_none() {
                literal_hits = Some(compiled.literal_hits(haystack, cancel)?);
            }
            let found = literal_hits
                .as_ref()
                .and_then(|hits| hits.get(&literal))
                .map_or(&[][..], Vec::as_slice);
            // A plain literal is never whole-word, so it is always widened.
            push_found(&mut spans, text, &normalized, rule, true, found, cancel)?;
            continue;
        }

        let Some(pattern) = compiled.compiled(index)? else {
            continue;
        };

        // A rule may nominate a capture group, so only the value is redacted
        // and a label such as "password=" survives.
        let value_group = crate::presets::value_group_for(&rule.id);

        // A literal or phrase rule that is not whole-word covers the whole
        // word it falls inside, so `proposal` redacts all of `proposals`
        // instead of leaving a trailing `s` beside the tag.
        let extend = value_group.is_none()
            && !rule.whole_word
            && matches!(rule.match_type, MatchType::Literal | MatchType::Phrase);
        let found = find_all(pattern, value_group.unwrap_or(0), haystack, cancel)?;
        push_found(&mut spans, text, &normalized, rule, extend, &found, cancel)?;
    }

    Ok(spans)
}

/// Turn one rule's occurrences in the normalised text, in order, into spans
/// over the original text.
fn push_found(
    spans: &mut Vec<MatchSpan>,
    text: &str,
    normalized: &crate::engine::normalize::Normalized,
    rule: &RedactionRule,
    extend: bool,
    found: &[(usize, usize)],
    cancel: &CancelToken,
) -> Result<()> {
    let haystack = normalized.text.as_str();
    let mut previous_end = 0;
    // The span this rule pushed last, for an occurrence that runs past it.
    let mut last: Option<usize> = None;
    for &(found_start, found_end) in found {
        cancel.check()?;
        if found_end == found_start {
            // A zero-width match has nothing to redact.
            continue;
        }
        let (start, end) = if extend {
            word_bounds(haystack, found_start, found_end)
        } else {
            (found_start, found_end)
        };
        if extend && start < previous_end {
            // A second occurrence inside a word already covered. F52: one that
            // runs past it stretches that span, so its tail is not left.
            if end > previous_end {
                if let Some(span) = last.and_then(|index| spans.get_mut(index)) {
                    let (_, original_end) = normalized.original_range(start, end);
                    span.end = original_end.max(span.end);
                    span.text = text[span.start..span.end].to_string();
                    span.location = DocumentLocation::TextOffset {
                        start: span.start,
                        end: span.end,
                    };
                }
                previous_end = end;
            }
            continue;
        }
        previous_end = end;
        let (start, end) = normalized.original_range(start, end);
        if start >= end {
            continue;
        }
        last = Some(spans.len());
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
    Ok(())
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

    /// F52: an occurrence that starts inside the word the last one covered,
    /// but runs past it, stretches that span instead of being dropped.
    #[test]
    fn an_overlapping_second_occurrence_is_covered_to_its_end() {
        let cancel = CancelToken::new();
        let text = "x ab-cb-cd y";
        let spans = find_matches(text, &[literal("r", "b-c")], &cancel).unwrap();
        let covered: Vec<&str> = spans.iter().map(|s| &text[s.start..s.end]).collect();
        assert_eq!(covered, ["ab-cb-cd"]);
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

    /// F23: a no-break space, a soft hyphen or a zero-width character inside a
    /// value must not hide it from a rule, and the span keeps the original bytes.
    #[test]
    fn invisible_and_no_break_characters_do_not_hide_a_value() {
        let cancel = CancelToken::new();
        for text in [
            "x Ana\u{a0}Lima y",
            "x Ana\u{ad} Lima y",
            "x A\u{200b}na Lima y",
            "x Ana Li\u{feff}ma y",
        ] {
            let spans = find_matches(text, &[literal("r", "Ana Lima")], &cancel).expect("matches");
            assert_eq!(spans.len(), 1, "{text:?}");
            assert_eq!(
                &text[spans[0].start..spans[0].end],
                &text[2..text.len() - 2]
            );
        }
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
    fn a_look_around_preset_rule_searches_a_text_longer_than_the_step_limit() {
        // One step is spent per starting position, so a harmless look-around
        // rule used up the limit on any text of a million characters.
        let mut text = "ordinary words 12 ".repeat(BACKTRACK_LIMIT / 18 + 5_000);
        assert!(text.len() > BACKTRACK_LIMIT);
        let first = text.len();
        text.push_str("123-45-6789 and 9123-45-6789 and ");
        text.push_str(&"ordinary words 12 ".repeat(10_000));
        let last = text.len();
        text.push_str("987-65-4321");
        let rules = crate::presets::rules_for("pii").expect("preset");
        let ssn: Vec<_> = rules
            .into_iter()
            .filter(|rule| rule.id.ends_with("pii-ssn"))
            .collect();
        assert_eq!(ssn.len(), 1);
        let spans = find_matches(&text, &ssn, &CancelToken::new()).expect("the text is searched");
        let found: Vec<_> = spans.iter().map(|span| (span.start, span.end)).collect();
        assert_eq!(found, [(first, first + 11), (last, last + 11)]);
    }

    #[test]
    fn every_built_in_rule_searches_a_text_longer_than_the_step_limit() {
        let mut text = "ordinary words 12 ".repeat(BACKTRACK_LIMIT / 18 + 5_000);
        text.push_str("password = TEST_pw1 and api_key: TEST_key1 and token: TEST_tok1 end");
        let mut rules = Vec::new();
        for id in ["pii", "financial", "credential", "legal", "project"] {
            rules.extend(crate::presets::rules_for(id).expect("preset"));
        }
        let spans = find_matches(&text, &rules, &CancelToken::new()).expect("the text is searched");
        let values: Vec<_> = spans
            .iter()
            .filter(|span| crate::presets::value_group_for(&span.rule_id).is_some())
            .map(|span| span.text.as_str())
            .collect();
        // Only the value after the label is redacted, as in a short text.
        assert_eq!(values, ["TEST_pw1", "TEST_key1", "TEST_tok1"]);
    }

    #[test]
    fn a_catastrophic_pattern_is_still_stopped_in_a_long_text() {
        let text = format!("{}{}!", "b ".repeat(SEARCH_WINDOW), "a".repeat(40));
        let started = std::time::Instant::now();
        let error = find_matches(&text, &[regex_rule(r"(a|a)+\1c")], &CancelToken::new())
            .expect_err("the limit stops it");
        assert_eq!(error.code(), "REGEX_ERROR");
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }

    #[test]
    fn a_windowed_search_finds_what_one_search_finds() {
        // Every window size puts the block edges somewhere else, including
        // inside a match, a look-behind and a multi-byte character.
        let text = "é12 a-1\nfoo=bar; foo=\u{1F600}x, aa bb ab 123-45-6789 1123-45-6789 aXbX end";
        for pattern in [
            r"(?<!\d)\d{3}-\d{2}-\d{4}(?!\d)",
            r"(?<=foo=)\S+",
            r"([a-z])\1",
            r"a(?=X)|b(?= )|\d+(?!\d)",
            r"(?m)^\w+(?==)",
            r"(?=a)",
            r"\w*(?=X)",
            r"foo\K=(?=b)",
            r"(?i)(?<=\s)E\w+$",
            r"(?!x)[\s\S]{5,9}(?=.)",
        ] {
            let whole: Vec<_> = build(pattern)
                .expect("compiles")
                .find_iter(text)
                .map(|found| found.expect("within the limit"))
                .map(|found| (found.start(), found.end()))
                .filter(|(start, end)| start != end)
                .collect();
            for window in [1, 2, 3, 7, 1_000] {
                let windowed = find_in_windows(pattern, 0, text, window, &CancelToken::new())
                    .expect("searches")
                    .expect("can be windowed");
                assert_eq!(windowed, whole, "{pattern} with a window of {window}");
            }
        }
        // The value group of a match keeps its number inside the wrapper.
        for window in [1, 3, 1_000] {
            let value = find_in_windows(r"foo=(\w+)(?=;)", 1, text, window, &CancelToken::new())
                .expect("searches")
                .expect("can be windowed");
            let values: Vec<_> = value
                .iter()
                .map(|&(start, end)| &text[start..end])
                .collect();
            assert_eq!(values, ["bar"]);
        }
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

    fn rule(id: &str, pattern: &str, match_type: MatchType) -> RedactionRule {
        RedactionRule {
            id: id.to_string(),
            name: id.to_string(),
            pattern: pattern.to_string(),
            match_type,
            case_sensitive: true,
            enabled: true,
            category: RuleCategory::Custom,
            ..Default::default()
        }
    }

    fn literal(id: &str, pattern: &str) -> RedactionRule {
        rule(id, pattern, MatchType::Literal)
    }

    fn span_keys(spans: &[MatchSpan]) -> Vec<(usize, usize, String)> {
        spans
            .iter()
            .map(|s| (s.start, s.end, s.rule_id.clone()))
            .collect()
    }

    #[test]
    fn a_compiled_set_reused_across_texts_matches_like_a_fresh_compile() {
        let mut whole = literal("w", "guide");
        whole.whole_word = true;
        let mut off = literal("off", "never");
        off.enabled = false;
        let mut insensitive = literal("i", "Proposal");
        insensitive.case_sensitive = false;
        let rules = vec![
            literal("lit", "SECRET"),
            whole,
            off,
            insensitive,
            rule("phone", r"\d{3}-\d{4}", MatchType::Regex),
            rule("key", r"(?<=key=)\w+", MatchType::Regex),
        ];
        let texts = [
            "SECRET guide guidelines 555-1234",
            "proposals and PROPOSAL, key=abc",
            "a cafe\u{0301} SECRETS never",
            "",
        ];
        let cancel = CancelToken::new();
        let compiled = CompiledRules::new(&rules);
        // Twice over, so the second pass runs entirely on cached regexes.
        for _ in 0..2 {
            for text in texts {
                let fresh = find_matches(text, &rules, &cancel).unwrap();
                let reused = find_matches_compiled(text, &compiled, &cancel).unwrap();
                assert_eq!(span_keys(&fresh), span_keys(&reused));
            }
        }
        assert!(!find_matches_compiled(texts[0], &compiled, &cancel)
            .unwrap()
            .iter()
            .any(|s| s.rule_id == "off"));
    }

    /// Spans with and without the automaton, compared in full and in order.
    fn assert_automaton_agrees(rules: &[RedactionRule], texts: &[&str]) {
        let cancel = CancelToken::new();
        let with = CompiledRules::new(rules);
        let without = CompiledRules::without_automaton(rules);
        for text in texts {
            let a = find_matches_compiled(text, &with, &cancel).unwrap();
            let b = find_matches_compiled(text, &without, &cancel).unwrap();
            let keys = |spans: &[MatchSpan]| -> Vec<(usize, usize, String, String)> {
                spans
                    .iter()
                    .map(|s| (s.start, s.end, s.rule_id.clone(), s.text.clone()))
                    .collect()
            };
            assert_eq!(keys(&a), keys(&b), "text {text:?}");
        }
    }

    #[test]
    fn the_automaton_matches_overlapping_and_repeated_literals_like_regexes() {
        let rules = vec![
            literal("ab", "ab"),
            literal("abc", "abc"),
            literal("b", "b"),
            literal("aa", "aa"),
            literal("dup1", "abc"),
            literal("dup2", "abc"),
            literal("proposal", "proposal"),
            literal("cafe", "cafe\u{0301}"),
            literal("multi", "Zürich"),
            rule("phone", r"\d{3}-\d{4}", MatchType::Regex),
            literal("space", "  "),
        ];
        assert_automaton_agrees(
            &rules,
            &[
                "",
                "abcabc ab b aaaa aaa",
                "proposals proposal xproposalx",
                "a caf\u{e9} and a cafe\u{0301}",
                "Zürich, ZÜRICH, zürich 555-1234",
                "a    b   c",
            ],
        );
    }

    #[test]
    fn the_automaton_agrees_on_many_generated_literals() {
        // A fixed pseudo-random generator, so the case is the same every run.
        let mut state: u32 = 12_345;
        let mut next = move |n: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) % n
        };
        let alphabet = ['a', 'b', 'c', ' ', 'é', '-'];
        let mut word =
            |len: u32| -> String { (0..len).map(|_| alphabet[next(6) as usize]).collect() };
        let rules: Vec<RedactionRule> = (0..300)
            .map(|i| literal(&format!("r{i:03}"), &word(1 + i % 4)))
            .collect();
        let texts: Vec<String> = (0..20).map(|i| word(40 + i * 7)).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        assert_automaton_agrees(&rules, &texts);
    }

    #[test]
    fn only_plain_case_sensitive_literals_use_the_automaton() {
        let mut insensitive = literal("i", "abc");
        insensitive.case_sensitive = false;
        let mut whole = literal("w", "abc");
        whole.whole_word = true;
        let phrase = rule("p", "two words", MatchType::Phrase);
        let compiled = CompiledRules::new(&[]);
        assert!(compiled.literals.is_empty());
        let rules = vec![
            insensitive,
            whole,
            phrase,
            literal("l", "abc"),
            literal("blank", "  "),
        ];
        let compiled = CompiledRules::new(&rules);
        let used: Vec<bool> = compiled.rules.iter().map(|e| e.literal.is_some()).collect();
        assert_eq!(used, vec![false, false, true, true, false]);
    }

    #[test]
    fn a_compiled_set_reports_an_invalid_rule_on_every_use() {
        let rules = vec![
            literal("ok", "a"),
            rule("bad", "(unclosed", MatchType::Regex),
        ];
        let compiled = CompiledRules::new(&rules);
        let cancel = CancelToken::new();
        for _ in 0..2 {
            let error = find_matches_compiled("a", &compiled, &cancel).unwrap_err();
            assert_eq!(error.code(), "REGEX_ERROR");
        }
    }

    #[test]
    fn the_limits_are_set_explicitly() {
        assert_eq!(BACKTRACK_LIMIT, 1_000_000);
        const { assert!(COMPILED_SIZE_LIMIT > 0 && DFA_SIZE_LIMIT > 0) };
    }
}
