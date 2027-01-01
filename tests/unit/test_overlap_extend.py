"""F8 (D-185): a match that partly overlaps a winner is not lost; the winner is
extended over the part nothing else covers (TRD section 18)."""

import pytest

from redactify.matcher import compile_rules, find_matches, resolve_overlaps
from redactify.models import RedactionRule

pytestmark = [pytest.mark.unit]
# Oracle: Independent - the expected spans are written by hand
# Technique: boundary_value


def _resolve(text, rules):
    spans = resolve_overlaps(find_matches(text, compile_rules(rules)), text)
    return [(s.rule.id, s.text) for s in spans]


@pytest.mark.requirement("RED")
@pytest.mark.technique("boundary_value")
def test_a_partly_overlapping_loser_extends_the_winner():
    rules = [
        RedactionRule(id="win", pattern="ab-cd", priority=10),
        RedactionRule(id="lose", pattern="cd-ef"),
    ]
    assert _resolve("x ab-cd-ef y", rules) == [("win", "ab-cd-ef")]


@pytest.mark.requirement("RED")
@pytest.mark.technique("boundary_value")
def test_a_loser_between_two_winners_fills_the_gap_and_keeps_both():
    rules = [
        RedactionRule(id="a", pattern="ab", priority=10),
        RedactionRule(id="b", pattern="ef", priority=10),
        RedactionRule(id="lose", pattern="b-cd-e"),
    ]
    assert _resolve("ab-cd-ef", rules) == [("a", "ab-cd-"), ("b", "ef")]
