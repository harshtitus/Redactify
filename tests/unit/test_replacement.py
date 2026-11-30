"""Replacement modes and what a replacement may and may not do (TRD 20.1, 73).

Level: unit.  Engine: the real implementation through the ``redaction_engine``
adapter (function-scoped).

DRAFT consolidation of the replacement tests, which exist in THREE copies:

    unit/replacement/*   (4 files)
    unit/test_replacement_overlapping.py + _fixed.py   (4 of its 12 tests)

What changed (spec section references are to
REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md):

* One parametrised table per behaviour, exact output strings, no loops (6, 11).
* ``test_replacement_type_based`` asserted ``"[REGEX]" in output  # Both are
  regex type in our mock``. There is no mock; the oracle is now the whole
  output string, and the literal-rule case that was missing is added.
* The "replacement does not trigger other rules" test asserted only that the
  replacement text was present. It now asserts the exact output and count, and
  adds the case where the replacement itself contains another rule's pattern.
* Modes the old files never tested are added from TRD 73: ``category``, a
  per-rule replacement, newline preservation in ``char`` mode.
* The "independent oracle" helper re-read the text file the test had already
  read; it is dropped.

Python-engine modes are those of TRD 73 (``char`` default, ``fixed``, ``type``,
``category``). Labelled numbering and ``blank`` are Rust-side and are tested
there.
"""

import pytest

pytestmark = [pytest.mark.unit]

B = "\u2588"


def _apply(engine, tmp_path, text, specs, mode=None, mode_text=None):
    source = tmp_path / "input.txt"
    target = tmp_path / "output.txt"
    source.write_text(text, encoding="utf-8", newline="")
    for rule_id, pattern, extras in specs:
        engine.add_rule(
            {"id": rule_id, "pattern": pattern, "case_sensitive": True, "is_regex": False, **extras}
        )
    if mode is not None:
        engine.set_replacement_mode(mode, mode_text)
    result = engine.redact(source, target)
    return result, target.read_text(encoding="utf-8")


# ---------------------------------------------------------------------------
# Replacement modes: what is written in place of a match (TRD 73 table)
# Technique: decision table (mode x rule kind), equivalence partitioning
# ---------------------------------------------------------------------------

