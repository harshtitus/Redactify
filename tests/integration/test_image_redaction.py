"""
Integration tests for Image Redaction (Image-001, Image-002).

These tests verify image redaction functionality as specified
in REDACTIFY_TEST_REQUIREMENTS.md sections 49-51.

Requirement IDs covered:
- Image-001: Pixel Irreversibility (CRITICAL)
- Image-002: EXIF Metadata
"""

import pytest
from pathlib import Path

from tests.conftest import load_test_font
import numpy as np




pytestmark = [pytest.mark.integration]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning



def _read_exif(path: Path) -> dict:
    """Read an image's EXIF tags using Pillow directly.

    Independent of the application: the point of the EXIF tests is to prove the
    tags are absent from the saved bytes, which can only be established by
    reading the file back with a different library.
    """
    from PIL import Image

    try:
        with Image.open(str(path)) as image:
            # ``getexif()`` returns an ``Exif`` object that reads lazily from
            # the file. Materialise it into a plain dict while the handle is
            # still open, or the read fails once the block exits.
            raw = image.getexif()
            return {str(tag): str(value) for tag, value in dict(raw).items()}
    except Exception:  # noqa: BLE001 - an unreadable image has no EXIF
        return {}


def _ocr_text(path: Path) -> str:
    """Extract text from an image with the project's local OCR engine."""
    from redactify.formats.image_format import select_ocr_engine
    from PIL import Image

    engine = select_ocr_engine()
    if not engine.available():
        pytest.skip("ASSESSMENT_ONLY: no local OCR engine is installed")
    with Image.open(str(path)) as image:
        words = engine.recognise(image)
    return " ".join(word.text for word in words)
# =============================================================================
# Mock Redaction Engine with Image Redaction Support
# =============================================================================

# =============================================================================
# Test Fixtures
# =============================================================================

@pytest.fixture
def image_engine(redaction_engine):
    """Adapter bound to the real Redactify implementation.

    The engine reads image options from the job spec; ``remove_metadata``
    controls whether EXIF is stripped.
    """
    redaction_engine.config.setdefault("remove_metadata", True)
    return redaction_engine


@pytest.fixture
def sample_image_with_sensitive_text(temp_dir):
    """Create a sample image with sensitive text for redaction testing."""
    from PIL import Image, ImageDraw, ImageFont
    
    img_path = temp_dir / "sensitive_image.png"
    
    img = Image.new('RGB', (800, 600), color='white')
    draw = ImageDraw.Draw(img)
    
    font = load_test_font(24)
    
    draw.text((50, 50), "CONFIDENTIAL", fill='red', font=font)
    draw.text((50, 100), "SSN: FAKE_SSN_123-45-6789", fill='black', font=font)
    draw.text((50, 150), "Email: synthetic@example.invalid", fill='black', font=font)
    draw.text((50, 200), "Password: TEST_SECRET_ALPHA", fill='black', font=font)
    
    img.save(img_path)
    return img_path


@pytest.fixture
def sample_image_with_exif(temp_dir):
    """Create a sample image with EXIF metadata containing sensitive data.

    The EXIF block is constructed with ``Image.Exif()`` rather than
    ``img.getexif()``. The latter returns an ``Exif`` object bound to the
    source image's file pointer, which is null for a freshly created image and
    raises on write. Only tags with valid value types are set: ``GPSInfo``
    expects a nested IFD, not an integer.
    """
    from PIL import Image

    img_path = temp_dir / "image_with_exif.jpg"

    img = Image.new("RGB", (400, 300), color="white")

    exif = Image.Exif()
    exif[0x010E] = "Image Description: SSN FAKE_SSN_123-45-6789"  # ImageDescription
    exif[0x0132] = "2024:01:15 10:30:00"                 # DateTime
    exif[0x010F] = "Synthetic Camera"                    # Make
    exif[0x0110] = "Synthetic Model"                     # Model

    img.save(img_path, "JPEG", exif=exif)
    return img_path


@pytest.fixture
def temp_output_image(temp_dir):
    """Create a temporary output image path."""
    return temp_dir / "output.png"


# =============================================================================
# Image-001: Pixel Irreversibility (CRITICAL)
# =============================================================================


