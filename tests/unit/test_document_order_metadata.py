"""Unit tests for TRD §52 Row 19: Document order — body values are redacted.

Requirement: Row 19 - Document order
Source: REDACTIFY_TRD_1_4.md §52 / §38.1.1.1
Test Design Technique: requirements_based_testing
Test Level: Unit

.. note::
    Document-order numbering is Rust-only per TRD §73. This test verifies
    that body SSN values are redacted; metadata-only numbering is tested
    at the Rust layer.
"""

import pytest

pytestmark = [pytest.mark.unit]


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