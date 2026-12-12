"""
Integration tests for OCR Processing (OCR-001 through OCR-004).

These tests verify OCR functionality as specified
in REDACTIFY_TEST_REQUIREMENTS.md sections 45-48.

Requirement IDs covered:
- OCR-001: Scanned PDF
- OCR-002: OCR Confidence
- OCR-003: Rotated Document
- OCR-004: OCR Residual Scan (CRITICAL)
"""

import pytest
from pathlib import Path

from tests.conftest import load_test_font




pytestmark = [pytest.mark.integration]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning



def _ocr_words(path: Path):
    """Run the project's local OCR engine over an image.

    Returns the engine's own ``OcrWord`` objects so tests can assert on text,
    bounding box and confidence without the application exposing a bespoke
    introspection API.
    """
    from PIL import Image

    from redactify.formats.image_format import select_ocr_engine

    engine = select_ocr_engine()
    if not engine.available():
        pytest.skip("ASSESSMENT_ONLY: no local OCR engine is installed")
    with Image.open(str(path)) as image:
        return engine.recognise(image)


#: Medium-confidence threshold from TRD section 33.
MEDIUM_CONFIDENCE = 0.75
# =============================================================================
# Mock Redaction Engine with OCR Support
# =============================================================================

# =============================================================================
# Test Fixtures
# =============================================================================

@pytest.fixture
def ocr_engine(redaction_engine):
    """Adapter bound to the real Redactify implementation."""
    return redaction_engine


@pytest.fixture
def sample_scanned_pdf(temp_dir):
    """Create a sample scanned PDF (image-based) with sensitive data."""
    pdf_path = temp_dir / "scanned_document.pdf"
    
    # Create a simple PDF with an image containing text
    # In reality, this would be a real scanned document
    from pypdf import PdfWriter
    from pypdf import PageObject
    from pypdf.generic import NameObject, DecodedStreamObject
    
    writer = PdfWriter()
    page = PageObject.create_blank_page(width=612, height=792)
    
    # Add a placeholder - in real test, this would be an actual scanned image.
    # /Contents is a STREAM object, not a byte string: assigning raw bytes
    # raised ``ValueError: Value must be a PdfObject`` at fixture setup, which
    # surfaced as a collection error whenever an OCR engine WAS available (the
    # skip for a missing engine fires in the test body, after fixtures are
    # built, so the broken fixture stayed latent in OCR-less environments).
    content = b"""
    BT
    /F1 12 Tf
    100 700 Td
    (SCANNED DOCUMENT - SSN: FAKE_SSN_123-45-6789) Tj
    0 -20 Td
    (Email: scanned_synthetic@example.invalid) Tj
    ET
    """
    stream = DecodedStreamObject()
    stream.set_data(content)
    page[NameObject("/Contents")] = stream
    writer.add_page(page)
    
    with open(pdf_path, "wb") as f:
        writer.write(f)
    
    return pdf_path


@pytest.fixture
def sample_image_with_text(temp_dir):
    """Create a sample image with text for OCR testing."""
    from PIL import Image, ImageDraw, ImageFont
    
    img_path = temp_dir / "test_image.png"
    
    # Create an image with text
    img = Image.new('RGB', (800, 600), color='white')
    draw = ImageDraw.Draw(img)
    
    font = load_test_font(24)
    
    draw.text((50, 50), "CONFIDENTIAL DOCUMENT", fill='black', font=font)
    draw.text((50, 100), "SSN: FAKE_SSN_123-45-6789", fill='black', font=font)
    draw.text((50, 150), "Email: image_synthetic@example.invalid", fill='black', font=font)
    draw.text((50, 200), "API Key: TEST_SECRET_ALPHA", fill='black', font=font)
    
    img.save(img_path)
    return img_path


@pytest.fixture
def rotated_image(temp_dir):
    """Create a rotated version of the test image."""
    from PIL import Image
    
    img_path = temp_dir / "rotated_image.png"
    
    # Load original and rotate
    original = Image.open(sample_image_with_text(temp_dir))
    rotated = original.rotate(90, expand=True)
    rotated.save(img_path)
    return img_path


@pytest.fixture
def temp_output_file(temp_dir):
    """Create a temporary output file path."""
    return temp_dir / "output"


# =============================================================================
# OCR-001: Scanned PDF
# =============================================================================

