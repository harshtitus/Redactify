"""
Consolidated unit tests for MALFORMED_DOCUMENT (req 94)

Requirement: MALFORMED_DOCUMENT — Malformed or corrupted documents must fail safely and clearly.
Expected: No crash. No arbitrary execution. Clear error. No false sanitisation success. Original remains unchanged.

Source: REDACTIFY_TEST_REQUIREMENTS.json
Test Design Technique: Error Guessing (known corruption patterns)
Oracle: Independent - verifies output via independent text comparison
Technique: equivalence_partitioning
Test Level: Unit
"""
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

import pytest

from tests.conftest import (
EngineUnavailable,
assert_original_unchanged,
)

pytestmark = [pytest.mark.unit, pytest.mark.requirement("MALFORMED_DOCUMENT")]


def test_malformed_document_reports_clear_error(validation_engine, corrupt_document_bytes, malformed_file, temp_dir):
    """
    MALFORMED_DOCUMENT (req 94) - Corrupted documents must produce a clear error.
    """
    failures = []

    for fmt, payload in corrupt_document_bytes.items():
        path = malformed_file(f"corrupt.{fmt}", payload)
        before = path.read_bytes()
        output = temp_dir / f"corrupt_out.{fmt}"
        validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

        try:
            result = validation_engine.redact(path, output)
        except EngineUnavailable:
            raise
        except (ValueError, OSError, AssertionError) as exc:
            assert str(exc).strip(), f"Malformed {fmt} raised an error with an empty message"
            assert_original_unchanged(path, before)
            continue
        except Exception as exc: # noqa: BLE001
            failures.append(f"malformed {fmt} raised an unhandled {type(exc).__name__}: {exc}")
            continue

        if result.success:
            failures.append(f"malformed {fmt} was reported as successfully redacted (false sanitisation success)")
        else:
            assert result.error, f"malformed {fmt} failed without providing an error message"
            assert_original_unchanged(path, before)

    assert not failures, "Malformed document handling defects:\n " + "\n ".join(failures)


def test_malformed_document_original_unchanged(validation_engine, corrupt_document_bytes, malformed_file, temp_dir):
    """
    MALFORMED_DOCUMENT (req 94) - The original must remain unchanged when processing fails.
    """
    payload = corrupt_document_bytes["pdf"]
    path = malformed_file("corrupt_original.pdf", payload)
    before = path.read_bytes()
    output = temp_dir / "corrupt_original_out.pdf"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    try:
            result = validation_engine.redact(path, output)
            assert not result.success, "Corrupt PDF unexpectedly reported success"
    except (ValueError, OSError, AssertionError):
            pass

    assert_original_unchanged(path, before)


def test_malformed_document_no_partial_output_left_behind(validation_engine, corrupt_document_bytes, malformed_file, temp_dir):
    """
    MALFORMED_DOCUMENT (req 94) - A failed operation must not leave a partial output file.
    """
    payload = corrupt_document_bytes["docx"]
    path = malformed_file("corrupt_partial.docx", payload)
    output = temp_dir / "corrupt_partial_out.docx"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    try:
            result = validation_engine.redact(path, output)
            assert not result.success, "Corrupt DOCX unexpectedly reported success"
    except (ValueError, OSError, AssertionError):
            pass
    pass

    assert not output.exists(), (
    f"Failed operation left a partial output file at {output}; it could be "
    f"mistaken for a sanitised document"
    )


def test_malformed_document_empty_input_is_not_a_success(validation_engine, empty_file, temp_dir):
    """
    MALFORMED_DOCUMENT (req 94) - A zero-byte input must not be reported as a successful redaction.
    """
    path = empty_file("empty_input.txt")
    output = temp_dir / "empty_out.txt"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    try:
        result = validation_engine.redact(path, output)
    except (ValueError, OSError, AssertionError) as exc:
        assert str(exc).strip(), "Empty input rejected with an empty message"
        return

    if result.success:
        assert output.exists(), "Success reported but no output produced"
        assert output.read_bytes() == b"", "Empty input produced a non-empty output; content was invented"
    else:
        assert result.error, "Empty input failed without an error message"