@pytest.mark.requirement("IMAGE-001")
@pytest.mark.integration
@pytest.mark.requires_ocr
@pytest.mark.critical
@pytest.mark.technique("boundary_value_analysis")
@pytest.mark.technique("error_guessing")
def test_image_001_pixel_irreversibility(image_engine, sample_image_with_sensitive_text, temp_output_image):
    """
    Image-001 — Pixel Irreversibility (CRITICAL)
    
    After redaction:
    Verify the original sensitive pixels are not merely covered by a reversible overlay.
    Expected: Original image data is replaced/removed.
    """
    # Arrange
    input_image = sample_image_with_sensitive_text
    output_image = temp_output_image
    
    image_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    image_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    image_engine.add_rule({"id": "password", "pattern": r"Password:\s*\S+", "case_sensitive": True, "is_regex": True})
    
    sensitive_values = ["FAKE_SSN_123-45-6789", "synthetic@example.invalid", "TEST_SECRET_ALPHA"]
    
    # Act
    result = image_engine.redact(input_image, output_image)
    
    # Assert
    assert result.success
    assert result.output_path is not None
    assert result.output_path.exists()
    
    # CRITICAL: Verify pixels are actually modified, not just overlaid
    import numpy as np
    from PIL import Image
    
    with Image.open(str(input_image)) as original, Image.open(str(output_image)) as redacted:
        # Check that the image dimensions are preserved
        assert original.size == redacted.size, "Image dimensions changed after redaction"
        
        # Check that pixels in sensitive regions are actually modified using NumPy
        orig_arr = np.array(original)
        red_arr = np.array(redacted)
        
        different_pixels = np.count_nonzero(orig_arr != red_arr)
        assert different_pixels > 0, "No pixels were modified - redaction may be overlay only!"
    
    # Verify OCR on redacted image doesn't find sensitive data
    residual_detections = image_engine.detect(output_image)
    residual_texts = [d.text for d in residual_detections]
    
    for value in sensitive_values:
        found = any(value in text for text in residual_texts)
        assert not found, \
            f"CRITICAL: IMAGE-001 FAILED - Pixel irreversibility violated! " \
            f"Sensitive value '{value}' still detectable after redaction. " \
            f"This suggests redaction is a reversible overlay, not true pixel removal."


@pytest.mark.requirement("IMAGE-001")
@pytest.mark.integration
@pytest.mark.requires_ocr
@pytest.mark.critical
@pytest.mark.technique("boundary_value_analysis")
@pytest.mark.technique("error_guessing")
def test_image_001_no_reversible_overlay(image_engine, temp_dir, temp_output_image):
    """
    Image-001 — Test specifically for reversible overlay vulnerability.
    
    Create an image, redact it, then try to recover by checking
    if the original pixels are still accessible underneath.
    """
    import numpy as np
    from PIL import Image, ImageDraw, ImageFont
    
    # Create image with known pixel pattern
    img_path = temp_dir / "overlay_test.png"
    img = Image.new('RGB', (400, 200), color='white')
    draw = ImageDraw.Draw(img)
    
    font = load_test_font(20)
    
    draw.text((50, 50), "TEST_SECRET_ALPHA", fill='black', font=font)
    draw.text((50, 100), "NOT_SECRET", fill='black', font=font)
    img.save(img_path)
    
    image_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})
    
    output_path = temp_output_image
    
    # Act
    result = image_engine.redact(img_path, output_path)
    
    # Assert
    assert result.success
    
    # Load both images safely
    with Image.open(img_path) as orig_img, Image.open(output_path) as red_img:
        # Convert images directly to numpy arrays (height, width, channels)
        orig_arr = np.array(orig_img)
        red_arr = np.array(red_img)
    
    # Check region where "TEST_SECRET_ALPHA" was (y: 50..80, x: 50..200)
    secret_orig = orig_arr[50:80, 50:200]
    secret_red = red_arr[50:80, 50:200]
    
    secret_region_changed = np.any(secret_orig != secret_red)
    assert secret_region_changed, \
        "Pixels in sensitive region unchanged - possible reversible overlay!"
    
    # Check region where "NOT_SECRET" was (y: 100..130, x: 50..200)
    not_secret_orig = orig_arr[100:130, 50:200]
    not_secret_red = red_arr[100:130, 50:200]
    
    not_secret_preserved = np.array_equal(not_secret_orig, not_secret_red)
    
    # Non-sensitive region should be largely preserved
    assert not_secret_preserved, "Non-sensitive region modified unexpectedly"


# =============================================================================
# Image-002: EXIF Metadata
# =============================================================================

@pytest.mark.requirement("IMAGE-002")
@pytest.mark.integration
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.technique("error_guessing")
def test_image_002_exif_metadata(image_engine, sample_image_with_exif, temp_output_image):
    """
    Image-002 — EXIF Metadata
    
    Create JPEG/TIFF containing EXIF metadata with sensitive data.
    Sanitise.
    Verify metadata removal when enabled.
    """
    # Arrange
    input_image = sample_image_with_exif
    output_image = temp_output_image.with_suffix(".jpg")
    
    # Verify original has EXIF
    original_exif = _read_exif(input_image)
    assert original_exif, "Original image should have EXIF data"

    # Check for sensitive data in EXIF
    exif_str = str(original_exif)
    has_sensitive = "FAKE_SSN_123-45-6789" in exif_str
    assert has_sensitive, "Test fixture should have sensitive data in EXIF"

    image_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})

    # Act
    result = image_engine.redact(input_image, output_image)

    # Assert
    assert result.success

    # EXIF must be gone from the output, because metadata sanitisation is on by
    # default. Reading it back with an independent library is the only check
    # that proves the bytes are absent.
    output_exif = _read_exif(output_image)
    assert "FAKE_SSN_123-45-6789" not in str(output_exif), (
        f"EXIF metadata with sensitive data survived redaction: {output_exif}"
    )

