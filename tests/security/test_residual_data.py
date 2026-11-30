"""
Comprehensive Security Tests for Redactify Python Reference Engine.
Maps to ASVS 5.0.0 and TCASVS verification areas.

These tests verify security functionality as specified in
REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md Â§17 and the security_test_matrix.md.
Focus: negative security tests for every external input boundary.
"""

from __future__ import annotations

import base64
import binascii
import hashlib
import io
import os
import re
import struct
import tempfile
import zipfile
from pathlib import Path
from unittest.mock import patch

import pytest

from tests.conftest import RedactionEngine, create_zip_bomb, check_sensitive_data_in_logs
from tests.settings import load_settings

# Technique: error_guessing
# Oracle: Independent - verifies output via independent text comparison

# =============================================================================
# Requirement markers - registered in conftest.py pytest_configure
# =============================================================================
pytestmark = [pytest.mark.security]



# =============================================================================
# Synthetic test data - no real personal data, all markers are fictional
# =============================================================================

# Synthetic secrets used across test categories
SYNTHETIC_SECRET = "SYNTH-SEC-0001"
SYNTHETIC_KEY = "SYNTH-KEY-0001"
SYNTHETIC_PASSWORD = "synthetic-passphrase-0001"
WRONG_PASSWORD = "synthetic-wrong-passphrase-0001"
SYNTHETIC_NONCE = "synthetic-nonce-0001"
SYNTHETIC_SALT = "synthetic-salt-0001"

# ReDoS candidate patterns (safe, non-catastrophic for testing)
REDOS_CANDIDATE = "(a+)+"  # Known ReDoS pattern, safe in small doses
REDOS_LARGE_INPUT = "a" * 10000

# Windows reserved names
WINDOWS_RESERVED = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
]

# Oversized pattern (will be rejected by length check)
OVERSIZED_PATTERN = "a" * 10001

# Unknown field name for settings
UNKNOWN_FIELD = "unrecognized_field"

# =============================================================================
# FS-001 through FS-006: File System Security Tests (ASVS V12)
# =============================================================================

@pytest.mark.requirement("FS-001")
@pytest.mark.technique("error_guessing")


def test_fs_001_original_file_protection_unchanged(
    redaction_engine, temp_text_file, temp_output_file
):
    """FS-001 â€” Original file must remain unchanged after redaction.

    Arrange: Create a text file with known content.
    Act: Run redaction on the file.
    Assert: Original file content is identical after the run.
    """
    # Arrange
    original_content = "This is the original content with " + SYNTHETIC_SECRET
    input_file = temp_text_file(original_content)

    # Act - run redaction
    try:
        result = redaction_engine.redact(
            str(input_file), str(temp_output_file)
        )
    except Exception:
        result = None

    # Assert
    assert input_file.read_text(encoding="utf-8", errors="replace") == original_content, (
        "FAIL: Original file was modified during redaction. "
        "File protection requirement violated."
    )

def test_fs_002_path_traversal_rejected(
    redaction_engine, temp_dir, tmp_path
):
    """FS-002 â€” Path traversal in file paths must be rejected.

    Arrange: Create a malicious path with traversal attempt.
    Act: Attempt to redact file at traversal path.
    Assert: Operation is rejected, no file access outside temp dir.
    """
    # Arrange
    malicious_path = temp_dir / "../../../etc/passwd"
    # Path.resolve() collapses ".." segments by design, so the traversal is
    # asserted on the constructed path, not the resolved one.
    assert ".." in str(malicious_path), "Setup: path should contain traversal"

    # Act & Assert - the engine rejects traversal in-band
    # (PATH_NOT_PERMITTED) when an allowed_root is configured.
    result = redaction_engine.redact(
        str(malicious_path), str(tmp_path / "output.txt"),
        allowed_root=str(temp_dir),
    )
    assert not result.success, "FAIL: Path traversal was accepted for redaction"
    assert result.error, "FAIL: Path traversal rejected without an error message"
    assert "path traversal" in result.error or "outside" in result.error, (
        f"FAIL: Path traversal error is not meaningful: {result.error}"
    )

def test_rs_001_invalid_pattern_rejected(
    redaction_engine, tmp_path
):
    """RS-001 â€” Invalid regex/pattern must be rejected.

    Arrange: Provide an invalid regex pattern.
    Act: Attempt to add the pattern as a redaction rule.
    Assert: Pattern is rejected with meaningful error.
    """
    # Arrange
    invalid_patterns = [
        "[unclosed",  # Unclosed bracket
        "(?}",  # Invalid syntax
        "(*invalid)",  # Invalid inline option
    ]

    for pattern in invalid_patterns:
        # The pattern is a regex rule: declare it as one so the engine's
        # regex validation applies. The engine validates rules at job-parse
        # time and reports rejection in-band (REGEX_ERROR).
        input_file = tmp_path / "input.txt"
        input_file.write_text("sample text", encoding="utf-8")
        redaction_engine.add_rule(
            {"id": "test-rs-001", "pattern": pattern, "match_type": "regex"}
        )

        # Act & Assert
        result = redaction_engine.redact(
            str(input_file), str(tmp_path / "output.txt")
        )
        assert not result.success, f"FAIL: invalid regex {pattern!r} was accepted"
        assert result.error_code == "REGEX_ERROR", (
            f"FAIL: invalid regex {pattern!r} rejected with unexpected code "
            f"{result.error_code!r}"
        )
        assert "invalid" in result.error.lower(), (
            f"FAIL: invalid regex error is not meaningful: {result.error}"
        )

