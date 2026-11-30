//! Deterministic overlap resolution (TRD section 17).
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
pub fn resolve_overlaps(mut spans: Vec<MatchSpan>) -> Vec<MatchSpan> {
    spans.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
            .then_with(|| type_specificity(b.match_type).cmp(&type_specificity(a.match_type)))
            .then_with(|| a.start.cmp(&b.start))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });

    let mut selected: Vec<MatchSpan> = Vec::new();
    for candidate in spans {
        let overlaps = selected
            .iter()
            .any(|taken| candidate.start < taken.end && taken.start < candidate.end);
        if !overlaps {
            selected.push(candidate);
        }
    }

    selected.sort_by_key(|span| (span.start, span.end));
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let resolved = resolve_overlaps(vec![span("short", 0, 6, 0), span("long", 0, 9, 0)]);
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].rule_id, "long");
    }

    #[test]
    fn explicit_priority_beats_length() {
        let resolved = resolve_overlaps(vec![span("short", 0, 6, 10), span("long", 0, 9, 0)]);
        assert_eq!(resolved[0].rule_id, "short");
    }

    #[test]
    fn adjacent_matches_both_survive() {
        let resolved = resolve_overlaps(vec![span("a", 0, 6, 0), span("b", 6, 12, 0)]);
        assert_eq!(resolved.len(), 2);
    }

    #[test]
    fn resolution_is_deterministic() {
        let build = || vec![span("b", 0, 5, 0), span("a", 0, 5, 0), span("c", 3, 8, 0)];
        let first = resolve_overlaps(build());
        let second = resolve_overlaps(build());
        assert_eq!(first.len(), second.len());
        for (a, b) in first.iter().zip(second.iter()) {
            assert_eq!(a.rule_id, b.rule_id);
            assert_eq!(a.start, b.start);
        }
    }
}
