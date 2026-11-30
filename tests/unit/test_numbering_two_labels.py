"""Unit tests for TRD §52 Row 12: Numbering — the same text under two labels gets two tags.

Requirement: Row 12 - Numbering
Source: REDACTIFY_TRD_1_4.md §52 / §38.1.1.1
Test Design Technique: requirements_based_testing
Test Level: Unit

.. note::
    Labelled numbering is Rust-only per TRD §73. This test verifies basic
    redaction of two rules with different labels; numbering semantics are
    tested at the Rust layer.
"""

import pytest

pytestmark = [pytest.mark.unit]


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