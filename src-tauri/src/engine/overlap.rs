//! Deterministic overlap resolution (TRD section 18).
//!
//! Priority order: explicit rule priority, then longer match, then more
//! specific match type, then earlier start, then stable rule id. The selection
//! is greedy in priority order and never returns two overlapping spans, so no
//! region is ever replaced twice.

use crate::engine::matcher::MatchSpan;
use crate::models::MatchType;

fn type_specificity(match_type: MatchType) -> u8 {
    match match_type {
        MatchType::Literal => 0,
        MatchType::Phrase => 1,
        MatchType::Preset => 2,
        MatchType::Regex => 3,
    }
}

/// Return a deterministic, non-overlapping selection, ordered by position.
///
/// F8 (D-185): a span that lost is not dropped. Each winner it overlaps grows
/// over the part of it no winner covers, up to the next winner, so nothing a
/// rule matched is left in the output.
pub fn resolve_overlaps(spans: Vec<MatchSpan>, text: &str) -> Vec<MatchSpan> {
    let (mut selected, losers) = select(spans);
    for loser in &losers {
        // Winners never overlap, so their ends are sorted as well.
        let first = selected.partition_point(|span| span.end <= loser.start);
        let last = selected[first..].partition_point(|span| span.start < loser.end) + first;
        if first == last {
            continue;
        }
        let floor = if first > 0 {
            selected[first - 1].end
        } else {
            0
        };
        selected[first].start = selected[first].start.min(loser.start.max(floor));
        for index in first..last - 1 {
            selected[index].end = selected[index + 1].start;
        }
        let ceiling = selected.get(last).map_or(loser.end, |next| next.start);
        let end = selected[last - 1].end.max(loser.end.min(ceiling));
        selected[last - 1].end = end;
    }
    if !losers.is_empty() {
        for span in &mut selected {
            span.text = text[span.start..span.end].to_string();
            span.location = crate::models::DocumentLocation::TextOffset {
                start: span.start,
                end: span.end,
            };
        }
    }
    selected
}

/// The winners, ordered by position, and the spans that lost to them.
fn select(mut spans: Vec<MatchSpan>) -> (Vec<MatchSpan>, Vec<MatchSpan>) {
    spans.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
            .then_with(|| type_specificity(b.match_type).cmp(&type_specificity(a.match_type)))
            .then_with(|| a.start.cmp(&b.start))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });

    let mut selected: Vec<MatchSpan> = Vec::new();
    let mut losers: Vec<MatchSpan> = Vec::new();
    // Start to end of every selected span. They never overlap each other, so
    // only the last one starting before the candidate ends can reach into it;
    // comparing with all of them made a text with many matches quadratic.
    let mut taken: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for candidate in spans {
        let overlaps = taken
            .range(..candidate.end)
            .next_back()
            .is_some_and(|(_, end)| candidate.start < *end);
        if !overlaps {
            let end = taken.entry(candidate.start).or_insert(candidate.end);
            *end = candidate.end.max(*end);
            selected.push(candidate);
        } else {
            losers.push(candidate);
        }
    }

    selected.sort_by_key(|span| (span.start, span.end));
    (selected, losers)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILLER: &str = concat!(
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789"
    );

    fn span(id: &str, start: usize, end: usize, priority: u32) -> MatchSpan {
        MatchSpan {
            start,
            end,
            rule_id: id.to_string(),
            text: String::new(),
            priority,
            match_type: MatchType::Literal,
            confidence: 1.0,
            location: crate::models::DocumentLocation::TextOffset { start, end },
        }
    }

    #[test]
    fn longer_match_wins_on_equal_priority() {
        let resolved =
            resolve_overlaps(vec![span("short", 0, 6, 0), span("long", 0, 9, 0)], FILLER);
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].rule_id, "long");
    }

    #[test]
    fn explicit_priority_beats_length() {
        let resolved =
            resolve_overlaps(vec![span("short", 0, 6, 10), span("long", 0, 9, 0)], FILLER);
        assert_eq!(resolved[0].rule_id, "short");
    }

    /// F8 (D-185): a loser's uncovered part grows the winner, up to the next one.
    #[test]
    fn a_partly_overlapping_loser_extends_the_winner() {
        let text = "x ab-cd-ef y";
        let resolved = resolve_overlaps(vec![span("win", 2, 7, 10), span("lose", 5, 10, 0)], text);
        assert_eq!(resolved.len(), 1);
        assert_eq!(
            (resolved[0].rule_id.as_str(), resolved[0].text.as_str()),
            ("win", "ab-cd-ef")
        );

        let text = "ab-cd-ef";
        let resolved = resolve_overlaps(
            vec![
                span("a", 0, 2, 10),
                span("b", 6, 8, 10),
                span("lose", 1, 7, 0),
            ],
            text,
        );
        let got: Vec<(&str, &str)> = resolved
            .iter()
            .map(|s| (s.rule_id.as_str(), s.text.as_str()))
            .collect();
        assert_eq!(got, [("a", "ab-cd-"), ("b", "ef")]);
    }

    #[test]
    fn adjacent_matches_both_survive() {
        let resolved = resolve_overlaps(vec![span("a", 0, 6, 0), span("b", 6, 12, 0)], FILLER);
        assert_eq!(resolved.len(), 2);
    }

    #[test]
    fn the_selection_is_the_one_a_comparison_with_every_span_gives() {
        // Dense spans from a fixed linear congruential sequence.
        let mut seed = 7usize;
        let mut next = |limit: usize| {
            seed = (seed * 1_103_515_245 + 12_345) % (1 << 31);
            (seed >> 8) % limit
        };
        for _ in 0..200 {
            let spans: Vec<MatchSpan> = (0..40)
                .map(|index| {
                    let start = next(120);
                    let end = start + 1 + next(12);
                    span(&format!("r{index:02}"), start, end, next(3) as u32)
                })
                .collect();
            let mut ordered = spans.clone();
            ordered.sort_by(|a, b| {
                (b.priority, b.end - b.start, a.start, &a.rule_id).cmp(&(
                    a.priority,
                    a.end - a.start,
                    b.start,
                    &b.rule_id,
                ))
            });
            let mut expected: Vec<MatchSpan> = Vec::new();
            for candidate in ordered {
                if expected
                    .iter()
                    .all(|taken| candidate.start >= taken.end || taken.start >= candidate.end)
                {
                    expected.push(candidate);
                }
            }
            expected.sort_by_key(|span| span.start);
            let ids = |spans: &[MatchSpan]| -> Vec<String> {
                spans.iter().map(|span| span.rule_id.clone()).collect()
            };
            assert_eq!(ids(&resolve_overlaps(spans, FILLER)), ids(&expected));
        }
    }

    #[test]
    fn resolution_is_deterministic() {
        let build = || vec![span("b", 0, 5, 0), span("a", 0, 5, 0), span("c", 3, 8, 0)];
        let first = resolve_overlaps(build(), FILLER);
        let second = resolve_overlaps(build(), FILLER);
        assert_eq!(first.len(), second.len());
        for (a, b) in first.iter().zip(second.iter()) {
            assert_eq!(a.rule_id, b.rule_id);
            assert_eq!(a.start, b.start);
        }
    }
}
