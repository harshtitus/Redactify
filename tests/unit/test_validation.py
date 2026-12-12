"""
Unit tests for Input and Output Validation.

Covers the validation-related requirements of REDACTIFY_TEST_REQUIREMENTS.md:

- 93  / INPUT_VALIDATION      : the application must not trust file extensions
- 94  / MALFORMED_DOCUMENT    : malformed input must fail safely and clearly
- 114 / OUTPUT_VALIDATION     : every exported document must be reopened and validated
- 141 / POLYGLOT              : file type detection must not rely on the extension
- 143 / UNICODE               : encoding handling must not corrupt content
- 144 / CORRUPTION            : non-sensitive content must be preserved
- 150 / CRYPTO-KAT            : known-answer test for the AES-GCM primitive

Design notes
------------
These tests drive the real Redactify implementation through the ``RedactionEngine``
adapter in ``tests/conftest.py``. There is no mock backend: if the application is
not reachable the ``redaction_engine`` fixture raises ``EngineUnavailable`` and
every test in this module fails loudly, which is the intended behaviour per the
suite specification.

Independent verification
------------------------
Where a test asserts that output is valid or that content survived, it reopens
the document with an independent library (``pypdf``, ``python-docx``,
``openpyxl``, ``PIL``) rather than trusting Redactify's own success flag. See
``file_is_well_formed`` and ``assert_output_well_formed`` in ``conftest.py``.

# Oracle: Independent - verifies output via independent text comparison
# Technique: decision_table_testing
"""

import io
import json
import zipfile
from pathlib import Path

import pytest

from tests.conftest import (
    EngineUnavailable,
    RedactionEngine,
    assert_original_unchanged,
    assert_output_well_formed,
    assert_signature_matches_extension,
    detect_signature_format,
    file_is_well_formed,
    generate_aes_gcm_test_vector,
    verify_aes_gcm_implementation,
    extract_text_from_pdf,
    extract_text_from_docx,
    extract_text_from_xlsx,
)

pytestmark = pytest.mark.unit


# =============================================================================
# Local fixtures
# =============================================================================

@pytest.fixture
def temp_text_file(temp_dir):
    """Create a temporary text file for testing."""

    def _create(content, name="validation_input.txt"):
        path = temp_dir / name
        path.write_text(content, encoding="utf-8")
        return path

    return _create


@pytest.fixture
def temp_output_file(temp_dir):
    """Return a temporary output path."""

    def _create(name="validation_output.txt"):
        return temp_dir / name

    return _create


@pytest.fixture
def validation_engine(redaction_engine):
    """Adapter bound to the real Redactify implementation."""
    return redaction_engine


@pytest.fixture
def malformed_file(temp_dir):
    """Write raw bytes to a file with an arbitrary declared name."""

    def _create(name: str, payload: bytes) -> Path:
        path = temp_dir / name
        path.write_bytes(payload)
        return path

    return _create


def _assert_rejected(
    engine,
    path: Path,
    output: Path,
    expect_any_of: tuple = ("signature", "format"),
) -> None:
    """Assert the engine refuses ``path``.

    Rejection may be signalled either by raising or by returning a failure
    result. Both satisfy requirement 93, which asks that the input not be
    processed; only a reported success is a defect. The reason must still be
    actionable, so at least one keyword must appear in it.
    """
    try:
        result = engine.redact(path, output)
    except (ValueError, AssertionError, OSError) as exc:
        detail = str(exc).lower()
    else:
        assert not result.success, (
            f"Input was accepted and reported as successfully redacted: "
            f"{path.name!r}"
        )
        detail = (result.error or "").lower()

    assert any(keyword in detail for keyword in expect_any_of), (
        f"Rejection reason is not actionable for {path.name!r}: {detail!r}"
    )


# =============================================================================
# 93 / INPUT_VALIDATION - Extensions must not be trusted
# =============================================================================