def test_rs_002_oversized_pattern_rejected(
    redaction_engine, tmp_path
):
    """RS-002 â€” Oversized patterns must be rejected.

    Arrange: Provide a pattern exceeding maximum length.
    Act: Attempt to add an oversized pattern.
    Assert: Pattern is rejected.
    """
    # Arrange - declare the pattern as a regex rule so the engine's regex
    # length limit applies. Rejection is reported in-band.
    input_file = tmp_path / "input.txt"
    input_file.write_text("sample text", encoding="utf-8")
    redaction_engine.add_rule(
        {"id": "test-rs-002", "pattern": OVERSIZED_PATTERN, "match_type": "regex"}
    )

    # Act & Assert
    result = redaction_engine.redact(
        str(input_file), str(tmp_path / "output.txt")
    )
    assert not result.success, "FAIL: oversized pattern was accepted"
    assert result.error_code == "RESOURCE_LIMIT_EXCEEDED", (
        f"FAIL: oversized pattern rejected with unexpected code {result.error_code!r}"
    )
    assert "exceeds" in result.error or "length" in result.error or "too long" in result.error, (
        f"FAIL: oversized pattern error is not meaningful: {result.error}"
    )

def test_rs_005_wrong_types_rejected(
    redaction_engine, tmp_path
):
    """RS-005 â€” Wrong types for settings fields must be rejected.

    Arrange: Provide settings with wrong types (string where int expected, etc.).
    Act: Attempt to create engine config with wrong types.
    Assert: Type errors are raised or types are coerced safely.
    """
    # Arrange & Act & Assert
    wrong_type_settings = {
        "max_file_size": "not_a_number",  # String where int expected
        "timeout": "also_not_a_number",
        "enabled": 123,  # Boolean-like but wrong type
    }

    try:
        engine = RedactionEngine(config=wrong_type_settings)
        # If engine accepts wrong types, verify they're handled safely
        # e.g., strings converted to int with fallback, bools handled correctly
        assert isinstance(engine.config.get("max_file_size", 0), (int, type(None)))
    except (ValueError, TypeError) as e:
        # Type rejection is acceptable
        pass

def test_rs_006_empty_pattern_rejected(
    redaction_engine, tmp_path
):
    """RS-006 â€” Empty patterns must be rejected.

    Arrange: Provide an empty pattern/rule.
    Act: Attempt to add an empty pattern.
    Assert: Empty pattern is rejected.
    """
    # Arrange - an empty regex rule is a validation error at job-parse time;
    # the engine reports the rejection in-band (REGEX_ERROR).
    input_file = tmp_path / "input.txt"
    input_file.write_text("sample text", encoding="utf-8")
    redaction_engine.add_rule(
        {"id": "test-rs-006", "pattern": "", "match_type": "regex"}
    )

    # Act & Assert
    result = redaction_engine.redact(
        str(input_file), str(tmp_path / "output.txt")
    )
    assert not result.success, "FAIL: empty pattern was accepted"
    assert result.error_code == "REGEX_ERROR", (
        f"FAIL: empty pattern rejected with unexpected code {result.error_code!r}"
    )
    assert "empty" in result.error.lower(), (
        f"FAIL: empty pattern error is not meaningful: {result.error}"
    )

def test_fe_003_truncated_malformed_document_handled(
    redaction_engine, temp_dir, tmp_path
):
    """FE-003 â€” Truncated/malformed documents must be handled gracefully.

    Arrange: Create a truncated PDF file.
    Act: Attempt to redact the truncated document.
    Assert: Operation fails with meaningful error, not a crash.
    """
    # Arrange
    truncated_file = temp_dir / "truncated.pdf"
    # Write partial PDF content (truncated before trailer)
    truncated_file.write_bytes(b"%PDF-1.4\x00%PDF" + b"\x00" * 50)

    # Act & Assert
    # Act & Assert - the engine reports the truncation in-band
    # (CORRUPTED_DOCUMENT: "The PDF could not be parsed ...").
    result = redaction_engine.redact(
        str(truncated_file), str(tmp_path / "output.pdf")
    )
    assert not result.success, "FAIL: truncated document was processed without error"
    assert result.error_code == "CORRUPTED_DOCUMENT", (
        f"FAIL: truncated document failed with unexpected code {result.error_code!r}"
    )
    assert result.error, "FAIL: truncated document failed without an error message"

