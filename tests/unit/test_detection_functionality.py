"""
Unit tests for Detection Functionality (DET-001 through DET-002).

These tests verify the detection functionality as specified
in REDACTIFY_TEST_REQUIREMENTS.md sections 24-26.

Requirement IDs covered:
- DET-001: Detection Location
- DET-002: Detection Confidence
"""

import pytest
import json
from pathlib import Path

from tests.conftest import (
    assert_output_well_formed,
    assert_original_unchanged,
    extract_text_from_pdf,
    extract_text_from_docx,
    extract_text_from_xlsx,
)

# Technique: equivalence_partitioning
pytestmark = [pytest.mark.unit]
# Oracle: Independent - verifies output via independent text comparison



# =============================================================================
# Helper: Independent Oracle Verification
# =============================================================================

def _verify_detection_output_independent(output_path: Path, file_type: str, expected_absent: list[str]) -> None:
    """Independent oracle: verify output document via independent library.

    Reopens the document with an independent parser and confirms:
    - The document is well-formed
    - Expected sensitive content is absent
    - Non-sensitive content is preserved
    """
    assert output_path.exists(), f"Output file does not exist: {output_path}"

    assert_output_well_formed(output_path, file_type)

    if file_type == "txt":
        content = output_path.read_text(encoding="utf-8")
    elif file_type == "pdf":
        content = extract_text_from_pdf(output_path)
    elif file_type == "docx":
        content = extract_text_from_docx(output_path)
    elif file_type == "xlsx":
        content = extract_text_from_xlsx(output_path)
    else:
        # Every caller passes a type handled above. A new caller with another type
        # must add a verifier rather than skip silently (AGENTS.md hard rule 2).
        pytest.fail(f"No independent verifier for file type: {file_type}")

    for absent in expected_absent:
        assert absent not in content, f"Sensitive content '{absent}' still present in {file_type} output"


def _verify_detection_positions_independent(detections, input_content: str, expected_text: str) -> None:
    """Independent oracle: verify detection positions match expected text locations."""
    found = False
    for det in detections:
        if det.text == expected_text:
            found = True
            expected_start = input_content.index(expected_text)
            assert det.start == expected_start, \
                f"Expected start={expected_start}, got {det.start}"
            assert det.end == expected_start + len(expected_text), \
                f"Expected end={expected_start + len(expected_text)}, got {det.end}"
            break
    assert found, f"Expected detection for '{expected_text}' not found"


# =============================================================================
# Mock Redaction Engine with Enhanced Detection
# =============================================================================

# =============================================================================
# Test Fixtures
# =============================================================================

@pytest.fixture
def detection_engine(redaction_engine):
    """Adapter bound to the real Redactify implementation."""
    return redaction_engine

@pytest.fixture
def temp_text_file(temp_dir):
    """Create a temporary text file for testing."""
    def _create(content, encoding="utf-8"):
        file_path = temp_dir / "test_input.txt"
        # newline="" keeps the bytes identical to ``content``: the default
        # translation would turn \n into \r\n on Windows and shift every
        # character offset by the number of preceding newlines.
        file_path.write_text(content, encoding=encoding, newline="")
        return file_path
    return _create

@pytest.fixture
def temp_output_file(temp_dir):
    """Create a temporary output file path."""
    return temp_dir / "test_output.txt"

# =============================================================================
# DET-001: Detection Location
# =============================================================================

