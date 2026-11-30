"""Overlap resolution and ordering (TRD 18).

Level: unit.  Engine: the real implementation through the ``redaction_engine``
adapter (function-scoped).

DRAFT consolidation of the overlap and ordering tests, which exist in THREE
copies today:

    unit/overlap/*   (4 files)      unit/ordering/*  (4 files)
    unit/test_replacement_overlapping.py + _fixed.py   (8 of its 12 tests)

What changed (spec section references are to
REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md):

* The old tests asserted ``"SECRET" not in output`` or
  ``len(output) <= len(input) + 10``. A partial redaction or an engine that
  blanks the whole document passes both. TRD 18 fixes the winner of every
  overlap (explicit priority, then longer match, then more specific type, then
  earlier start, then rule id), so each case here asserts the exact output
  AND the exact (rule id, start, end) of every span (6, 11).
* ``test_overlapping_match_no_corruption`` and
  ``test_redaction_ordering_character_offsets_valid`` accepted either rule as
  the winner ("whichever wins"). TRD 18 names the winner; so do the cases.
* One parametrised table, no ``for`` loops or ``if`` in test bodies (6).
* The determinism test ran the engine five times on ONE engine object. It now
  compares two independent engines, which is the metamorphic relation the
  spec asks for (15.2).
* Cases already covered by ``test_rules.py`` (text outside a match is
  untouched, adjacent literal matches) are not repeated.
"""

import pytest

from tests.conftest import RedactionEngine

pytestmark = [pytest.mark.unit]

B = "\u2588"


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _rules(specs):
    return [
        {"id": rule_id, "pattern": pattern, "case_sensitive": True, "is_regex": False, **extras}
        for rule_id, pattern, extras in specs
    ]


def _run(engine, tmp_path, text, specs, name="run"):
    folder = tmp_path / name
    folder.mkdir()
    source = folder / "input.txt"
    target = folder / "output.txt"
    source.write_text(text, encoding="utf-8", newline="")
    for rule in _rules(specs):
        engine.add_rule(rule)
    result = engine.redact(source, target)
    return result, target.read_text(encoding="utf-8")


def _spans(result):
    return sorted((d.rule_id, d.start, d.end) for d in result.detections)


# ---------------------------------------------------------------------------
# TRD 18 resolution order
# Technique: decision table over the priority rules + requirements-based
# (the TRD's own worked example is the first row)
# ---------------------------------------------------------------------------

OVERLAP_CASES = [
    pytest.param(
        "John Smith",
        [("a", "John", {}), ("b", "John Smith", {})],
        B * 10,
        [("b", 0, 10)],
        id="trd18_example_longer_match_wins",
    ),
    pytest.param(
        "TEST_SECRET_ALPHA",
        [("short", "SECRET", {}), ("long", "TEST_SECRET_ALPHA", {})],
        B * 17,
        [("long", 0, 17)],
        id="longer_match_wins_when_it_contains_the_shorter",
    ),
    pytest.param(
        "The code is TEST_SECRET_ALPHA and also SECRET",
        [("short", "SECRET", {}), ("long", "TEST_SECRET_ALPHA", {})],
        f"The code is {B * 17} and also {B * 6}",
        [("long", 12, 29), ("short", 39, 45)],
        id="shorter_rule_still_applies_where_nothing_overlaps",
    ),
    pytest.param(
        "START MIDDLE END",
        [("rule1", "START MIDDLE", {}), ("rule2", "MIDDLE END", {})],
        f"{B * 12} END",
        [("rule1", 0, 12)],
        id="partial_overlap_longer_match_wins",
    ),
    pytest.param(
        "AAA BBB CCC DDD",
        [("rule1", "AAA BBB", {}), ("rule2", "BBB CCC", {}), ("rule3", "CCC DDD", {})],
        f"{B * 7} {B * 7}",
        [("rule1", 0, 7), ("rule3", 8, 15)],
        id="equal_length_chain_earlier_start_wins",
    ),
    pytest.param(
        "AAA BBB CCC",
        [("z-early", "AAA BBB", {}), ("a-late", "BBB CCC", {})],
        f"{B * 7} CCC",
        [("z-early", 0, 7)],
        id="equal_length_pair_start_position_beats_rule_id",
    ),
    pytest.param(
        "SECRET",
        [("b-rule", "SECRET", {}), ("a-rule", "SECRET", {})],
        B * 6,
        [("a-rule", 0, 6)],
        id="identical_span_stable_rule_id_wins",
    ),
    pytest.param(
        "TEST_SECRET_ALPHATEST_SECRET_ALPHA",
        [("secret", "SECRET", {})],
        f"TEST_{B * 6}_ALPHATEST_{B * 6}_ALPHA",
        [("secret", 5, 11), ("secret", 22, 28)],
        id="adjacent_non_overlapping_matches_both_applied",
    ),
]


