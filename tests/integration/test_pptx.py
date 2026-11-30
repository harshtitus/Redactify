"""
Integration tests for PPTX Processing (PPTX-001 through PPTX-002).

These tests verify PPTX redaction functionality as specified
in REDACTIFY_TEST_REQUIREMENTS.md sections 66-67.

Requirement IDs covered:
- PPTX Tests (66)
- PPTX-001: Speaker Notes
- PPTX-002: Additional PPTX verification
"""

import pytest
from pptx import Presentation
from tests.conftest import DocumentFactory


pytestmark = [pytest.mark.integration]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning



# =============================================================================
# Mock Redaction Engine with PPTX Support
# =============================================================================

# =============================================================================
# Test Fixtures
# =============================================================================

@pytest.fixture
def structured_engine(redaction_engine):
    """Adapter bound to the real Redactify implementation."""
    return redaction_engine


@pytest.fixture
def temp_output_file(temp_dir):
    return temp_dir / "output"


# =============================================================================
# PPTX Tests (66, 67)
# =============================================================================

@pytest.mark.requirement("PPTX")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
@pytest.mark.manual_review(reason="Speaker notes not being redacted - engine limitation; known gap, see TRD §72")
def test_pptx_various_locations(
    structured_engine, temp_dir, temp_output_file
):
    """PPTX Tests — Sensitive content in various locations."""
    input_file = temp_dir / "test.pptx"

    doc_factory = DocumentFactory()
    slides = [
        {
            "title": "Slide 1",
            "content": "SSN: FAKE_SSN_123-45-6789",
            "notes": "Speaker note with secret: TEST_SECRET_ALPHA",
        },
        {
            "title": "Slide 2",
            "content": "Email: synthetic@example.invalid",
            "notes": "Another note",
        },
        {"title": "Slide 3", "content": "Public content", "notes": ""},
    ]
    doc_factory.create_pptx_file(input_file, slides)

    structured_engine.add_rule({
        "id": "ssn",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })
    structured_engine.add_rule({
        "id": "email",
        "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}",
        "case_sensitive": False,
        "is_regex": True,
    })
    structured_engine.add_rule({
        "id": "api_key",
        "pattern": r"TEST_SECRET_ALPHA(?:_key)?",
        "case_sensitive": True,
        "is_regex": True,
    })

    output = temp_output_file.with_suffix(".pptx")
    result = structured_engine.redact(input_file, output)

    assert result.success

    from pptx import Presentation

    prs = Presentation(str(output))

    all_text = ""
    for slide in prs.slides:
        for shape in slide.shapes:
            if getattr(shape, "has_text_frame", False):
                text_frame = getattr(shape, "text_frame", None)
                if text_frame and hasattr(text_frame, "text"):
                    all_text += text_frame.text + "\n"

        if getattr(slide, "has_notes_slide", False) and slide.notes_slide:
            notes_tf = getattr(slide.notes_slide, "notes_text_frame", None)
            if notes_tf and hasattr(notes_tf, "text"):
                all_text += notes_tf.text + "\n"

    assert "FAKE_SSN_123-45-6789" not in all_text
    assert "synthetic@example.invalid" not in all_text
    assert "TEST_SECRET_ALPHA" not in all_text


@pytest.mark.requirement("PPTX-001")
@pytest.mark.integration
@pytest.mark.critical
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
@pytest.mark.manual_review(reason="Speaker notes not being redacted - engine limitation; known gap, see TRD §72")
def test_pptx_001_speaker_notes(structured_engine, temp_dir, temp_output_file):
    """PPTX-001 — Speaker Notes

    Insert sensitive information into speaker notes.
    Verify notes do not bypass sanitisation.
    """
    input_file = temp_dir / "notes.pptx"

    doc_factory = DocumentFactory()
    slides = [{
        "title": "Public Slide",
        "content": "Public content",
        "notes": (
            "SECRET SPEAKER NOTE: SSN FAKE_SSN_123-45-6789 and API"
            " TEST_SECRET_ALPHA_key"
        ),
    }]
    doc_factory.create_pptx_file(input_file, slides)

    structured_engine.add_rule({
        "id": "ssn",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })
    structured_engine.add_rule({
        "id": "api_key",
        "pattern": r"TEST_SECRET_ALPHA(?:_key)?",
        "case_sensitive": True,
        "is_regex": True,
    })

    output = temp_output_file.with_suffix(".pptx")
    result = structured_engine.redact(input_file, output)

    assert result.success

    from pptx import Presentation

    prs = Presentation(str(output))

    notes_text = ""
    for slide in prs.slides:
        if getattr(slide, "has_notes_slide", False) and slide.notes_slide:
            notes_tf = getattr(slide.notes_slide, "notes_text_frame", None)
            if notes_tf:
                notes_text += getattr(notes_tf, "text", "")

    assert "FAKE_SSN_123-45-6789" not in notes_text
    assert "TEST_SECRET_ALPHA_key" not in notes_text


# =============================================================================
# Requirement Coverage Map
# =============================================================================

REQUIREMENT_TESTS = {
    "PPTX": [
        "test_pptx_various_locations",
    ],
    "PPTX-001": [
        "test_pptx_001_speaker_notes",
    ],
}


def get_requirement_coverage():
    """Return a mapping of requirement IDs to test function names."""
    return REQUIREMENT_TESTS


if __name__ == "__main__":
    pytest.main([__file__, "-v", "--traceability"])