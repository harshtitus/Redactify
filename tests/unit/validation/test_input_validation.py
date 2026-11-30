"""
Consolidated unit tests for INPUT_VALIDATION (req 93)

Requirement: INPUT_VALIDATION — The application must NOT trust file extensions.
A text file renamed to .pdf must be rejected. The application validates actual
file structure/signature before processing.

Source: REDACTIFY_TEST_REQUIREMENTS.json
Test Design Technique: Decision Table Testing (extension × signature combinations)
Test Level: Unit
"""
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

import io
import zipfile
from pathlib import Path

from pptx import exc
import pytest

from tests.conftest import (
EngineUnavailable,
assert_original_unchanged,
assert_signature_matches_extension,
detect_signature_format,
file_is_well_formed,
)

pytestmark = [pytest.mark.unit, pytest.mark.requirement("INPUT_VALIDATION")]


def _assert_rejected(engine, path: Path, output: Path, expect_any_of: tuple = ("signature", "format")) -> None:
    """Assert the engine refuses ``path`` with actionable error."""
    try:
        result = engine.redact(path, output)
    except (ValueError, AssertionError, OSError) as exc:
        detail = str(exc).lower()
    else:
        assert not result.success, f"Input was accepted and reported as successfully redacted: {path.name!r}"
        detail = (result.error or "").lower()

    assert any(keyword in detail for keyword in expect_any_of), (
    f"Rejection reason is not actionable for {path.name!r}: {detail!r}"
)


def test_input_validation_rejects_pdf_extension_with_text_content(validation_engine, malformed_file, temp_dir):
    """
    INPUT_VALIDATION (req 93) - A text file renamed to .pdf must be rejected.
    """
    path = malformed_file("renamed.pdf", b"This is plain text, not a PDF.\n" * 4)
    assert detect_signature_format(path) is None
    output = temp_dir / "renamed_out.pdf"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    try:
        result = validation_engine.redact(path, output)
    except (ValueError, AssertionError, OSError) as exc:
        detail = str(exc).lower()
    else:
        assert not result.success
        detail = (result.error or "").lower()
    assert "pdf" in detail or "signature" in detail or "format" in detail


def test_input_validation_rejects_executable_masquerading_as_image(validation_engine, malformed_file, temp_dir):
    """
    INPUT_VALIDATION (req 93) - Executable content renamed to .png must be rejected.
    """
    pe_header = b"MZ\x90\x00\x03\x00\x00\x00" + b"\x00" * 56
    path = malformed_file("payload.png", pe_header)
    output = temp_dir / "payload_out.png"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    _assert_rejected(validation_engine, path, output, expect_any_of=("png", "image", "signature", "format"))
    assert not output.exists()


def test_input_validation_zip_container_not_treated_as_text(validation_engine, malformed_file, temp_dir):
    """
    INPUT_VALIDATION (req 93) - A ZIP archive renamed to .txt must not be processed as plain text.
    """
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("inner.txt", "TEST_SECRET_ALPHA")
    path = malformed_file("archive.txt", buffer.getvalue())
    assert detect_signature_format(path) == "zip"
    output = temp_dir / "archive_out.txt"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    _assert_rejected(validation_engine, path, output, expect_any_of=("txt", "signature", "format", "archive", "zip"))


def test_input_validation_accepts_genuine_signature_mismatched_extension(validation_engine, minimal_pdf_bytes, malformed_file, temp_dir):
    """
    INPUT_VALIDATION (req 93) - Detection must be signature-based, not extension-based.
    A genuine PDF named .dat should be identified as a PDF by its signature.
    """
    path = malformed_file("report.dat", minimal_pdf_bytes)
    assert detect_signature_format(path) == "pdf"
    output = temp_dir / "report_out.dat"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(path, output)
    assert result.success, f"A genuine PDF with a non-PDF extension was rejected: {result.error}"
    assert output.exists()
    assert file_is_well_formed(output, "pdf")[0]


def test_input_validation_unsupported_format_rejected(validation_engine, malformed_file, temp_dir):
    """
    INPUT_VALIDATION (req 93) - Unsupported formats must be refused clearly.
    """
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        archive.writestr("random.bin", b"\x00\x01\x02")
    path = malformed_file("document.docx", buffer.getvalue())
    output = temp_dir / "document_out.docx"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    _assert_rejected(validation_engine, path, output, expect_any_of=("docx", "content_types", "unsupported", "signature", "format"))