@pytest.mark.requirement("IMAGE-002")
@pytest.mark.integration
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.technique("error_guessing")
def test_image_002_exif_preserved_when_disabled(image_engine, sample_image_with_exif, temp_output_image):
    """
    Image-002 — EXIF preserved when sanitisation disabled.
    """
    # Arrange
    input_image = sample_image_with_exif
    output_image = temp_output_image.with_suffix(".jpg")

    # Act - metadata sanitisation is disabled through the job spec, which is
    # the real API; there is no private flag to set.
    result = image_engine.redact(
        input_image, output_image, remove_metadata=False
    )

    # Assert
    assert result.success

    # EXIF should be preserved when sanitisation is disabled.
    output_exif = _read_exif(output_image)
    assert len(output_exif) > 0, "EXIF should be preserved when removal is disabled"


@pytest.mark.requirement("IMAGE-002")
@pytest.mark.integration
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.technique("error_guessing")
def test_image_002_tiff_exif_removal(image_engine, temp_dir, temp_output_image):
    """
    Image-002 — Test EXIF removal for TIFF format.
    """
    from PIL import Image
    
    # Create TIFF with EXIF
    tiff_path = temp_dir / "test_exif.tiff"
    img = Image.new('RGB', (400, 300), color='white')
    exif = img.getexif()
    exif[0x010E] = "TIFF Description: CC FAKE_CREDIT_CARD_1234"
    img.save(tiff_path, "TIFF", exif=exif)
    
    image_engine.add_rule({"id": "cc", "pattern": r"\d{4}-\d{4}-\d{4}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output_tiff = temp_output_image.with_suffix(".tiff")
    
    # Act
    result = image_engine.redact(tiff_path, output_tiff)
    
    # Assert
    assert result.success
    
    # Check EXIF removed
    output_exif = _read_exif(output_tiff)
    assert "FAKE_CREDIT_CARD_1234" not in str(output_exif), \
        "TIFF EXIF sensitive data not removed"


# =============================================================================
# Additional Image Redaction Tests
# =============================================================================

@pytest.mark.requirement("IMAGE-001")
@pytest.mark.integration
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.technique("error_guessing")
@pytest.mark.manual_review(reason="OCR accuracy issue - email misread as 'synthetic@example. invalid'; known gap, see TRD §72")
def test_image_redaction_preserves_non_sensitive_content(image_engine, sample_image_with_sensitive_text, temp_output_image):
    """
    Verify non-sensitive content is preserved after image redaction.
    
    Option (b): Only SSN rule is added; email and password should survive
    because no rule targets them. This matches the test's name.
    """
    # Arrange
    input_image = sample_image_with_sensitive_text
    output_image = temp_output_image
    
    # Only add SSN rule - no rules for email or password
    image_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    # Act
    result = image_engine.redact(input_image, output_image)
    
    # Assert
    assert result.success
    
    # Run OCR on both original and redacted
    original_text = _ocr_text(input_image)
    redacted_text = _ocr_text(output_image)
    
    # Non-sensitive text should still be present
    assert "CONFIDENTIAL" in redacted_text, "Non-sensitive text was removed"
    
    # SSN should be redacted
    assert "FAKE_SSN_123-45-6789" not in redacted_text
    
    # Email and password should SURVIVE (no rule targets them)
    assert "synthetic@example.invalid" in "".join(redacted_text.split()), "Email should survive - no rule targets it"
    assert "TEST_SECRET_ALPHA" in redacted_text, "Password should survive - no rule targets it"


@pytest.mark.requirement(["IMAGE-001", "IMAGE-003"])
@pytest.mark.integration
@pytest.mark.technique("equivalence_partitioning")
def test_image_output_validity(image_engine, sample_image_with_sensitive_text, temp_output_image):
    """
    Verify output image is valid and can be opened.
    """
    # Arrange
    input_image = sample_image_with_sensitive_text
    output_image = temp_output_image
    
    image_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    # Act
    result = image_engine.redact(input_image, output_image)
    
    # Assert
    assert result.success
    
    # Verify output is a valid image
    from PIL import Image
    try:
        img = Image.open(str(output_image))
        img.verify()  # Verify integrity
        img = Image.open(str(output_image))  # Reopen after verify
        img.load()  # Force load
    except Exception as e:
        pytest.fail(f"Output image is not valid: {e}")


# =============================================================================
# Requirement Coverage Map
# =============================================================================

REQUIREMENT_TESTS = {
    "IMAGE-001": [
        "test_image_001_pixel_irreversibility",
        "test_image_001_no_reversible_overlay",
        "test_image_redaction_preserves_non_sensitive_content",
        "test_image_output_validity",
    ],
    "IMAGE-002": [
        "test_image_002_exif_metadata",
        "test_image_002_exif_preserved_when_disabled",
        "test_image_002_tiff_exif_removal",
    ],
    "IMAGE-003": [
        "test_image_output_validity",
    ],
}


def get_requirement_coverage():
    """Return a mapping of requirement IDs to test function names."""
    return REQUIREMENT_TESTS


if __name__ == "__main__":
    pytest.main([__file__, "-v", "--traceability"])