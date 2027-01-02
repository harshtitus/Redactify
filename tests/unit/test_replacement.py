"""Replacement modes and what a replacement may and may not do (TRD 20.1, 73).

Level: unit.  Engine: the real implementation through the ``redaction_engine``
adapter (function-scoped).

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


# ---------------------------------------------------------------------------
# Two rules in one job (TRD 35.2.1, 38.1.1.1): every matched value is removed.
# Labelled numbering and document order are Rust-only (TRD 73) and tested there.
# Technique: requirements based testing
# ---------------------------------------------------------------------------


@pytest.mark.requirement(["REPLACEMENT", "TRD 20.1"])
def test_case_sensitive_rule_redacts_match(redaction_engine, temp_dir):
    """
    Test that a case-sensitive rule redacts its exact match while a
    case-insensitive rule handles other case variants.
    """
    # Arrange
    input_content = "Proposal PROPOSAL proposal"
    input_file = temp_dir / "test_input.txt"
    input_file.write_text(input_content, encoding="utf-8", newline="")

    output_file = temp_dir / "test_output.txt"

    # Rule 1: Case-sensitive rule matching "Proposal" (exact case)
    rule1 = {
        "id": "case-sens-rule",
        "pattern": "Proposal",
        "case_sensitive": True,
        "is_regex": False,
        "label": "case_sensitive",
    }
    # Rule 2: Case-insensitive rule matching "proposal" (any case)
    rule2 = {
        "id": "case-insens-rule",
        "pattern": "proposal",
        "case_sensitive": False,
        "is_regex": False,
        "label": "case_insensitive",
    }

    redaction_engine.add_rule(rule1)
    redaction_engine.add_rule(rule2)

    # Act
    result = redaction_engine.redact(input_file, output_file)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    output_content = output_file.read_text(encoding="utf-8", errors="replace")

    # Case-sensitive match "Proposal" should be redacted
    assert "Proposal" not in output_content, \
        "Case-sensitive match 'Proposal' should be redacted"

    # Case-insensitive rule should handle "PROPOSAL" and "proposal" variants
    output_lower = output_content.lower()
    # At minimum, no unredacted "proposal" should remain (case-insensitive match)
    assert "proposal" not in output_lower or output_lower.count("proposal") == 0, \
        "Case-insensitive rules should redact all case variants of 'proposal'"


@pytest.mark.requirement(["REPLACEMENT", "TRD 20.1"])
def test_two_rules_with_different_labels_redact_independently(redaction_engine, temp_dir):
    """
    Test that two rules with different labels both fire and redact
    independently. Numbering assignment is verified at the Rust layer.
    """
    # Arrange
    input_content = "SSN: 123-45-6789 and project: 123-45-6789"
    input_file = temp_dir / "test_input.txt"
    input_file.write_text(input_content, encoding="utf-8", newline="")

    output_file = temp_dir / "test_output.txt"

    # Rule 1: SSN label
    rule1 = {
        "id": "ssn-label1",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
        "label": "ssn",
    }
    # Rule 2: Project label (different label, same pattern)
    rule2 = {
        "id": "project-label2",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
        "label": "project",
    }

    redaction_engine.add_rule(rule1)
    redaction_engine.add_rule(rule2)

    # Act
    result = redaction_engine.redact(input_file, output_file)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    output_content = output_file.read_text(encoding="utf-8", errors="replace")

    # Both SSN values should be redacted (replacement_count = 2)
    assert result.replacement_count == 2, \
        f"Expected replacement_count=2, got {result.replacement_count}"

    # Neither original SSN value should remain in output
    assert "123-45-6789" not in output_content, \
        "Original SSN value should be redacted"


@pytest.mark.requirement(["REPLACEMENT", "TRD 20.1"])
def test_body_ssns_are_redacted(redaction_engine, temp_dir):
    """
    Test that SSN values in body text are redacted. Metadata-only numbering
    is verified at the Rust layer.
    """
    # Arrange
    input_content = "Employee: 987-65-4321 and Manager: 111-22-3344"
    input_file = temp_dir / "test_input.txt"
    input_file.write_text(input_content, encoding="utf-8", newline="")

    output_file = temp_dir / "test_output.txt"

    # Rule 1: First SSN in body
    rule1 = {
        "id": "ssn-body-1",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
        "label": "body",
    }
    # Rule 2: Second SSN in body
    rule2 = {
        "id": "ssn-body-2",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
        "label": "body",
    }

    redaction_engine.add_rule(rule1)
    redaction_engine.add_rule(rule2)

    # Act
    result = redaction_engine.redact(input_file, output_file)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    output_content = output_file.read_text(encoding="utf-8", errors="replace")

    # Body values should be redacted (replacement_count = 2 for body SSNs only)
    assert result.replacement_count == 2, \
        f"Expected replacement_count=2 (body SSNs), got {result.replacement_count}"

    # Body SSN values should be redacted
    assert "987-65-4321" not in output_content, \
        "Body SSN value should be redacted"
    assert "111-22-3344" not in output_content, \
        "Body SSN value should be redacted"