SECRET = [("secret", "SECRET", {})]
SSN_AND_EMAIL = [
    ("ssn", r"\d{3}-\d{2}-\d{4}", {"is_regex": True}),
    ("email", r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", {"is_regex": True, "case_sensitive": False}),
]

MODE_CASES = [
    pytest.param("The SECRET code is 12345.", SECRET, None, None,
                 f"The {B * 6} code is 12345.", 1, id="default_is_one_block_per_character"),
    pytest.param("The SECRET code is 12345.", SECRET, "char", None,
                 f"The {B * 6} code is 12345.", 1, id="char_selected_explicitly"),
    pytest.param("The SECRET code is 12345.", SECRET, "fixed", "[REDACTED]",
                 "The [REDACTED] code is 12345.", 1, id="fixed_with_explicit_text"),
    pytest.param("The SECRET code is 12345.", SECRET, "fixed", "<<X>>",
                 "The <<X>> code is 12345.", 1, id="fixed_with_other_text"),
    pytest.param("SECRET and SECRET", SECRET, "fixed", "[X]",
                 "[X] and [X]", 2, id="fixed_text_is_not_numbered_or_varied"),
    pytest.param("The SECRET code is 12345.", SECRET, "type", None,
                 "The [LITERAL] code is 12345.", 1, id="type_tag_for_a_literal_rule"),
    pytest.param("SSN: 123-45-6789 and Email: a@example.invalid", SSN_AND_EMAIL, "type", None,
                 "SSN: [REGEX] and Email: [REGEX]", 2, id="type_tag_for_regex_rules"),
    pytest.param("The SECRET code is 12345.", [("secret", "SECRET", {"category": "pii"})], "category", None,
                 "The [PII] code is 12345.", 1, id="category_tag"),
]


@pytest.mark.requirement(["REPLACEMENT", "TRD 73", "TRD 20.1"])
@pytest.mark.technique("decision_table")
@pytest.mark.parametrize("text, specs, mode, mode_text, expected, count", MODE_CASES)
def test_replacement_mode_writes_the_expected_text_in_place_of_each_match(
    redaction_engine, tmp_path, text, specs, mode, mode_text, expected, count
):
    """REQ: REPLACEMENT / TRD 73 mode table. Level: unit. Technique: decision table (mode x rule kind)."""
    # Act
    result, output = _apply(redaction_engine, tmp_path, text, specs, mode, mode_text)

    # Assert
    assert result.success, result.error
    assert output == expected
    assert result.replacement_count == count


@pytest.mark.requirement(["REPLACEMENT", "TRD 73"])
@pytest.mark.technique("decision_table")
def test_fixed_mode_without_text_uses_the_engines_default_tag(redaction_engine, tmp_path):
    """REQ: REPLACEMENT / TRD 73. Level: unit. Technique: decision table.

    TRD 1.4 sections 38.1 and 73: with no fixed text configured, the fixed
    mode writes the default tag ``[RDT]``. This test previously pinned
    ``[REDACTED]`` as a characterisation of a TRD/code conflict; the owner
    approved migrating the code to the TRD (2026-11-28), so it now asserts the
    requirement.
    """
    # Act
    result, output = _apply(redaction_engine, tmp_path, "The SECRET code", SECRET, "fixed")

    # Assert
    assert output == "The [RDT] code"
    assert result.replacement_count == 1


@pytest.mark.requirement(["REPLACEMENT", "TRD 38.1"])
@pytest.mark.technique("boundary_value_analysis")
def test_char_mode_preserves_newlines_inside_a_match(redaction_engine, tmp_path):
    """REQ: REPLACEMENT / TRD 38.1 (newlines preserved, length preserved). Level: unit. Technique: BVA (line break inside a match)."""
    # Arrange
    specs = [("two-lines", "AB\nCD", {"is_regex": True})]

    # Act
    result, output = _apply(redaction_engine, tmp_path, "x AB\nCD y", specs)

    # Assert
    assert output == f"x {B * 2}\n{B * 2} y"
    assert len(output) == len("x AB\nCD y")


# ---------------------------------------------------------------------------
# Per-rule replacement text takes precedence over the job's mode
# ---------------------------------------------------------------------------

WITH_TEXT = ("with-text", "SECRET", {"replacement": "<<R>>"})
NO_TEXT = ("no-text", "123", {})

RULE_TEXT_CASES = [
    pytest.param([WITH_TEXT], None, None, "The <<R>> code and 123",
                 id="char_mode_rule_text_wins"),
    pytest.param([WITH_TEXT, NO_TEXT], "fixed", "[X]", "The <<R>> code and [X]",
                 id="fixed_mode_rule_text_wins_other_rule_uses_the_mode"),
]


@pytest.mark.requirement(["REPLACEMENT", "TRD 20.1"])
@pytest.mark.technique("decision_table")
@pytest.mark.parametrize("specs, mode, mode_text, expected", RULE_TEXT_CASES)
def test_a_rules_own_replacement_text_overrides_the_job_mode(
    redaction_engine, tmp_path, specs, mode, mode_text, expected
):
    """REQ: REPLACEMENT / TRD 20.1. Level: unit. Technique: decision table (rule text x job mode)."""
    # Act
    result, output = _apply(redaction_engine, tmp_path, "The SECRET code and 123", specs, mode, mode_text)

    # Assert
    assert result.success, result.error
    assert output == expected


# ---------------------------------------------------------------------------
# A replacement is never re-scanned (TRD 20.1: replace after overlaps resolve)
# Technique: error guessing (replacement text that looks like another rule)
# ---------------------------------------------------------------------------

NO_RESCAN_CASES = [
    pytest.param(
        "Code: SECRET",
        [("rule-a", "SECRET", {}), ("rule-b", "123", {})],
        "REDACTED123",
        "Code: REDACTED123",
        id="replacement_contains_another_rules_pattern",
    ),
    pytest.param(
        "Code: SECRET",
        [("rule-a", "SECRET", {}), ("rule-b", "REDACTED", {})],
        "[REDACTED]",
        "Code: [REDACTED]",
        id="replacement_contains_a_whole_other_rule_literal",
    ),
    pytest.param(
        "Code: SECRET",
        [("rule-a", "SECRET", {})],
        "SECRET",
        "Code: SECRET",
        id="replacement_equals_its_own_rules_pattern",
    ),
]


@pytest.mark.requirement(["REPLACEMENT", "TRD 20.1"])
@pytest.mark.technique("error_guessing")
@pytest.mark.parametrize("text, specs, fixed_text, expected", NO_RESCAN_CASES)
def test_replacement_text_is_not_scanned_by_any_rule(
    redaction_engine, tmp_path, text, specs, fixed_text, expected
):
    """REQ: REPLACEMENT / TRD 20.1. Level: unit. Technique: error guessing.

    Exactly one replacement is recorded: if the written tag were matched again
    the count would be 2 and the output would contain blocks.
    """
    # Act
    result, output = _apply(redaction_engine, tmp_path, text, specs, "fixed", fixed_text)

    # Assert
    assert result.success, result.error
    assert output == expected
    assert result.replacement_count == 1
