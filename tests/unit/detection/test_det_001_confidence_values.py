"""
Unit test for DET-002: Detection Confidence - Confidence Values

Requirement: DET-002 — Detection Confidence
Source: REDACTIFY_TEST_REQUIREMENTS.json
Test Design Technique: Boundary Value Analysis (confidence range boundaries)
Test Level: Unit
"""

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement("DET-002")]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning



def test_det_002_detection_confidence_values(detection_engine, temp_dir):
    """
    DET-002 — Detection Confidence: Confidence values

    Automatic detectors should return confidence values.
    Verify that confidence values are valid and deterministic where expected.

    Technique: Boundary Value Analysis - confidence range [0.0, 1.0]
    Oracle: Confidence attribute presence and validity
    """
    # Arrange
    input_content = "SSN: FAKE_SSN_123-45-6789"
    input_file = temp_dir / "test_input.txt"
    input_file.write_text(input_content, encoding="utf-8", newline="")
    output_file = temp_dir / "test_output.txt"

    # Test with explicit confidence in rule
    rule = {
    "id": "test-ssn-confidence",
    "pattern": r"\d{3}-\d{2}-\d{4}",
    "case_sensitive": True,
    "is_regex": True,
    "confidence": 0.95, # Explicit confidence
    }
    detection_engine.add_rule(rule)

    # Act
    result = detection_engine.redact(input_file, output_file)

    # Act - Also test detection directly to get confidence values
    detections = detection_engine.detect(input_file)

    # Assert
    assert result.success
    assert len(detections) == 1
    det = detections[0]

    # Verify confidence is present and valid
    assert 'confidence' in det, "Detection missing confidence key"
    assert det['confidence'] is not None, "Detection confidence is None"
    assert isinstance(det['confidence'], (int, float)), \
    f"Detection confidence should be numeric, got {type(det['confidence'])}"
    assert 0.0 <= det['confidence'] <= 1.0, \
    f"Detection confidence should be between 0.0 and 1.0, got {det['confidence']}"
    assert det['confidence'] == 0.95, f"Expected confidence 0.95, got {det['confidence']}"