@pytest.mark.requirement(["OVERLAP", "TRD 18"])
@pytest.mark.technique("decision_table")
@pytest.mark.parametrize("text, specs, expected, spans", OVERLAP_CASES)
def test_overlap_resolution_selects_the_span_the_trd_priority_order_names(
    redaction_engine, tmp_path, text, specs, expected, spans
):
    """REQ: OVERLAP / TRD 18. Level: unit. Technique: decision table + requirements-based.

    One replacement per region: the output is the exact string below and the
    detections are exactly the winning spans, so a double redaction, a partial
    splice or a wrong winner each fail.
    """
    # Act
    result, output = _run(redaction_engine, tmp_path, text, specs)

    # Assert
    assert result.success, result.error
    assert output == expected
    assert _spans(result) == spans
    assert result.replacement_count == len(spans)


@pytest.mark.requirement(["OVERLAP", "TRD 18"])
@pytest.mark.technique("decision_table")
def test_higher_explicit_priority_beats_a_longer_match(redaction_engine, tmp_path):
    """REQ: OVERLAP / TRD 18 step 1. Level: unit. Technique: decision table.

    CHARACTERISATION of direction. TRD 18 lists "explicit rule priority" first
    but does not say whether a larger or a smaller number wins. matcher.py
    (_sort_key) makes the LARGER number win. Owner: confirm and add one line
    to TRD 18; if the other direction is intended, invert this test.
    """
    # Arrange
    specs = [("a", "John", {"priority": 5}), ("b", "John Smith", {"priority": 1})]

    # Act
    result, output = _run(redaction_engine, tmp_path, "John Smith", specs)

    # Assert
    assert output == f"{B * 4} Smith"
    assert _spans(result) == [("a", 0, 4)]


# ---------------------------------------------------------------------------
# Metamorphic relations (spec 15.2): rule order, independent runs, re-redaction
# ---------------------------------------------------------------------------

REORDER_CASES = [
    pytest.param("John Smith and John", [("a", "John", {}), ("b", "John Smith", {})], id="trd18_example"),
    pytest.param(
        "AAA BBB CCC DDD",
        [("rule1", "AAA BBB", {}), ("rule2", "BBB CCC", {}), ("rule3", "CCC DDD", {})],
        id="equal_length_chain",
    ),
    pytest.param("SECRET", [("b-rule", "SECRET", {}), ("a-rule", "SECRET", {})], id="identical_span"),
]


@pytest.mark.requirement(["ORDERING", "TRD 18"])
@pytest.mark.technique("metamorphic")
@pytest.mark.parametrize("text, specs", REORDER_CASES)
def test_reversing_the_rule_order_changes_neither_output_nor_spans(
    engine_config, tmp_path, text, specs
):
    """REQ: ORDERING / TRD 18. Level: unit. Technique: metamorphic (rule order).

    The resolution order is defined by priority, length, type, position and
    rule id, never by the order rules were added.
    """
    # Act: two independent engines, same rules in opposite order
    forward_result, forward = _run(RedactionEngine(config=engine_config), tmp_path, text, specs, "forward")
    reverse_result, reverse = _run(RedactionEngine(config=engine_config), tmp_path, text, specs[::-1], "reverse")

    # Assert
    assert forward == reverse
    assert _spans(forward_result) == _spans(reverse_result)


@pytest.mark.requirement(["ORDERING", "TRD 18"])
@pytest.mark.technique("metamorphic")
def test_independent_engines_give_the_same_result_for_many_rules(engine_config, tmp_path):
    """REQ: ORDERING / TRD 18. Level: unit. Technique: metamorphic (same input, same output).

    The original ran one engine object five times in a loop. Two fresh engines
    is the relation the spec names, and the output is compared to the expected
    string, not only to itself.
    """
    # Arrange
    text = "A1 B2 C3 D4 E5"
    specs = [(f"rule{n}", token, {}) for n, token in enumerate(["A1", "B2", "C3", "D4", "E5"], start=1)]

    # Act
    first_result, first = _run(RedactionEngine(config=engine_config), tmp_path, text, specs, "first")
    second_result, second = _run(RedactionEngine(config=engine_config), tmp_path, text, specs, "second")

    # Assert
    assert first == second == f"{B * 2} {B * 2} {B * 2} {B * 2} {B * 2}"
    assert _spans(first_result) == _spans(second_result)
    assert first_result.replacement_count == 5


@pytest.mark.requirement(["ORDERING", "TRD 18"])
@pytest.mark.technique("metamorphic")
def test_redacting_already_redacted_output_is_a_no_op(redaction_engine, engine_config, tmp_path):
    """REQ: ORDERING / TRD 18. Level: unit. Technique: metamorphic (idempotence)."""
    # Arrange
    text = "TEST_SECRET_ALPHA TEST_SECRET_ALPHA TEST_SECRET_ALPHA"
    specs = [("secret", "SECRET", {})]
    once = f"TEST_{B * 6}_ALPHA"

    # Act
    first_result, first = _run(redaction_engine, tmp_path, text, specs, "pass1")
    second_result, second = _run(RedactionEngine(config=engine_config), tmp_path, first, specs, "pass2")

    # Assert
    assert first == f"{once} {once} {once}"
    assert first_result.replacement_count == 3
    assert second == first
    assert second_result.replacement_count == 0
