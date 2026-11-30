"""
Consolidated unit tests for POLYGLOT (req 141)

Requirement: POLYGLOT — File type detection must not rely on the extension.
Test files that contain characteristics of multiple formats.

Source: REDACTIFY_TEST_REQUIREMENTS.json
Test Design Technique: Decision Table Testing (format × embedded payload)
Oracle: Independent - verifies output via independent text comparison
Technique: equivalence_partitioning
Test Level: Unit
"""
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

import io
import zipfile
import pytest

from tests.conftest import (
    assert_output_well_formed,
    detect_signature_format,
)

pytestmark = [pytest.mark.unit, pytest.mark.requirement("POLYGLOT")]


def test_polyglot_pdf_with_trailing_zip_payload(validation_engine, minimal_pdf_bytes, malformed_file, temp_dir):
    """
    POLYGLOT (req 141) - A file that is a PDF followed by a ZIP archive must be
    detected by its leading signature, and the trailing payload must not be
    silently ignored and left in the output.
    """
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("hidden.txt", "TEST_SECRET_ALPHA")
    polyglot_bytes = minimal_pdf_bytes + buffer.getvalue()

    path = malformed_file("polyglot.pdf", polyglot_bytes)
    assert detect_signature_format(path) == "pdf"
    output = temp_dir / "polyglot_out.pdf"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(path, output)

    assert result.success, f"Polyglot PDF processing failed: {result.error}"
    assert_output_well_formed(output, "pdf")

    output_bytes = output.read_bytes()
    assert b"PK\x03\x04" not in output_bytes[8:], (
        "The sanitised PDF still contains an embedded ZIP payload; hidden "
        "content was not removed"
    )
    assert b"TEST_SECRET_ALPHA" not in output_bytes, (
        "The sanitised PDF still contains the sensitive value in its trailing "
        "payload"
    )


def test_polyglot_zip_containing_ooxml_lookalike(validation_engine, malformed_file, temp_dir):
    """
    POLYGLOT (req 141) - A ZIP that claims to be DOCX but lacks the OOXML
    ``[Content_Types].xml`` part must not be processed as a DOCX.
    """
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        archive.writestr("word/document.xml", "<w:document/>")
    # Deliberately omit [Content_Types].xml
    path = malformed_file("lookalike.docx", buffer.getvalue())
    output = temp_dir / "lookalike_out.docx"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    try:
        result = validation_engine.redact(path, output)
    except (ValueError, AssertionError, OSError) as exc:
        detail = str(exc).lower()
        assert any(kw in detail for kw in ("docx", "content_types", "zip", "archive", "unsupported", "format"))
    else:
        assert not result.success, "OOXML lookalike was accepted as a valid DOCX"
        detail = (result.error or "").lower()
    assert any(kw in detail for kw in ("docx", "content_types", "zip", "archive", "unsupported", "format"))


def test_polyglot_extension_and_signature_agree_for_valid_input(validation_engine, minimal_png_bytes, malformed_file, temp_dir):
    """
    POLYGLOT (req 141) - Control case: a genuine PNG named .png must be accepted.
    """
    path = malformed_file("genuine.png", minimal_png_bytes)
    assert detect_signature_format(path) == "png"
    output = temp_dir / "genuine_out.png"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(path, output)

    assert result.success, f"A genuine PNG was rejected: {result.error}"
    assert_output_well_formed(output, "png")