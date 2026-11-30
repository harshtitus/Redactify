"""Unit tests for TRD §52 Row 17: Case comparison — case-sensitive rule redacts its match.

Requirement: Row 17 - Case comparison
Source: REDACTIFY_TRD_1_4.md §52 / §35.2.1
Test Design Technique: requirements_based_testing
Test Level: Unit
"""

import pytest

pytestmark = [pytest.mark.unit]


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