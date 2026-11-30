"""
Consolidated unit tests for CORRUPTION (req 144)

Requirement: CORRUPTION — Non-sensitive content must be preserved.
After redaction, verify non-sensitive content is preserved.

Source: REDACTIFY_TEST_REQUIREMENTS.json
Test Design Technique: Metamorphic Testing (preservation relation)
Test Level: Unit
Audit Finding: DEFECT - Non-length-preserving mode support ambiguous (ambiguities.md §CORRUPTION)
"""
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

import pytest
from pathlib import Path

pytestmark = [pytest.mark.unit, pytest.mark.requirement("CORRUPTION"), pytest.mark.critical]


def test_corruption_preserves_sentences_around_sensitive_value(validation_engine, tmp_path):
    """
    CORRUPTION (req 144) - Non-sensitive sentences must remain unchanged.
    """
    first = "The first sentence must remain unchanged."
    second = "The secret is TEST_SECRET_ALPHA and must go."
    third = "The third sentence must remain unchanged."
    input_file = tmp_path / "validation_input.txt"
    input_file.write_text(f"{first} {second} {third}", encoding="utf-8")
    output = tmp_path / "preservation_out.txt"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(input_file, output)

    assert result.success, f"Redaction failed: {result.error}"
    output_content = output.read_text(encoding="utf-8")

    assert first in output_content, "First sentence was corrupted"
    assert third in output_content, "Third sentence was corrupted"
    assert "TEST_SECRET_ALPHA" not in output_content, "Secret survived redaction"
    assert "The secret is" in output_content, "Text adjacent to the secret was removed along with it"
    assert "and must go." in output_content, "Text adjacent to the secret was removed along with it"


def test_corruption_output_length_matches_input_for_length_preserving_mode(validation_engine, tmp_path):
    """
    CORRUPTION (req 144) - In length-preserving replacement mode the output must be the same size as the input.
    """
    content = "alpha TEST_SECRET_ALPHA bravo TEST_SECRET_ALPHA charlie\n"
    input_file = tmp_path / "validation_input.txt"
    input_file.write_text(content, encoding="utf-8")
    output = tmp_path / "length_out.txt"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(input_file, output)

    assert result.success, f"Redaction failed: {result.error}"
    output_content = output.read_text(encoding="utf-8")
    assert len(output_content) == len(content), (
    f"Length-preserving replacement changed the document size: "
    f"{len(content)} -> {len(output_content)}"
    )
    assert "alpha " in output_content, "Leading text was dropped"
    assert " bravo " in output_content, "Interstitial text was dropped"
    assert " charlie" in output_content, "Trailing text was dropped"


def test_corruption_rule_replacement_text_does_not_corrupt_adjacent_content(validation_engine, tmp_path):
    """
    CORRUPTION (req 144) - A multi-character replacement string must not consume adjacent characters.
    """
    content = "AAA TEST_SECRET_ALPHA BBB"
    input_file = tmp_path / "validation_input.txt"
    input_file.write_text(content, encoding="utf-8")
    output = tmp_path / "adjacent_out.txt"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(input_file, output)

    assert result.success, f"Redaction failed: {result.error}"
    output_content = output.read_text(encoding="utf-8")
    assert output_content.startswith("AAA "), f"Leading content corrupted: {output_content!r}"
    assert output_content.endswith(" BBB"), f"Trailing content corrupted: {output_content!r}"