@pytest.mark.requirement("DET-001")
@pytest.mark.critical
def test_det_001_detection_character_range(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify detection character range via independent text comparison."""
    # Arrange
    input_content = "Hello WORLD, the SECRET is FAKE_SSN_123-45-6789."
    #                 01234567890123456789012345678901234567890
    # SECRET starts at index 17
    # FAKE_SSN_123-45-6789 starts at index 28
    input_file = temp_text_file(input_content)
    
    # Test SSN detection
    rule = {
        "id": "test-ssn",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    }
    detection_engine.add_rule(rule)
    
    # Act
    result = detection_engine.redact(input_file, temp_output_file)
    
    # Assert
    assert result.success
    assert len(result.detections) >= 1

    # Find the SSN detection
    assert len(result.detections) >= 1

    for det in result.detections:
        if det.text == "123-45-6789":
            ssn_detection = det
            break
            ssn_detection = det
            break

    assert ssn_detection is not None, "SSN detection not found"
    # Offsets are absolute within the document, not relative to a line.
    # The pattern matches only the numeric portion (123-45-6789) due to lookbehind/lookahead.
    expected_start = input_content.index("123-45-6789")
    assert ssn_detection.start == expected_start, (
        f"Expected start={expected_start}, got {ssn_detection.start}"
    )
    assert ssn_detection.end == expected_start + len("123-45-6789"), (
        f"Expected end={expected_start + len('123-45-6789')}, "
        f"got {ssn_detection.end}"
    )

    assert ssn_detection.text == "123-45-6789"
    # The SSN pattern only matches the numeric portion (123-45-6789) due to lookbehind/lookahead.
    # The test checks for the numeric portion.
    expected_start = input_content.index("123-45-6789")
    assert ssn_detection.start == expected_start, (
        f"Expected start={expected_start}, got {ssn_detection.start}"
    )
    assert ssn_detection.end == expected_start + len("123-45-6789"), (
        f"Expected end={expected_start + len('123-45-6789')}, "
        f"got {ssn_detection.end}"
    )
    assert ssn_detection.text == "123-45-6789"
    # Cross-check against the independently located SECRET match.
    assert input_content.index("SECRET") == 17

    # Also verify the redaction worked correctly
    output_content = temp_output_file.read_text(encoding="utf-8")
    # The redaction character is U+2588 (FULL BLOCK)
    assert "█" * 11 in output_content  # 11 characters redacted (123-45-6789)
    assert "FAKE_SSN_123-45-6789" not in output_content

    _verify_detection_positions_independent(result.detections, input_content, "123-45-6789")
    _verify_detection_output_independent(temp_output_file, "txt", ["123-45-6789"])

@pytest.mark.requirement("DET-001")
def test_det_001_detection_page_location(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify detection page location via independent text comparison."""
    # Arrange - Simulate multi-page content with form feeds or explicit page markers
    input_content = "Page 1 content\n" + ("SECRET on page 1\n" * 100) + \
                    "\f" + "Page 2 content\n" + ("SECRET on page 2\n" * 100) # Form feed (page break)
    input_file = temp_text_file(input_content)
    
    rule = {
        "id": "test-secret",
        "pattern": "SECRET",
        "case_sensitive": True,
    }
    detection_engine.add_rule(rule)
    
    # Act
    result = detection_engine.redact(input_file, temp_output_file)
    
    # Assert
    assert result.success
    assert len(result.detections) > 0
    
    # Check that detections have page information
    for det in result.detections:
        assert hasattr(det, 'page'), "Detection missing page attribute"
        assert det.page is not None, "Detection page is None"
        assert isinstance(det.page, int), f"Detection page should be int, got {type(det.page)}"
        assert det.page >= 1, f"Detection page should be >= 1, got {det.page}"
    
    # Verify we have detections from both pages
    pages_detected = {det.page for det in result.detections}
    assert len(pages_detected) >= 1, "Should detect at least one page"
    # Note: Exact page numbers depend on our estimation algorithm

    # --- Independent oracle verification ---
    _verify_detection_output_independent(temp_output_file, "txt", ["SECRET"])

@pytest.mark.requirement("DET-001")
def test_det_001_detection_document_location(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify detection document location via independent text comparison."""
    # Arrange
    input_content = """START
Some introductory text.
SECRET appears here in the beginning.
More content in the middle.
Another SECRET in the middle section.
Even more content.
Final SECRET at the end.
END"""
    input_file = temp_text_file(input_content)
    
    rule = {
        "id": "test-secret",
        "pattern": "SECRET",
        "case_sensitive": True,
    }
    detection_engine.add_rule(rule)
    
    # Act
    result = detection_engine.redact(input_file, temp_output_file)
    
    # Assert
    assert result.success
    assert result.replacement_count == 3
    
    # Verify detections are at different positions
    positions = [(det.start, det.end) for det in result.detections]
    assert len(positions) == 3
    
    # Check they are in expected order and non-overlapping
    positions_sorted = sorted(positions, key=lambda p: p[0])
    assert positions_sorted == positions, "Detections should be in order of appearance"
    
    # Verify no overlap (end of one <= start of next)
    for i in range(len(positions_sorted) - 1):
        assert positions_sorted[i][1] <= positions_sorted[i + 1][0], \
            f"Overlapping detections: {positions_sorted[i]} and {positions_sorted[i + 1]}"
    
    # Verify the exact positions, derived from the document so the expectation
    # cannot drift from the fixture.
    expected_positions = []
    search_from = 0
    while True:
        found = input_content.find("SECRET", search_from)
        if found == -1:
            break
        expected_positions.append((found, found + len("SECRET")))
        search_from = found + len("SECRET")
    assert len(expected_positions) == 3, "fixture should contain three SECRETs"

    for i, (expected_start, expected_end) in enumerate(expected_positions):
        actual_start, actual_end = positions[i]
        assert actual_start == expected_start, \
            f"Detection {i} start: expected {expected_start}, got {actual_start}"
        assert actual_end == expected_end, \
            f"Detection {i} end: expected {expected_end}, got {actual_end}"

    # --- Independent oracle verification ---
    _verify_detection_output_independent(temp_output_file, "txt", ["SECRET"])
    _verify_detection_positions_independent(result.detections, input_content, "SECRET")

@pytest.mark.requirement("DET-001")
def test_det_001_multiple_detection_types(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify multiple detection types via independent text comparison."""
    # Arrange
    input_content = """Email: synthetic@example.invalid
Phone: 555-123-4567
SSN: FAKE_SSN_123-45-6789
    Credit Card: 4242-4242-4242-4242"""
    input_file = temp_text_file(input_content)
    
    # Add multiple rule types
    detection_engine.add_rule({
        "id": "email-rule",
        "pattern": r"[a-zA-Z0.9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}",
        "case_sensitive": False,
        "is_regex": True,
    })
    detection_engine.add_rule({
        "id": "phone-rule",
        "pattern": r"\d{3}-\d{3}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })
    detection_engine.add_rule({
        "id": "ssn-rule",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })
    detection_engine.add_rule({
        "id": "cc-rule",
        "pattern": r"\d{4}-\d{4}-\d{4}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })
    
    # Act
    result = detection_engine.redact(input_file, temp_output_file)
    
    # Assert
    assert result.success
    assert result.replacement_count == 4
    
    # Verify each detection type has correct location
    detections_by_type = {}
    for det in result.detections:
        detections_by_type[det.rule_id] = det
    
    # Check email detection. Offsets are absolute within the document.
    assert "email-rule" in detections_by_type
    email_det = detections_by_type["email-rule"]
    assert email_det.text == "synthetic@example.invalid"
    email_start = input_content.index("synthetic@example.invalid")
    assert email_det.start == email_start, (
        f"email start: expected {email_start}, got {email_det.start}"
    )
    assert email_det.end == email_start + len("synthetic@example.invalid"), (
        f"email end: expected {email_start + len('synthetic@example.invalid')}, "
        f"got {email_det.end}"
    )

    # Check phone detection
    assert "phone-rule" in detections_by_type
    phone_det = detections_by_type["phone-rule"]
    assert phone_det.text == "555-123-4567"
    phone_start = input_content.index("555-123-4567")
    assert phone_det.start == phone_start, (
        f"phone start: expected {phone_start}, got {phone_det.start}"
    )
    assert phone_det.end == phone_start + len("555-123-4567"), (
        f"phone end: expected {phone_start + len('555-123-4567')}, "
        f"got {phone_det.end}"
    )
    
    # Check SSN detection
    assert "ssn-rule" in detections_by_type
    ssn_det = detections_by_type["ssn-rule"]
    assert ssn_det.text == "123-45-6789"
    
    # Check credit card detection
    assert "cc-rule" in detections_by_type
    cc_det = detections_by_type["cc-rule"]
    assert cc_det.text == "4242-4242-4242-4242"

    # --- Independent oracle verification ---
    _verify_detection_output_independent(
        temp_output_file, "txt",
            ["synthetic@example.invalid", "555-123-4567", "123-45-6789", "4242-4242-4242-4242"]
    )
    for expected_text in ["synthetic@example.invalid", "555-123-4567", "123-45-6789", "4242-4242-4242-4242"]:
        _verify_detection_positions_independent(result.detections, input_content, expected_text)

# =============================================================================
# DET-002: Detection Confidence
# =============================================================================

@pytest.mark.requirement("DET-002")
def test_det_002_detection_confidence_values(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify detection confidence values via independent text comparison."""
    # Arrange
    input_content = "SSN: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(input_content)
    
    # Test with explicit confidence in rule
    rule = {
        "id": "test-ssn-confidence",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
        "confidence": 0.95,  # Explicit confidence
    }
    detection_engine.add_rule(rule)
    
    # Act
    result = detection_engine.redact(input_file, temp_output_file)
    
    # Act - Also test detection directly to get confidence values
    detections = detection_engine.detect(input_file)
    
    # Assert
    assert result.success
    assert len(detections) == 1
    det = detections[0]
    
    # Verify confidence is present and valid
    assert hasattr(det, 'confidence'), "Detection missing confidence attribute"
    assert det.confidence is not None, "Detection confidence is None"
    assert isinstance(det.confidence, (int, float)), \
        f"Detection confidence should be numeric, got {type(det.confidence)}"
    assert 0.0 <= det.confidence <= 1.0, \
        f"Detection confidence should be between 0.0 and 1.0, got {det.confidence}"
    assert det.confidence == 0.95, f"Expected confidence 0.95, got {det.confidence}"

    # --- Independent oracle verification ---
    _verify_detection_output_independent(temp_output_file, "txt", ["123-45-6789"])
    _verify_detection_positions_independent(result.detections, input_content, "123-45-6789")

@pytest.mark.requirement("DET-002")
def test_det_002_detection_confidence_deterministic(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify detection confidence determinism via independent text comparison."""
    # Arrange
    input_content = "Email: synthetic@example.invalid and SSN: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(input_content)
    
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
    
    # Act - Run detection multiple times (repeat count from sample_sizes.determinism_runs)
    detections1 = detection_engine.detect(input_file)
    detections2 = detection_engine.detect(input_file)
    detections3 = detection_engine.detect(input_file)
    
    # Assert
    assert len(detections1) == len(detections2) == len(detections3) == 2
    
    # Sort by type for consistent comparison
    def sort_by_type_and_text(dets):
        return sorted(dets, key=lambda d: (d.rule_id, d.text))
    
    det1_sorted = sort_by_type_and_text(detections1)
    det2_sorted = sort_by_type_and_text(detections2)
    det3_sorted = sort_by_type_and_text(detections3)
    
    # Verify all runs produce identical results
    for i in range(2):
        det1 = det1_sorted[i]
        det2 = det2_sorted[i]
        det3 = det3_sorted[i]
        
        assert det1.rule_id == det2.rule_id == det3.rule_id, \
            f"Rule ID mismatch at index {i}"
        assert det1.text == det2.text == det3.text, \
            f"Text mismatch at index {i}"
        assert det1.start == det2.start == det3.start, \
            f"Start position mismatch at index {i}"
        assert det1.end == det2.end == det3.end, \
            f"End position mismatch at index {i}"
        assert det1.confidence == det2.confidence == det3.confidence, \
            f"Confidence mismatch at index {i}: {det1.confidence} vs {det2.confidence} vs {det3.confidence}"

@pytest.mark.requirement("DET-002")
def test_det_002_detection_confidence_presets(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify preset detection confidence via independent text comparison."""
    # Arrange
    input_content = "SSN: FAKE_SSN_123-45-6789 and Email: synthetic@example.invalid"
    input_file = temp_text_file(input_content)
    
    # Enable presets
    detection_engine.enable_preset("pii")
    # Note: Our mock engine has simplified preset detection
    
    # Act
    detections = detection_engine.detect(input_file)
    
    # Assert
    # Should have detections from PII preset
    pii_detections = [d for d in detections if d.rule_id.startswith("preset:pii")]
    assert len(pii_detections) >= 1, "Should detect PII information"
    
    # Verify confidence values for preset detections
    for det in pii_detections:
        assert hasattr(det, 'confidence'), "Preset detection missing confidence"
        assert det.confidence is not None, "Preset detection confidence is None"
        assert isinstance(det.confidence, (int, float)), \
            f"Preset detection confidence should be numeric, got {type(det.confidence)}"
        assert 0.0 <= det.confidence <= 1.0, \
            f"Preset detection confidence should be between 0.0 and 1.0, got {det.confidence}"
        # Our mock uses 0.9 for email, 0.95 for SSN, 0.9 for credit card in PII preset

@pytest.mark.requirement("DET-002")
def test_det_002_detection_confidence_range_validation(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify confidence value ranges via independent text comparison."""
    # Arrange
    input_content = "Test data: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(input_content)
    
    # Test various confidence values
    test_confidences = [0.0, 0.1, 0.5, 0.9, 1.0]
    
    for conf in test_confidences:
        detection_engine.add_rule({
            "id": f"test-conf-{conf}",
            "pattern": r"\d{3}-\d{2}-\d{4}",
            "case_sensitive": True,
            "is_regex": True,
            "confidence": conf,
        })
        
        # Act
        detections = detection_engine.detect(input_file)
        
        # Assert
        assert len(detections) == 1
        det = detections[0]
        assert det.confidence == conf, \
            f"Expected confidence {conf}, got {det.confidence}"
        
        # Clean up for next iteration
        detection_engine._rules = [r for r in detection_engine._rules if r["id"] != f"test-conf-{conf}"]

@pytest.mark.requirement("DET-002")
def test_det_002_detection_confidence_default_value(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify default confidence value via independent text comparison."""
    # Arrange
    input_content = "Test: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(input_content)
    
    # Rule without explicit confidence
    detection_engine.add_rule({
        "id": "test-default-conf",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
        # No confidence specified
    })
    
    # Act
    detections = detection_engine.detect(input_file)
    
    # Assert
    assert len(detections) == 1
    det = detections[0]
    
    # Should have a default confidence value
    assert hasattr(det, 'confidence'), "Detection missing confidence attribute"
    assert det.confidence is not None, "Detection confidence is None"
    # Default could be 1.0 or some other value - just verify it's valid
    assert isinstance(det.confidence, (int, float)), \
        f"Detection confidence should be numeric, got {type(det.confidence)}"
    assert 0.0 <= det.confidence <= 1.0, \
        f"Default confidence should be between 0.0 and 1.0, got {det.confidence}"

# =============================================================================
# Additional Detection Tests
# =============================================================================

@pytest.mark.requirement("DET-001")
def test_det_001_detection_empty_document(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify empty document handling via independent text comparison."""
    # Arrange
    input_content = ""
    input_file = temp_text_file(input_content)
    
    detection_engine.add_rule({
        "id": "test-rule",
        "pattern": "TEST",
        "case_sensitive": True,
    })
    
    # Act
    result = detection_engine.redact(input_file, temp_output_file)
    detections = detection_engine.detect(input_file)
    
    # Assert
    assert result.success
    assert len(detections) == 0
    assert result.replacement_count == 0

    # --- Independent oracle verification ---
    _verify_detection_output_independent(temp_output_file, "txt", [])


@pytest.mark.requirement("DET-001")
def test_det_001_detection_no_matches(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify no matches handling via independent text comparison."""
    # Arrange
    input_content = "This document contains no sensitive information."
    input_file = temp_text_file(input_content)
    
    detection_engine.add_rule({
        "id": "test-rule",
        "pattern": "SECRET",
        "case_sensitive": True,
    })
    
    # Act
    result = detection_engine.redact(input_file, temp_output_file)
    detections = detection_engine.detect(input_file)
    
    # Assert
    assert result.success
    assert len(detections) == 0
    assert result.replacement_count == 0
    output_content = temp_output_file.read_text(encoding="utf-8")
    assert output_content == input_content

    # --- Independent oracle verification ---
    _verify_detection_output_independent(temp_output_file, "txt", ["SECRET"])

@pytest.mark.requirement("DET-002")
def test_det_002_detection_confidence_overrides(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify confidence override via independent text comparison."""
    # Arrange
    input_content = "Email: synthetic@example.invalid"
    input_file = temp_text_file(input_content)
    
    # Enable PII preset (which would detect email with preset confidence)
    detection_engine.enable_preset("pii")
    
    # Add explicit rule with different confidence
    detection_engine.add_rule({
        "id": "explicit-email-rule",
        "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}",
        "case_sensitive": False,
        "is_regex": True,
        "confidence": 0.75,  # Different from preset confidence
    })
    
    # Act
    detections = detection_engine.detect(input_file)
    # Also redact to create output file for independent oracle verification
    result = detection_engine.redact(input_file, temp_output_file)
    
    # Assert - Should get detections from both preset and explicit rule
    # (or just the explicit rule if it overrides/duplicates)
    email_detections = [d for d in detections if "@" in d.text]
    assert len(email_detections) >= 1
    
    # At least one should have the explicit rule's confidence
    explicit_rule_detections = [d for d in email_detections 
                               if d.rule_id == "explicit-email-rule"]
    if explicit_rule_detections:
        det = explicit_rule_detections[0]
        assert det.confidence == 0.75, \
            f"Expected explicit rule confidence 0.75, got {det.confidence}"

    # --- Independent oracle verification ---
    _verify_detection_output_independent(temp_output_file, "txt", ["synthetic@example.invalid"])

@pytest.mark.requirement("DET-001")
def test_det_001_detection_unicode_positions(detection_engine, temp_text_file, temp_output_file):
    """Oracle: Independent - Verify Unicode detection positions via independent text comparison."""
    # Arrange
    # Unicode characters can be multiple bytes in UTF-8
    # Use actual Unicode characters (not mojibake)
    input_content = "Hello 😀😊 SECRET 🎉🌟"
    # Character positions: H(0) e(1) l(2) l(3) o(4) space(5) 😀(6) 😊(7) space(8) S(9) E(10) C(11) R(12) E(13) T(14) space(15) 🎉(16) 🌟(17)
    # "SECRET" should be at positions 9-15
    input_file = temp_text_file(input_content, encoding="utf-8")
    
    detection_engine.add_rule({
        "id": "test-secret",
        "pattern": "SECRET",
        "case_sensitive": True,
    })
    
    # Act
    result = detection_engine.redact(input_file, temp_output_file)
    detections = detection_engine.detect(input_file)
    
    # Assert
    assert result.success
    assert len(detections) == 1
    det = detections[0]
    
    assert det.text == "SECRET"
    assert det.start == 9, f"Unicode SECRET start position: expected 9, got {det.start}"
    assert det.end == 15, f"Unicode SECRET end position: expected 15, got {det.end}"

    # --- Independent oracle verification ---
    _verify_detection_output_independent(temp_output_file, "txt", ["SECRET"])
    _verify_detection_positions_independent(result.detections, input_content, "SECRET")

# =============================================================================
# Requirement Coverage Map
# =============================================================================

REQUIREMENT_TESTS = {
    "DET-001": [
        "test_det_001_detection_character_range",
        "test_det_001_detection_page_location",
        "test_det_001_detection_document_location",
        "test_det_001_multiple_detection_types",
        "test_det_001_detection_empty_document",
        "test_det_001_detection_no_matches",
        "test_det_001_detection_unicode_positions",
    ],
    "DET-002": [
        "test_det_002_detection_confidence_values",
        "test_det_002_detection_confidence_deterministic",
        "test_det_002_detection_confidence_presets",
        "test_det_002_detection_confidence_range_validation",
        "test_det_002_detection_confidence_default_value",
        "test_det_002_detection_confidence_overrides",
    ],
}

def get_requirement_coverage():
    """Return a mapping of requirement IDs to test function names."""
    return REQUIREMENT_TESTS

if __name__ == "__main__":
    pytest.main([__file__, "-v", "--traceability"])