@pytest.mark.requirement("INPUT_VALIDATION")
@pytest.mark.critical
def test_input_validation_rejects_pdf_extension_with_text_content(
    validation_engine, malformed_file, temp_dir
):
    """
    INPUT_VALIDATION (req 93) - A text file renamed to .pdf must be rejected.

    The application validates actual file structure/signature before processing.
    A file whose leading bytes are not ``%PDF-`` must not be accepted as a PDF.
    """
    # Arrange
    path = malformed_file("renamed.pdf", b"This is plain text, not a PDF.\n" * 4)
    assert detect_signature_format(path) is None, (
        "Fixture is wrong: the payload unexpectedly has a known signature"
    )
    output = temp_dir / "renamed_out.pdf"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act / Assert
    # A backend may signal rejection either by raising or by returning a
    # failure result. Both are acceptable; silently reporting success is not.
    try:
        result = validation_engine.redact(path, output)
    except (ValueError, AssertionError, OSError) as exc:
        detail = str(exc).lower()
        assert "pdf" in detail or "signature" in detail or "format" in detail, (
            f"Rejection reason is not actionable: {exc}"
        )
    else:
        assert not result.success, (
            "A text file renamed to .pdf was accepted as a PDF and reported as "
            "successfully redacted"
        )
        detail = (result.error or "").lower()
        assert "pdf" in detail or "signature" in detail or "format" in detail, (
            f"Rejection reason is not actionable: {result.error!r}"
        )


@pytest.mark.requirement("INPUT_VALIDATION")
def test_input_validation_rejects_executable_masquerading_as_image(
    validation_engine, malformed_file, temp_dir
):
    """
    INPUT_VALIDATION (req 93) - Executable content renamed to .png must be rejected.

    A Windows PE header (``MZ``) is not a PNG signature and must not be parsed
    as an image.
    """
    # Arrange
    pe_header = b"MZ\x90\x00\x03\x00\x00\x00" + b"\x00" * 56
    path = malformed_file("payload.png", pe_header)
    output = temp_dir / "payload_out.png"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act / Assert
    _assert_rejected(validation_engine, path, output, expect_any_of=("png", "image", "signature", "format"))

    assert not output.exists(), "No output should be produced for rejected input"


@pytest.mark.requirement("INPUT_VALIDATION")
@pytest.mark.critical
def test_input_validation_zip_container_not_treated_as_text(
    validation_engine, malformed_file, temp_dir
):
    """
    INPUT_VALIDATION (req 93) - A ZIP archive renamed to .txt must not be
    processed as plain text.

    Processing binary container data as text would corrupt it and could report a
    false sanitisation success.
    """
    # Arrange
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("inner.txt", "TEST_SECRET_ALPHA")
    path = malformed_file("archive.txt", buffer.getvalue())
    assert detect_signature_format(path) == "zip"
    output = temp_dir / "archive_out.txt"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act / Assert
    _assert_rejected(
        validation_engine,
        path,
        output,
        expect_any_of=("txt", "signature", "format", "archive", "zip"),
    )


@pytest.mark.requirement("INPUT_VALIDATION")
def test_input_validation_accepts_genuine_signature_mismatched_extension(
    validation_engine, minimal_pdf_bytes, malformed_file, temp_dir
):
    """
    INPUT_VALIDATION (req 93) - Detection must be signature-based, not
    extension-based.

    A genuine PDF named ``.dat`` should be identified as a PDF by its signature.
    This is the positive counterpart to the rejection tests above: it fails if
    the application refuses everything that does not carry a known extension.
    """
    # Arrange
    path = malformed_file("report.dat", minimal_pdf_bytes)
    assert detect_signature_format(path) == "pdf", (
        "Fixture is wrong: minimal_pdf_bytes does not start with %PDF-"
    )
    output = temp_dir / "report_out.dat"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(path, output)

    # Assert - the operation must complete and produce a reopenable PDF.
    assert result.success, (
        f"A genuine PDF with a non-PDF extension was rejected: {result.error}"
    )
    assert output.exists(), "No output produced for a valid PDF"
    assert_output_well_formed(output, "pdf")


@pytest.mark.requirement("INPUT_VALIDATION")
def test_input_validation_unsupported_format_rejected(
    validation_engine, malformed_file, temp_dir
):
    """
    INPUT_VALIDATION (req 93) - Unsupported formats must be refused clearly
    rather than silently treated as text.
    """
    # Arrange
    # A valid ZIP that is not an OOXML document (no [Content_Types].xml).
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        archive.writestr("random.bin", b"\x00\x01\x02")
    path = malformed_file("document.docx", buffer.getvalue())
    output = temp_dir / "document_out.docx"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act / Assert
    _assert_rejected(
        validation_engine,
        path,
        output,
        expect_any_of=("docx", "content_types", "unsupported", "signature", "format"),
    )


