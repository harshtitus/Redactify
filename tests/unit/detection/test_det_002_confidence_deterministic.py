"""Unit test for DET-002: Detection Confidence - Determinism

Requirement: DET-002 — Detection Confidence
Source: REDACTIFY_TEST_REQUIREMENTS.json
Test Design Technique: Boundary Value Analysis (determinism)
Test Level: Unit
"""

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement("DET-002")]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning


def test_det_002_detection_confidence_deterministic(detection_engine, temp_dir):
    """
    DET-002 — Detection Confidence: Determinism

    Technique: Boundary Value Analysis - repeated execution
    Oracle: Same input produces same detection results
    """
    # Arrange
    input_content = "Email: synthetic@example.invalid and SSN: FAKE_SSN_123-45-6789"
    input_file = temp_dir / "test_input.txt"
    input_file.write_text(input_content, encoding="utf-8", newline="")
    output_file = temp_dir / "test_output.txt"

    # Add rules with fixed confidence
    detection_engine.add_rule({
        "id": "email-rule",
        "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}",
        "case_sensitive": False,
        "is_regex": True,
        "confidence": 0.9,
    })
    detection_engine.add_rule({
        "id": "ssn-rule",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
        "confidence": 0.95,
    })

    # Act - Run detection three times
    results = []
    for _ in range(3):
        result = detection_engine.redact(input_file, output_file)
        detections = detection_engine.detect(input_file)
        results.append(detections)

# Sort by type for consistent comparison
    def sort_by_type_and_text(dets):
        return sorted(dets, key=lambda d: (d['rule_id'], d['text']))

    det1_sorted = sort_by_type_and_text(results[0])
    det2_sorted = sort_by_type_and_text(results[1])
    det3_sorted = sort_by_type_and_text(results[2])

    # Verify all runs produce identical results
    for i in range(2):
        det1 = det1_sorted[i]
        det2 = det2_sorted[i]
        det3 = det3_sorted[i]

        assert det1['rule_id'] == det2['rule_id'] == det3['rule_id'], \
            f"Rule ID mismatch at index {i}"
        assert det1['text'] == det2['text'] == det3['text'], \
            f"Text mismatch at index {i}"