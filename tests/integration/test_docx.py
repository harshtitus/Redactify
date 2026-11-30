"""
Integration tests for DOCX Processing (DOCX-001 through DOCX-002).

These tests verify DOCX redaction functionality as specified
in REDACTIFY_TEST_REQUIREMENTS.md sections 62-63.

Requirement IDs covered:
- DOCX Tests (62)
- DOCX-001: XML Residual Search (CRITICAL)
- DOCX-002: Additional DOCX verification
"""

import pytest
import zipfile

from docx import Document
from tests.conftest import DocumentFactory


pytestmark = [pytest.mark.integration]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning



# =============================================================================
# Mock Redaction Engine with DOCX Support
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
# DOCX Tests (62, 63)
# =============================================================================

@pytest.mark.requirement("DOCX")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_docx_various_locations(structured_engine, temp_dir, temp_output_file):
    """DOCX Tests — Sensitive content in various locations."""
    input_file = temp_dir / "test.docx"

    doc_factory = DocumentFactory()
    doc_factory.create_docx_file(input_file, """Paragraph 1: SSN FAKE_SSN_123-45-6789
Paragraph 2: Email synthetic@example.invalid
Table cell: API Key TEST_SECRET_ALPHA
Header: Secret in header
Footer: Secret in footer""")

    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    structured_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "test_secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    output = temp_output_file.with_suffix(".docx")
    result = structured_engine.redact(input_file, output)

    assert result.success
    assert output.exists()

    # Verify output is valid DOCX using python-docx (independent parser)
    doc = Document(str(output))
    full_text = "\n".join([p.text for p in doc.paragraphs])

    assert "FAKE_SSN_123-45-6789" not in full_text
    assert "synthetic@example.invalid" not in full_text
    assert "TEST_SECRET_ALPHA" not in full_text


@pytest.mark.requirement("DOCX-001")
@pytest.mark.integration
@pytest.mark.critical
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_docx_001_xml_residual_search(structured_engine, temp_dir, temp_output_file):
    """
    DOCX-001 — XML Residual Search (CRITICAL)
    
    A DOCX is a ZIP/XML container. After redaction:
    1. Extract the DOCX package.
    2. Search all XML content.
    3. Search for original sensitive values.
    Expected: No original sensitive values remain in supported/sanitised content.
    """
    import zipfile
    import xml.etree.ElementTree as ET

    input_file = temp_dir / "test.docx"

    doc_factory = DocumentFactory()
    doc_factory.create_docx_file(input_file, """SSN: FAKE_SSN_123-45-6789
Email: synthetic@example.invalid
API: TEST_SECRET_ALPHA""")

    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    structured_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "test_secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    output = temp_output_file.with_suffix(".docx")
    result = structured_engine.redact(input_file, output)

    assert result.success

    # CRITICAL: Extract and search XML content
    sensitive_values = ["FAKE_SSN_123-45-6789", "synthetic@example.invalid", "TEST_SECRET_ALPHA"]

    with zipfile.ZipFile(str(output), 'r') as zf:
        for name in zf.namelist():
            if name.endswith('.xml'):
                with zf.open(name) as f:
                    xml_content = f.read().decode('utf-8', errors='ignore')
                    for value in sensitive_values:
                        assert value not in xml_content, \
                            f"CRITICAL: DOCX-001 FAILED - Sensitive value '{value}' found in XML: {name}"

    # Also verify via python-docx independent parser
    from docx import Document
    doc = Document(str(output))
    full_text = "\n".join([p.text for p in doc.paragraphs])
    for value in sensitive_values:
        assert value not in full_text, f"Sensitive value '{value}' found in DOCX text via python-docx"