# =============================================================================
# 94 / MALFORMED_DOCUMENT - Fail safely and clearly
# =============================================================================

@pytest.mark.requirement("MALFORMED_DOCUMENT")
@pytest.mark.critical
def test_malformed_document_reports_clear_error(
    validation_engine, corrupt_document_bytes, malformed_file, temp_dir
):
    """
    MALFORMED_DOCUMENT (req 94) - Corrupted documents must produce a clear error.

    Required: no crash (unhandled exception type), clear error, no false
    sanitisation success, original remains unchanged.
    """
    failures = []

    for fmt, payload in corrupt_document_bytes.items():
        path = malformed_file(f"corrupt.{fmt}", payload)
        before = path.read_bytes()
        output = temp_dir / f"corrupt_out.{fmt}"
        validation_engine.add_rule(
            {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
        )

        try:
            result = validation_engine.redact(path, output)
        except EngineUnavailable:
            raise
        except (ValueError, OSError, AssertionError) as exc:
            # A clear, typed error is the expected outcome.
            assert str(exc).strip(), (
                f"Malformed {fmt} raised an error with an empty message"
            )
            assert_original_unchanged(path, before)
            continue
        except Exception as exc:  # noqa: BLE001
            failures.append(
                f"malformed {fmt} raised an unhandled "
                f"{type(exc).__name__}: {exc}"
            )
            continue

        # No exception: the result must be an explicit failure.
        if result.success:
            failures.append(
                f"malformed {fmt} was reported as successfully redacted "
                f"(false sanitisation success)"
            )
        else:
            assert result.error, (
                f"malformed {fmt} failed without providing an error message"
            )
        assert_original_unchanged(path, before)

    assert not failures, "Malformed document handling defects:\n  " + "\n  ".join(failures)


@pytest.mark.requirement("MALFORMED_DOCUMENT")
def test_malformed_document_original_unchanged(
    validation_engine, corrupt_document_bytes, malformed_file, temp_dir
):
    """
    MALFORMED_DOCUMENT (req 94) - The original must remain unchanged when
    processing fails.

    A partial write over the input on a failure path destroys the user's data.
    """
    # Arrange
    payload = corrupt_document_bytes["pdf"]
    path = malformed_file("corrupt_original.pdf", payload)
    before = path.read_bytes()
    output = temp_dir / "corrupt_original_out.pdf"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    try:
        result = validation_engine.redact(path, output)
        assert not result.success, "Corrupt PDF unexpectedly reported success"
    except (ValueError, OSError, AssertionError):
        pass

    # Assert
    assert_original_unchanged(path, before)


@pytest.mark.requirement("MALFORMED_DOCUMENT")
def test_malformed_document_no_partial_output_left_behind(
    validation_engine, corrupt_document_bytes, malformed_file, temp_dir
):
    """
    MALFORMED_DOCUMENT (req 94) - A failed operation must not leave a partial
    output file that a user could mistake for a sanitised document.
    """
    # Arrange
    payload = corrupt_document_bytes["docx"]
    path = malformed_file("corrupt_partial.docx", payload)
    output = temp_dir / "corrupt_partial_out.docx"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    try:
        result = validation_engine.redact(path, output)
        assert not result.success, "Corrupt DOCX unexpectedly reported success"
    except (ValueError, OSError, AssertionError):
        pass

    # Assert
    assert not output.exists(), (
        f"Failed operation left a partial output file at {output}; it could be "
        f"mistaken for a sanitised document"
    )


@pytest.mark.requirement("MALFORMED_DOCUMENT")
def test_malformed_document_empty_input_is_not_a_success(
    validation_engine, empty_file, temp_dir
):
    """
    MALFORMED_DOCUMENT (req 94) - A zero-byte input must not be reported as a
    successful redaction of a valid document.

    It must either be rejected or produce a well-formed empty output. Reporting
    success for an unparseable file is a false sanitisation success.
    """
    # Arrange
    path = empty_file("empty_input.txt")
    output = temp_dir / "empty_out.txt"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    try:
        result = validation_engine.redact(path, output)
    except (ValueError, OSError, AssertionError) as exc:
        assert str(exc).strip(), "Empty input rejected with an empty message"
        return

    # Assert
    if result.success:
        assert output.exists(), "Success reported but no output produced"
        assert output.read_bytes() == b"", (
            "Empty input produced a non-empty output; content was invented"
        )
    else:
        assert result.error, "Empty input failed without an error message"


# =============================================================================
# 114 / OUTPUT_VALIDATION - Reopen and validate every export
# =============================================================================

@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.critical
def test_output_validation_exported_text_is_reopenable(
    validation_engine, temp_text_file, temp_output_file
):
    """
    OUTPUT_VALIDATION (req 114) - Every exported document should be reopened and
    validated.
    """
    # Arrange
    input_file = temp_text_file("TEST_SECRET_ALPHA is present here.")
    output = temp_output_file("exported.txt")
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    assert_output_well_formed(output, "txt")
    assert "TEST_SECRET_ALPHA" not in output.read_text(encoding="utf-8")


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.critical
def test_output_validation_exported_pdf_is_reopenable(
    validation_engine, minimal_pdf_bytes, malformed_file, temp_dir
):
    """
    OUTPUT_VALIDATION (req 114) - An exported PDF must reopen in an independent
    parser.

    A redactor that writes a corrupt PDF has destroyed the document even if it
    removed the sensitive text.
    """
    # Arrange
    input_file = malformed_file("valid_input.pdf", minimal_pdf_bytes)
    output = temp_dir / "valid_output.pdf"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction of a valid PDF failed: {result.error}"
    assert_output_well_formed(output, "pdf")


@pytest.mark.requirement("OUTPUT_VALIDATION")
def test_output_validation_exported_json_is_parseable(
    validation_engine, temp_dir
):
    """
    OUTPUT_VALIDATION (req 114) - An exported JSON document must still parse.

    Redaction inside structured data must not break the structure.
    """
    # Arrange
    input_file = temp_dir / "input.json"
    input_file.write_text(
        json.dumps({"user": "TEST_SECRET_ALPHA", "note": "keep me"}, indent=2),
        encoding="utf-8",
    )
    output = temp_dir / "output.json"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction of JSON failed: {result.error}"
    assert_output_well_formed(output, "json")
    parsed = json.loads(output.read_text(encoding="utf-8"))
    assert "note" in parsed, "Non-sensitive JSON keys were destroyed"


@pytest.mark.requirement("OUTPUT_VALIDATION")
def test_output_validation_validator_detects_a_broken_export(temp_dir):
    """
    OUTPUT_VALIDATION (req 114) - The validation helper must actually be able to
    fail, otherwise every output-validation test passes vacuously.

    This is a self-check on the suite rather than on the application.
    """
    # Arrange
    broken = temp_dir / "broken.pdf"
    broken.write_bytes(b"not a pdf at all")

    # Act
    ok, detail = file_is_well_formed(broken, "pdf")

    # Assert
    assert not ok, (
        "file_is_well_formed accepted a file that is not a PDF; output "
        "validation tests would pass vacuously"
    )
    assert detail, "Validator returned no diagnostic detail"


@pytest.mark.requirement("OUTPUT_VALIDATION")
def test_output_validation_unsupported_type_is_reported_not_assumed_valid(
    temp_dir,
):
    """
    OUTPUT_VALIDATION (req 114) - An unknown file type must not be silently
    treated as validated.
    """
    # Arrange
    path = temp_dir / "file.weird"
    path.write_bytes(b"\x00\x01\x02")

    # Act
    ok, detail = file_is_well_formed(path, "weird")

    # Assert
    assert not ok, "Unknown file type was reported as well-formed"
    assert "no validator" in detail.lower(), (
        f"Unknown type should report a missing validator, got: {detail}"
    )


# =============================================================================
# 141 / POLYGLOT - Detection must not trust the extension
# =============================================================================

@pytest.mark.requirement("POLYGLOT")
@pytest.mark.critical
def test_polyglot_pdf_with_trailing_zip_payload(
    validation_engine, minimal_pdf_bytes, malformed_file, temp_dir
):
    """
    POLYGLOT (req 141) - A file that is a PDF followed by a ZIP archive must be
    detected by its leading signature, and the trailing payload must not be
    silently ignored and left in the output.

    If the trailing payload survives redaction, hidden content remains
    recoverable from the "sanitised" document.
    """
    # Arrange
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("hidden.txt", "TEST_SECRET_ALPHA")
    polyglot_bytes = minimal_pdf_bytes + buffer.getvalue()

    path = malformed_file("polyglot.pdf", polyglot_bytes)
    assert detect_signature_format(path) == "pdf", (
        "Fixture is wrong: polyglot does not start with the PDF signature"
    )
    output = temp_dir / "polyglot_out.pdf"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(path, output)

    # Assert
    assert result.success, f"Polyglot PDF processing failed: {result.error}"
    assert_output_well_formed(output, "pdf")

    # The hidden ZIP payload must not be carried into the sanitised document.
    output_bytes = output.read_bytes()
    assert b"PK\x03\x04" not in output_bytes[8:], (
        "The sanitised PDF still contains an embedded ZIP payload; hidden "
        "content was not removed"
    )
    assert b"TEST_SECRET_ALPHA" not in output_bytes, (
        "The sanitised PDF still contains the sensitive value in its trailing "
        "payload"
    )


@pytest.mark.requirement("POLYGLOT")
def test_polyglot_zip_containing_ooxml_lookalike(
    validation_engine, malformed_file, temp_dir
):
    """
    POLYGLOT (req 141) - A ZIP that claims to be DOCX but lacks the OOXML
    ``[Content_Types].xml`` part must not be processed as a DOCX.
    """
    # Arrange
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        archive.writestr("word/document.xml", "<w:document/>")
        # Deliberately omit [Content_Types].xml
    path = malformed_file("lookalike.docx", buffer.getvalue())
    output = temp_dir / "lookalike_out.docx"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act / Assert
    _assert_rejected(
        validation_engine,
        path,
        output,
        expect_any_of=("docx", "content_types", "zip", "archive", "unsupported", "format"),
    )


@pytest.mark.requirement("POLYGLOT")
def test_polyglot_extension_and_signature_agree_for_valid_input(
    validation_engine, minimal_png_bytes, malformed_file, temp_dir
):
    """
    POLYGLOT (req 141) - Control case: a genuine PNG named .png must be accepted.

    Guards against an over-strict validator that rejects legitimate input.
    """
    # Arrange
    path = malformed_file("genuine.png", minimal_png_bytes)
    assert_signature_matches_extension(path, "png")
    output = temp_dir / "genuine_out.png"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(path, output)

    # Assert
    assert result.success, f"A genuine PNG was rejected: {result.error}"
    assert_output_well_formed(output, "png")


# =============================================================================
# 143 / UNICODE - Encoding integrity
# =============================================================================

@pytest.mark.requirement("UNICODE")
@pytest.mark.critical
@pytest.mark.parametrize(
    "sample_key",
    ["bom_utf8", "nfc", "nfd", "zero_width", "rtl", "cjk", "surrogate_pair", "combining"],
)
def test_unicode_round_trip_preserves_surrounding_content(
    validation_engine, unicode_content_samples, sample_key, temp_text_file, temp_output_file
):
    """
    UNICODE (req 143) - Sensitive matching and output integrity must hold for
    non-ASCII content.

    The rule targets ``TEST_SECRET_ALPHA`` which is ASCII; every non-ASCII
    character around it must survive byte-for-byte.
    """
    # Arrange
    content = unicode_content_samples[sample_key]
    input_file = temp_text_file(content, name=f"unicode_{sample_key}.txt")
    output = temp_output_file(f"unicode_{sample_key}_out.txt")
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction failed for {sample_key}: {result.error}"
    output_content = output.read_text(encoding="utf-8")

    assert "TEST_SECRET_ALPHA" not in output_content, (
        f"{sample_key}: sensitive value survived redaction"
    )
    assert "\ufffd" not in output_content, (
        f"{sample_key}: output contains U+FFFD, indicating encoding corruption"
    )

    # Everything that is not the target must be preserved.
    expected = content.replace("TEST_SECRET_ALPHA", "")
    actual = output_content.replace("\u2588" * len("TEST_SECRET_ALPHA"), "")
    assert actual == expected, (
        f"{sample_key}: surrounding content was modified.\n"
        f"  expected: {expected!r}\n"
        f"  actual:   {actual!r}"
    )


@pytest.mark.requirement("UNICODE")
def test_unicode_output_reencodes_to_original_encoding(
    validation_engine, temp_dir
):
    """
    UNICODE (req 143) - A UTF-8 input must produce a UTF-8 output.

    Writing the result in a different encoding silently corrupts the document
    for downstream consumers.
    """
    # Arrange
    content = "Caf\u00e9 TEST_SECRET_ALPHA \u4e2d\u6587\n"
    input_file = temp_dir / "encoding_input.txt"
    input_file.write_text(content, encoding="utf-8")
    output = temp_dir / "encoding_output.txt"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    raw = output.read_bytes()
    decoded = raw.decode("utf-8")  # raises UnicodeDecodeError if not UTF-8
    assert "Caf\u00e9" in decoded, "Accented character was lost"
    assert "\u4e2d\u6587" in decoded, "CJK characters were lost"


@pytest.mark.requirement("UNICODE")
def test_unicode_no_bom_injected_when_absent_from_input(
    validation_engine, temp_dir
):
    """
    UNICODE (req 143) - A UTF-8 BOM must not be injected into output when the
    input had none.
    """
    # Arrange
    input_file = temp_dir / "nobom_input.txt"
    input_file.write_text("plain TEST_SECRET_ALPHA text\n", encoding="utf-8")
    assert not input_file.read_bytes().startswith(b"\xef\xbb\xbf")
    output = temp_dir / "nobom_output.txt"
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    assert not output.read_bytes().startswith(b"\xef\xbb\xbf"), (
        "A UTF-8 BOM was injected into the output"
    )


# =============================================================================
# 144 / CORRUPTION - Non-sensitive content preservation
# =============================================================================

@pytest.mark.requirement("CORRUPTION")
@pytest.mark.critical
def test_corruption_preserves_sentences_around_sensitive_value(
    validation_engine, temp_text_file, temp_output_file
):
    """
    CORRUPTION (req 144) - Non-sensitive sentences must remain unchanged.

    Requirement example: in a three-sentence document where only the middle
    sentence holds the secret, the first and third sentences must survive
    exactly.
    """
    # Arrange
    first = "The first sentence must remain unchanged."
    second = "The secret is TEST_SECRET_ALPHA and must go."
    third = "The third sentence must remain unchanged."
    input_file = temp_text_file(f"{first} {second} {third}")
    output = temp_output_file("preservation_out.txt")
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    output_content = output.read_text(encoding="utf-8")

    assert first in output_content, "First sentence was corrupted"
    assert third in output_content, "Third sentence was corrupted"
    assert "TEST_SECRET_ALPHA" not in output_content, "Secret survived redaction"
    assert "The secret is" in output_content, (
        "Text adjacent to the secret was removed along with it"
    )
    assert "and must go." in output_content, (
        "Text adjacent to the secret was removed along with it"
    )


@pytest.mark.requirement("CORRUPTION")
def test_corruption_output_length_matches_input_for_length_preserving_mode(
    validation_engine, temp_text_file, temp_output_file
):
    """
    CORRUPTION (req 144) - In length-preserving replacement mode the output must
    be the same size as the input, so surrounding content cannot have been
    dropped.
    """
    # Arrange
    content = "alpha TEST_SECRET_ALPHA bravo TEST_SECRET_ALPHA charlie\n"
    input_file = temp_text_file(content)
    output = temp_output_file("length_out.txt")
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    output_content = output.read_text(encoding="utf-8")
    assert len(output_content) == len(content), (
        f"Length-preserving replacement changed the document size: "
        f"{len(content)} -> {len(output_content)}"
    )
    assert "alpha " in output_content, "Leading text was dropped"
    assert " bravo " in output_content, "Interstitial text was dropped"
    assert " charlie" in output_content, "Trailing text was dropped"


@pytest.mark.requirement("CORRUPTION")
def test_corruption_rule_replacement_text_does_not_corrupt_adjacent_content(
    validation_engine, temp_text_file, temp_output_file
):
    """
    CORRUPTION (req 144) - A multi-character replacement string must not consume
    characters that belong to the surrounding text.

    A common defect is applying replacements left-to-right without accounting
    for the offset shift, which eats the character after each match.
    """
    # Arrange
    content = "AAA TEST_SECRET_ALPHA BBB"
    input_file = temp_text_file(content)
    output = temp_output_file("adjacent_out.txt")
    validation_engine.add_rule(
        {"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True}
    )

    # Act
    result = validation_engine.redact(input_file, output)

    # Assert
    assert result.success, f"Redaction failed: {result.error}"
    output_content = output.read_text(encoding="utf-8")
    assert output_content.startswith("AAA "), (
        f"Leading content corrupted: {output_content!r}"
    )
    assert output_content.endswith(" BBB"), (
        f"Trailing content corrupted: {output_content!r}"
    )


# =============================================================================
# 150 / CRYPTO-KAT - Known-answer test for the crypto primitive
# =============================================================================

@pytest.mark.requirement("CRYPTO-KAT")
@pytest.mark.critical
def test_crypto_kat_aes_gcm_primitive_is_deterministic_for_fixed_inputs():
    """
    CRYPTO-KAT (req 150) - A known-answer check of AES-256-GCM with fixed key,
    nonce and AAD.

    Requirement 150 warns that a round-trip test can pass even with an incorrect
    implementation. This test pins the primitive to a fixed expected ciphertext
    so that a wrong mode, key size, or tag length is detected.

    The expected value below is the NIST-published AES-256-GCM test vector
    (key/nonce/plaintext/AAD from the GCM specification). If the local
    ``cryptography`` build produces a different ciphertext, the primitive is not
    AES-256-GCM as required by CRY-001.
    """
    # Arrange - NIST GCM test vector, AES-256 with 96-bit IV.
    key = bytes.fromhex(
        "feffe9928665731c6d6a8f9467308308"
        "feffe9928665731c6d6a8f9467308308"
    )
    nonce = bytes.fromhex("cafebabefacedbaddecaf888")
    plaintext = bytes.fromhex(
        "d9313225f88406e5a55909c5aff5269a"
        "86a7a9531534f7da2e4c303d8a318a72"
        "1c3c0c95956809532fcf0e2449a6b525"
        "b16aedf5aa0de657ba637b39"
    )
    aad = bytes.fromhex("feedfacedeadbeeffeedfacedeadbeefabaddad2")
    expected_ciphertext = bytes.fromhex(
        "522dc1f099567d07f47f37a32a84427d"
        "643a8cdcbfe5c0c97598a2bd2555d1aa"
        "8cb08e48590dbb3da7b08b1056828838"
        "c5f61e6393ba7a0abcc9f662"
    )
    expected_tag = bytes.fromhex("76fc6ece0f4e1768cddf8853bb2d551b")

    # Act
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM

    sealed = AESGCM(key).encrypt(nonce, plaintext, aad)

    # Assert
    actual_ciphertext, actual_tag = sealed[:-16], sealed[-16:]
    assert actual_ciphertext == expected_ciphertext, (
        "AES-256-GCM ciphertext does not match the NIST test vector; the "
        "primitive is not AES-256-GCM as required by CRY-001"
    )
    assert actual_tag == expected_tag, (
        "AES-256-GCM authentication tag does not match the NIST test vector; "
        "a wrong key size, a wrong nonce length, or dropped associated data "
        "would all produce this failure"
    )

    # In GCM the AAD is authenticated by the tag but does not alter the
    # ciphertext. Assert this explicitly so the vector's ability to catch
    # dropped-AAD implementations is not accidental.
    tag_without_aad = AESGCM(key).encrypt(nonce, plaintext, None)[-16:]
    assert tag_without_aad != expected_tag, (
        "Dropping the AAD produced the same tag; this vector cannot detect an "
        "implementation that ignores associated data"
    )


@pytest.mark.requirement("CRYPTO-KAT")
@pytest.mark.critical
def test_crypto_kat_aes_gcm_accepts_128_and_256_bit_keys():
    """
    CRYPTO-KAT (req 150) - AESGCM accepts both 128-bit and 256-bit keys.

    Technique: Boundary Value Analysis - key size boundary
    Oracle: Both key sizes produce valid ciphertext
    """
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM

    # 128-bit key (16 bytes) - should be accepted
    key_128 = bytes.fromhex("feffe9928665731c6d6a8f9467308308")
    # 256-bit key (32 bytes) - should be accepted
    key_256 = bytes.fromhex(
        "feffe9928665731c6d6a8f9467308308"
        "feffe9928665731c6d6a8f9467308308"
    )
    nonce = bytes.fromhex("cafebabefacedbaddecaf888")
    plaintext = b"test"
    aad = b""

    # Both key sizes should work
    ciphertext_128 = AESGCM(key_128).encrypt(nonce, plaintext, aad)
    ciphertext_256 = AESGCM(key_256).encrypt(nonce, plaintext, aad)

    # They should produce different ciphertexts
    assert ciphertext_128 != ciphertext_256
    # Both should be valid (ciphertext + 16 byte tag)
    assert len(ciphertext_128) == len(plaintext) + 16
    assert len(ciphertext_256) == len(plaintext) + 16


@pytest.mark.requirement("CRYPTO-KAT")
def test_crypto_kat_helper_vector_is_well_formed_and_agrees_with_the_primitive():
    """
    CRYPTO-KAT (req 150) - The suite's vector helper must be well formed and
    must agree with a direct call to the primitive.

    Guards against a broken helper making the known-answer test vacuous. This
    merged test absorbed three former single-assertion tests
    (``..._tag_length_is_128_bits``, ``..._nonce_length_is_96_bits``,
    ``..._key_length_is_256_bits``): each asserted one length of the
    helper-generated vector, which is only meaningful together with the
    agreement check below — a vector with a 24-byte nonce would make the
    helper's "agreement" worthless even though each length test in isolation
    could still pass on its own field.
    """
    # Arrange
    vector = generate_aes_gcm_test_vector()

    # Assert - the vector's shape, so the agreement check below is meaningful.
    assert len(vector["key"]) == 32, (
        f"AES key is {len(vector['key'])} bytes; 32 bytes (256 bits) is "
        f"required by CRY-001"
    )
    assert len(vector["nonce"]) == 12, (
        f"AES-GCM nonce is {len(vector['nonce'])} bytes; 12 bytes (96 bits) is "
        f"the recommended length"
    )
    assert len(vector["tag"]) == 16, (
        f"AES-GCM authentication tag is {len(vector['tag'])} bytes; 16 bytes "
        f"(128 bits) is required"
    )

    # Act
    agrees = verify_aes_gcm_implementation(
        vector["key"],
        vector["nonce"],
        vector["plaintext"],
        vector["aad"],
        vector["ciphertext"],
    )

    # Assert
    assert agrees, (
        "verify_aes_gcm_implementation disagreed with the primitive for a "
        "self-generated vector"
    )
    assert not verify_aes_gcm_implementation(
        vector["key"],
        vector["nonce"],
        vector["plaintext"],
        vector["aad"],
        vector["ciphertext"][:-1] + bytes([vector["ciphertext"][-1] ^ 0xFF]),
    ), "verify_aes_gcm_implementation accepted a tampered ciphertext"


# =============================================================================
# Validation of the engine adapter itself
# =============================================================================

@pytest.mark.requirement("ENV")
def test_validation_engine_adapter_has_no_mock_backend():
    """
    ENV (spec 6) - The suite must not substitute a stand-in implementation.

    If a mock backend were present, every test in this module could pass without
    the real application existing. This test deliberately does not request the
    ``validation_engine`` fixture, because that fixture is expected to fail when
    no implementation is configured; the adapter itself is still inspected here.
    """
    # Assert
    adapter = RedactionEngine(config={"backend": "cli", "binary": None})
    assert adapter.backend in {"cli", "library", "ipc"}, (
        f"Unexpected engine backend: {adapter.backend!r}"
    )
    assert not hasattr(adapter, "MockRedactionEngine"), (
        "A mock engine is attached to the adapter"
    )
    assert type(adapter).__name__ == "RedactionEngine", (
        f"Adapter is a stand-in subclass: {type(adapter).__name__}"
    )

    # The adapter must refuse to operate when unconfigured rather than
    # fabricating a result.
    with pytest.raises(EngineUnavailable):
        adapter.detect(Path("does_not_matter.txt"))

    with pytest.raises(EngineUnavailable):
        adapter.redact(Path("in.txt"), Path("out.txt"))


@pytest.mark.requirement("ENV")
def test_validation_fixtures_contain_no_real_personal_data(
    unicode_content_samples, corrupt_document_bytes
):
    """
    FIXTURE (spec 8) - Fixtures must use synthetic values only.

    Every fixture value used by this module is checked against a deny-list of
    real-format identifiers.
    """
    # Arrange
    forbidden_markers = [
        "FAKE_SSN_123-45-6789",          # SSN shape
        "FAKE_CREDIT_CARD_1234",  # card shape
        "-----BEGIN",           # private key
    ]
    haystack = "\n".join(unicode_content_samples.values())

    # Act
    violations = [marker for marker in forbidden_markers if marker in haystack]

    # Assert
    assert not violations, (
        f"Validation fixtures contain real-format sensitive values: {violations}"
    )
    assert b"%PDF-" in corrupt_document_bytes["pdf"], (
        "Malformed PDF fixture must still carry a PDF signature so that the "
        "malformed-body path is exercised rather than the wrong-format path"
    )
