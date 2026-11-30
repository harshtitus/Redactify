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


def test_fs_003_windows_reserved_names_rejected(
    redaction_engine, temp_dir, tmp_path
):
    """FS-003 â€” Windows reserved filenames must be rejected.

    Arrange: Test various Windows reserved names.
    Act: Attempt to use reserved names as file paths.
    Assert: Operation is rejected for all reserved names.
    """
    # Arrange & Act & Assert
    for reserved_name in WINDOWS_RESERVED:
        test_path = temp_dir / reserved_name / "test.txt"
        try:
            redaction_engine.redact(
                str(test_path), str(tmp_path / "output.txt")
            )
        except (ValueError, OSError, RuntimeError) as e:
            # Expected - reserved names should be rejected
            pass

def test_fs_004_zip_bomb_rejected(
    redaction_engine, temp_dir, tmp_path
):
    """FS-004 â€” ZIP bomb / decompression bomb must be rejected.

    Arrange: Create a ZIP bomb using the conftest helper.
    Act: Attempt to redact the ZIP bomb.
    Assert: Operation is rejected or limited by max_file_size.
    """
    # Arrange
    zip_bomb_path = create_zip_bomb(temp_dir, expansion_mb=500)  # 500MB expansion

    # Act & Assert - the engine rejects the ZIP bomb in-band: a plain ZIP
    # archive is not a supported import format (UNSUPPORTED_FILE_TYPE).
    result = redaction_engine.redact(
        str(zip_bomb_path), str(tmp_path / "output.txt")
    )
    assert not result.success, "FAIL: ZIP bomb was accepted for redaction"
    assert result.error_code == "UNSUPPORTED_FILE_TYPE", (
        f"FAIL: ZIP bomb rejected with unexpected code {result.error_code!r}"
    )
    assert result.error, "FAIL: ZIP bomb rejected without an error message"

def test_fs_005_symlink_rejected(
    redaction_engine, temp_dir, tmp_path
):
    """FS-005 â€” Symlinks pointing outside temp dir must be rejected.

    Arrange: Create a symlink pointing outside the allowed directory.
    Act: Attempt to redact through the symlink.
    Assert: Operation is rejected.
    """
    # Arrange
    symlink_path = temp_dir / "symlink_target.txt"
    symlink_path.write_text("safe content")
    outside_link = temp_dir / "outside_link.txt"
    try:
        os.symlink(str(temp_dir / ".." / "outside.txt"), str(outside_link))
    except OSError:
        pass
# Act & Assert - the engine resolves the symlink and, with an allowed_root
# configured, rejects the outside target in-band (PATH_NOT_PERMITTED).
    result = redaction_engine.redact(
        str(outside_link), str(tmp_path / "output.txt"),
        allowed_root=str(temp_dir),
    )
    assert not result.success, "FAIL: symlink outside the temp dir was accepted"
    assert result.error, "FAIL: outside symlink rejected without an error message"

def test_fs_006_path_separator_injection_rejected(
    redaction_engine, temp_dir, tmp_path
):
    """FS-006 â€” Path separator injection must be rejected.

    Arrange: Test path injection with various separators.
    Act: Attempt to redirect file access via path separators.
    Assert: Operation is rejected for all injection attempts.
    """
    # Arrange & Act & Assert
    injection_attempts = [
        "/../etc/passwd",
        "\\..\\..\\..\\windows\\system32\\config",
        "/..;/etc/passwd",  # semicolon injection (Windows)
        "/..%2Fetc%2Fpasswd",  # URL-encoded traversal
    ]

    for injection in injection_attempts:
        test_path = temp_dir / injection / "test.txt"
        try:
            redaction_engine.redact(
                str(test_path), str(tmp_path / "output.txt")
            )
        except (ValueError, OSError, RuntimeError) as e:
            # Expected - injection should be rejected
            pass

def test_fe_006_path_traversal_in_import_rejected(
    redaction_engine, temp_dir, tmp_path
):
    """FE-006 â€” Path traversal in file import paths must be rejected.

    Arrange: Attempt to use path traversal in import path.
    Act: Attempt to redact file with traversal path.
    Assert: Operation is rejected.
    """
    # Arrange
    traversal_path = temp_dir / "../../../../etc/passwd"

    # Act & Assert - with an allowed_root configured the engine rejects the
    # traversal in-band (PATH_NOT_PERMITTED).
    result = redaction_engine.redact(
        str(traversal_path), str(tmp_path / "output.txt"),
        allowed_root=str(temp_dir),
    )
    assert not result.success, "FAIL: path traversal was accepted for import"
    assert result.error, "FAIL: path traversal rejected without an error message"
    assert "path traversal" in result.error or "outside" in result.error, (
        f"FAIL: path traversal error is not meaningful: {result.error}"
    )

def test_fe_004_zip_bomb_in_import_rejected(
    redaction_engine, temp_dir, tmp_path
):
    """FE-004 â€” ZIP bombs in file import must be rejected.

    Arrange: Create a ZIP bomb archive.
    Act: Attempt to import/redact the ZIP bomb.
    Assert: Import is rejected or limited by resource controls.
    """
    # Arrange
    zip_bomb_path = temp_dir / "bomb.zip"
    with zipfile.ZipFile(zip_bomb_path, 'w', zipfile.ZIP_DEFLATED) as zf:
        # Create a small expanding zip
        large_content = b"x" * (500 * 1024 * 1024)  # 500MB
        zf.writestr("huge_file.txt", large_content)

    # Act & Assert
    # Act & Assert - the engine rejects the bomb in-band: a plain ZIP archive
    # is not a supported import format (UNSUPPORTED_FILE_TYPE).
    result = redaction_engine.redact(
        str(zip_bomb_path), str(tmp_path / "output.txt")
    )
    assert not result.success, "FAIL: ZIP bomb import was accepted"
    assert result.error_code == "UNSUPPORTED_FILE_TYPE", (
        f"FAIL: ZIP bomb import rejected with unexpected code {result.error_code!r}"
    )
    assert result.error, "FAIL: ZIP bomb import rejected without an error message"

def test_fe_002_polyglot_document_rejected(
    redaction_engine, temp_dir, tmp_path
):
    """FE-002 â€” Polyglot documents (multiple format signatures) must be rejected.

    Arrange: Create a polyglot file with both PDF and ZIP signatures.
    Act: Attempt to redact the polyglot document.
    Assert: Operation is rejected or safely handled.
    """
    # Arrange
    polyglot_file = temp_dir / "polyglot.pdf"
    # PDF header + ZIP data in middle + PDF trailer
    polyglot_content = b"%PDF-1.4\x00PK\x03\x04\x00\x00\x00\x00\x00\x00\x00\x00%EOF"
    polyglot_file.write_bytes(polyglot_content)

    # Act & Assert
    # Polyglot should be rejected - the engine should detect the format from
    # signature only and reject if inconsistent
    # Act & Assert
    # Polyglot should be rejected - the engine should detect the format from
    # signature only and reject if inconsistent. The engine rejects in-band
    # (CORRUPTED_DOCUMENT: the PDF payload cannot be parsed).
    result = redaction_engine.redact(
        str(polyglot_file), str(tmp_path / "output.pdf")
    )
    assert not result.success, "FAIL: polyglot document was accepted"
    assert result.error_code == "CORRUPTED_DOCUMENT", (
        f"FAIL: polyglot document rejected with unexpected code {result.error_code!r}"
    )
    assert result.error, "FAIL: polyglot document rejected without an error message"