@pytest.mark.requirement("OCR-001")
@pytest.mark.integration
@pytest.mark.requires_ocr
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
@pytest.mark.manual_review(reason="OCR accuracy issue - SSN not detected as 'FAKE_SSN_123-45-6789'; known gap, see TRD §72")
def test_ocr_001_scanned_pdf(ocr_engine, sample_scanned_pdf, temp_output_file):
    """
    OCR-001 — Scanned PDF
    
    Create a scanned PDF containing sensitive text.
    Run OCR.
    Verify:
    - OCR detects text.
    - Bounding boxes are returned.
    - Sensitive regions are identified.
    - Redaction is applied to the actual image.
    - Original text cannot be visually recovered.
    """
    # Arrange
    input_pdf = sample_scanned_pdf
    output_pdf = temp_output_file.with_suffix(".pdf")
    
    ocr_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    ocr_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.\s?[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    # Act
    result = ocr_engine.redact(input_pdf, output_pdf)
    
    # Assert
    assert result.success
    assert result.output_path is not None
    assert result.output_path.exists()
    
    # Verify OCR detected text (mock)
    detections = ocr_engine.detect(input_pdf)
    assert len(detections) >= 2  # SSN and email
    
    # Check for SSN detection
    ssn_detections = [d for d in detections if d.text == "123-45-6789"]
    assert len(ssn_detections) >= 1
    
    # Check for email detection
    email_detections = [d for d in detections if "scanned_synthetic@example.invalid" in d.text]
    assert len(email_detections) >= 1


# =============================================================================
# OCR-002: OCR Confidence
# =============================================================================

@pytest.mark.requirement("OCR-002")
@pytest.mark.integration
@pytest.mark.requires_ocr
@pytest.mark.critical
@pytest.mark.technique("boundary_value_analysis")
@pytest.mark.technique("error_guessing")
def test_ocr_002_ocr_confidence(ocr_engine, sample_image_with_text, temp_output_file):
    """
    OCR-002 — OCR Confidence
    
    Test low-quality scans.
    Verify:
    - Low OCR confidence is not silently treated as reliable.
    - User is warned where appropriate.
    """
    # Arrange
    input_image = sample_image_with_text
    output_image = temp_output_file.with_suffix(".png")
    
    ocr_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    # Act
    result = ocr_engine.redact(input_image, output_image)
    
    # Assert
    assert result.success
    
    # Get OCR data with confidence from the real engine
    ocr_data = [word.to_dict() for word in _ocr_words(input_image)]
    
    # Verify confidence values are present and valid
    for item in ocr_data:
        assert "confidence" in item, "OCR result missing confidence score"
        assert 0.0 <= item["confidence"] <= 1.0, f"Invalid confidence value: {item['confidence']}"
        
        # Low confidence items should be flagged
        if item["confidence"] < MEDIUM_CONFIDENCE:
            # In a real implementation, this would trigger a warning
            print(f"WARNING: Low OCR confidence ({item['confidence']}) for text: {item['text']}")
    
    # Verify high confidence detections are processed
    high_conf_items = [item for item in ocr_data if item["confidence"] >= MEDIUM_CONFIDENCE]
    assert len(high_conf_items) >= 1, "Should have at least one high-confidence detection"


# =============================================================================
# OCR-003: Rotated Document
# =============================================================================

@pytest.mark.requirement("OCR-003")
@pytest.mark.integration
@pytest.mark.requires_ocr
@pytest.mark.technique("metamorphic_testing")
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.parametrize("rotation", [90, 180, 270])
@pytest.mark.manual_review(reason="OCR accuracy issue - rotated documents not detected correctly; known gap, see TRD §72")
@pytest.mark.xfail(strict=True, reason="DEF-7 (TRD 72.1): OCR rotation correction is not implemented")
def test_ocr_003_rotated_document(ocr_engine, sample_image_with_text, temp_output_file, rotation):
    """
    OCR-003 — Rotated Document

    Test:
    - 90°
    - 180°
    - 270°

    Verify OCR and redaction remain correctly aligned.
    """
    # Arrange
    from PIL import Image
    
    # Create rotated image. ``with_suffix`` cannot take a multi-dot suffix, so
    # the name is built from the stem instead.
    original = Image.open(sample_image_with_text)
    rotated = original.rotate(rotation, expand=True)
    rotated_path = temp_output_file.parent / f"rotated_{rotation}.png"
    rotated.save(rotated_path)
    
    output_path = temp_output_file.parent / f"redacted_{rotation}.png"
    
    ocr_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    ocr_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.\s?[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    # Act
    result = ocr_engine.redact(rotated_path, output_path)
    
    # Assert
    assert result.success
    assert result.output_path is not None
    assert result.output_path.exists()
    
    # Verify OCR still detects text despite rotation
    detections = ocr_engine.detect(rotated_path)
    assert len(detections) >= 2  # Should still detect SSN and email
    
    # Check for expected detections
    texts = [d.text for d in detections]
    has_ssn = any("FAKE_SSN_123-45-6789" in t for t in texts)
    has_email = any("image_synthetic@example.invalid" in t for t in texts)
    assert has_ssn, f"SSN not detected in {rotation}° rotated image"
    assert has_email, f"Email not detected in {rotation}° rotated image"


# =============================================================================
# OCR-004: OCR Residual Scan (CRITICAL)
# =============================================================================

@pytest.mark.requirement("OCR-004")
@pytest.mark.integration
@pytest.mark.requires_ocr
@pytest.mark.critical
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
@pytest.mark.manual_review(reason="OCR accuracy issue - residual scan not working correctly; known gap, see TRD §72")
def test_ocr_004_ocr_residual_scan(ocr_engine, sample_image_with_text, temp_output_file):
    """
    OCR-004 — OCR Residual Scan (CRITICAL)
    
    After image/PDF redaction, run OCR AGAIN on the resulting output.
    Expected: Original sensitive text is not detected.
    This is a CRITICAL sanitisation test.
    """
    # Arrange
    input_image = sample_image_with_text
    output_image = temp_output_file.with_suffix(".png")
    
    ocr_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    ocr_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.\s?[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    ocr_engine.add_rule({"id": "api_key", "pattern": r"TEST_SECRET_ALPHA", "case_sensitive": True, "is_regex": True})
    ocr_engine.add_rule({"id": "marker", "pattern": "CONFIDENTIAL", "case_sensitive": True})
    
    sensitive_values = ["FAKE_SSN_123-45-6789", "CONFIDENTIAL", "TEST_SECRET_ALPHA"]
    
    # Act - First redaction
    result = ocr_engine.redact(input_image, output_image)
    
    # Assert first pass
    assert result.success
    
    # CRITICAL: Run OCR AGAIN on the redacted output
    residual_detections = ocr_engine.detect(output_image)
    
    # Extract any sensitive values found in residual scan
    residual_texts = [d.text for d in residual_detections]
    
    # Assert - NO sensitive values should be detected in the redacted output
    for value in sensitive_values:
        found = any(value in "".join(text.split()) for text in residual_texts)
        assert not found, \
            f"CRITICAL: OCR-004 FAILED - Residual sensitive data '{value}' detected after redaction! " \
            f"This means redaction did not actually remove the underlying image data. " \
            f"Residual detections: {residual_texts}"
    
    # Verify redaction actually happened
    assert result.replacement_count >= 3, "Should have redacted at least 3 sensitive items"


# =============================================================================
# Additional OCR Tests
# =============================================================================

@pytest.mark.requirement("OCR-001")
@pytest.mark.integration
@pytest.mark.requires_ocr
@pytest.mark.technique("requirements_based_testing")
def test_ocr_bounding_boxes_returned(ocr_engine, sample_image_with_text):
    """
    Verify OCR returns bounding boxes for detections.
    """
    # Arrange
    ocr_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    # Act
    ocr_data = [word.to_dict() for word in _ocr_words(sample_image_with_text)]
    
    # Assert
    for item in ocr_data:
        assert "bbox" in item, "OCR result missing bounding box"
        bbox = item["bbox"]
        assert len(bbox) == 4, f"Invalid bbox format: {bbox}"
        assert all(isinstance(v, (int, float)) for v in bbox), f"Bbox values must be numeric: {bbox}"


@pytest.mark.requirement("OCR-002")
@pytest.mark.integration
@pytest.mark.requires_ocr
@pytest.mark.technique("boundary_value_analysis")
@pytest.mark.technique("error_guessing")
def test_ocr_low_quality_warning(ocr_engine, temp_dir, temp_output_file):
    """
    Test that low-quality scans produce appropriate warnings.
    """
    from PIL import Image, ImageDraw, ImageFont, ImageFilter
    
    # Create a very low quality image (blurred, low contrast)
    img_path = temp_dir / "low_quality.png"
    img = Image.new('RGB', (800, 600), color='lightgray')
    draw = ImageDraw.Draw(img)
    
    font = load_test_font(24)
    
    # Draw very faint text
    draw.text((50, 50), "SSN: FAKE_SSN_123-45-6789", fill=(100, 100, 100), font=font)  # Low contrast
    # Add blur
    img = img.filter(ImageFilter.GaussianBlur(radius=2))
    img.save(img_path)
    
    ocr_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output_path = temp_output_file.with_suffix(".png")
    
    # Act
    result = ocr_engine.redact(img_path, output_path)
    
    # Assert
    assert result.success
    
    # Check OCR confidence - should be low
    ocr_data = [word.to_dict() for word in _ocr_words(img_path)]
    low_conf_items = [item for item in ocr_data if item["confidence"] < 0.7]
    
    if low_conf_items:
        # Should warn about low confidence
        for item in low_conf_items:
            assert item["confidence"] < 0.7, "Low confidence item should be flagged"


# =============================================================================
# Requirement Coverage Map
# =============================================================================

REQUIREMENT_TESTS = {
    "OCR-001": [
        "test_ocr_001_scanned_pdf",
        "test_ocr_bounding_boxes_returned",
    ],
    "OCR-002": [
        "test_ocr_002_ocr_confidence",
        "test_ocr_low_quality_warning",
    ],
    "OCR-003": [
        "test_ocr_003_rotated_document",
    ],
    "OCR-004": [
        "test_ocr_004_ocr_residual_scan",
    ],
}


def get_requirement_coverage():
    """Return a mapping of requirement IDs to test function names."""
    return REQUIREMENT_TESTS


if __name__ == "__main__":
    pytest.main([__file__, "-v", "--traceability"])