"""
Unit tests for Recovery Mapping (REC-001 through REC-007).

These tests verify recovery mapping functionality as specified
in REDACTIFY_TEST_REQUIREMENTS.md sections 68-74.

Requirement IDs covered:
- REC-001: Mapping Creation
- REC-002: Recovery Mapping Encryption (CRITICAL)
- REC-003: Recovery
- REC-004: Wrong Password
- REC-005: Tampered Recovery Package
- REC-006: Tampered Redacted Document
- REC-007: Recovery Package Replay
"""

import pytest
import json
from typing import Any
from typing import Any
import base64

from redactify.recovery import read_recovery_file


pytestmark = [pytest.mark.unit]
# =============================================================================
# Mock Recovery Engine
# =============================================================================
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning
# =============================================================================

# =============================================================================
# Test Fixtures
# =============================================================================

@pytest.fixture
def recovery_engine(redaction_engine):
    """Adapter bound to the real Redactify implementation."""
    return redaction_engine

@pytest.fixture
def temp_text_file(temp_dir):
    """Create a temporary text file for testing."""
    def _create(content):
        file_path = temp_dir / "test_input.txt"
        # newline="" keeps the bytes identical to ``content``.
        file_path.write_text(content, encoding="utf-8", newline="")
        return file_path
    return _create

@pytest.fixture
def temp_output_file(temp_dir):
    """Create a temporary output file path."""
    return temp_dir / "test_output.txt"

@pytest.fixture
def temp_recovery_file(temp_dir):
    """Create a temporary recovery package path."""
    return temp_dir / "test.recovery"

# =============================================================================
# REC-001: Mapping Creation
# =============================================================================

@pytest.mark.requirement("REC-001")
@pytest.mark.critical
def test_rec_001_mapping_creation(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-001 — Mapping Creation
    
    After redaction: Verify an optional recovery package can be created.
    """
    # Arrange
    input_content = "SSN: FAKE_SSN_123-45-6789 and Email: synthetic@example.invalid"
    input_file = temp_text_file(input_content)
    
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    recovery_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    # Act
    result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="testpass123")
    
    # Assert
    assert result.success
    assert result.recovery_package_path is not None
    assert result.recovery_package_path.exists()

    # Verify the container header exposes everything needed to decrypt it.
    import json
    package = json.loads(result.recovery_package_path.read_text(encoding="utf-8"))
    assert "version" in package
    assert "salt" in package
    assert "nonce" in package
    assert "ciphertext" in package
    assert "tag" in package
    assert "document_hash" in package

    # The mapping lives inside the encrypted payload, not in the header, so it
    # must be checked by decrypting rather than by parsing the ciphertext.
    payload = read_recovery_file(result.recovery_package_path, "testpass123")
    assert payload.entries, "recovery payload should contain a redaction mapping"
    assert len(payload.entries) == result.replacement_count, (
        f"expected {result.replacement_count} mapping entries, "
        f"got {len(payload.entries)}"
    )
    assert payload.original_sha256, "payload must record the original hash"
    assert payload.redacted_sha256, "payload must record the redacted hash"

# =============================================================================
# REC-002: Recovery Mapping Encryption (CRITICAL)
# =============================================================================

@pytest.mark.requirement("REC-002")
@pytest.mark.critical
def test_rec_002_recovery_mapping_encryption(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-002 — Recovery Mapping Encryption (CRITICAL)
    
    Inspect the recovery package. Verify:
    - Original sensitive values are not stored as plaintext.
    - Password is not stored.
    - Encryption key is not stored.
    - AES-256-GCM is used where required.
    """
    # Arrange
    input_content = "SSN: FAKE_SSN_123-45-6789 and API Key: TEST_SECRET_ALPHA"
    input_file = temp_text_file(input_content)
    
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    recovery_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    
    # Act
    result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="StrongPassword123!")
    
    # Assert
    assert result.success
    assert result.recovery_package_path is not None
    
    # INSPECT the recovery package
    package = json.loads(result.recovery_package_path.read_text(encoding="utf-8"))
    package_str = json.dumps(package)
    
    # CRITICAL: Original sensitive values MUST NOT appear in plaintext
    assert "FAKE_SSN_123-45-6789" not in package_str, "SSN found in plaintext in recovery package!"
    assert "TEST_SECRET_ALPHA" not in package_str, "API key found in plaintext in recovery package!"
    
    # CRITICAL: Password MUST NOT be stored
    assert "StrongPassword123!" not in package_str, "Password found in recovery package!"
    
    # CRITICAL: Encryption key MUST NOT be stored
    # (We can't directly test for derived key, but we can verify structure)
    
    # CRITICAL: AES-256-GCM structure must be present
    assert "salt" in package, "Missing salt - not using proper KDF"
    assert "nonce" in package, "Missing nonce - not using AES-GCM"
    assert "tag" in package, "Missing authentication tag - not using AES-GCM"
    assert "ciphertext" in package, "Missing ciphertext"
    
    # Verify salt is present and looks random (base64 encoded)
    salt = base64.b64decode(package["salt"])
    assert len(salt) >= 16, "Salt too short"
    
    # Verify nonce is present (12 bytes for AES-GCM)
    nonce = base64.b64decode(package["nonce"])
    assert len(nonce) == 12, "Nonce must be 12 bytes for AES-GCM"
    
    # Verify tag is present (16 bytes for AES-GCM)
    tag = base64.b64decode(package["tag"])
    assert len(tag) == 16, "Tag must be 16 bytes for AES-GCM"

@pytest.mark.requirement("REC-002")
@pytest.mark.critical
def test_rec_002_nonce_uniqueness(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-002 / CRY-002 — Verify nonces are unique across multiple packages.
    
    A nonce MUST NOT be reused with the same AES-GCM key.
    """
    # Arrange
    input_content = "Secret: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(input_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    nonces = []
    
    # Act - Create multiple recovery packages with same password
    for i in range(5):
        output = temp_output_file.with_suffix(f".{i}.txt")
        recovery = temp_recovery_file.with_suffix(f".{i}.recovery")
        result = recovery_engine.redact(input_file, output, create_recovery=True, password="same_password")
        
        assert result.success
        package = json.loads(result.recovery_package_path.read_text(encoding="utf-8"))
        nonce = base64.b64decode(package["nonce"])
        nonces.append(nonce)
    
    # Assert - All nonces must be unique
    assert len(set(nonces)) == len(nonces), "Nonce reuse detected! This is a CRITICAL security vulnerability."

@pytest.mark.requirement("REC-002")
@pytest.mark.critical
def test_rec_002_salt_uniqueness(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-002 / CRY-003 — Verify salts are unique across multiple encryptions.
    """
    # Arrange
    input_content = "Secret: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(input_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    salts = []
    
    # Act
    for i in range(5):
        output = temp_output_file.with_suffix(f".{i}.txt")
        recovery = temp_recovery_file.with_suffix(f".{i}.recovery")
        result = recovery_engine.redact(input_file, output, create_recovery=True, password="same_password")
        
        assert result.success
        package = json.loads(result.recovery_package_path.read_text(encoding="utf-8"))
        salt = base64.b64decode(package["salt"])
        salts.append(salt)
    
    # Assert - All salts should be unique
    assert len(set(salts)) == len(salts), "Salt reuse detected!"

# =============================================================================
# REC-003: Recovery
# =============================================================================

@pytest.mark.requirement("REC-003")
def test_rec_003_recovery_success(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-003 — Recovery
    
    Given redacted document and recovery package, verify reconstruction succeeds.
    """
    # Arrange
    original_content = "SSN: FAKE_SSN_123-45-6789 and Email: synthetic@example.invalid and Key: TEST_SECRET_ALPHA"
    input_file = temp_text_file(original_content)
    
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    recovery_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    recovery_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    
    # Redact with recovery
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="recoverypass")
    
    assert redact_result.success
    assert redact_result.recovery_package_path is not None
    
    # Act - Recover
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        redact_result.recovery_package_path,
        "recoverypass",
        recovered_file
    )
    
    # Assert
    assert recover_result.success
    recovered_content = recovered_file.read_text(encoding="utf-8")
    assert recovered_content == original_content, "Recovery did not produce original content"

@pytest.mark.requirement("REC-003")
def test_rec_003_recovery_preserves_structure(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-003 — Recovery preserves document structure.
    """
    # Arrange
    original_content = """Line 1: Public info
Line 2: SSN FAKE_SSN_123-45-6789
Line 3: More public info
Line 4: Email synthetic@example.invalid
Line 5: End"""
    input_file = temp_text_file(original_content)
    
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    recovery_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="pass")
    
    # Act
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        redact_result.recovery_package_path,
        "pass",
        recovered_file
    )
    
    # Assert
    assert recover_result.success
    recovered_content = recovered_file.read_text(encoding="utf-8")
    assert recovered_content == original_content

# =============================================================================
# REC-004: Wrong Password
# =============================================================================

@pytest.mark.requirement("REC-004")
@pytest.mark.critical
def test_rec_004_wrong_password(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-004 — Wrong Password (CRITICAL)
    
    Attempt recovery using an incorrect password.
    Expected: No sensitive information should be disclosed.
    """
    # Arrange
    original_content = "SSN: FAKE_SSN_123-45-6789 and Secret: TEST_SECRET_ALPHA"
    input_file = temp_text_file(original_content)
    
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    recovery_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="correct_password")
    
    assert redact_result.success
    
    # Act - Try recovery with WRONG password
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        redact_result.recovery_package_path,
        "wrong_password",  # WRONG password
        recovered_file
    )
    
    # Assert
    assert not recover_result.success, "Recovery should FAIL with wrong password"
    assert recover_result.error is not None
    
    # CRITICAL: No sensitive information should be disclosed
    # The recovery should fail completely, not partially recover
    if recovered_file.exists():
        recovered_content = recovered_file.read_text(encoding="utf-8")
        assert "FAKE_SSN_123-45-6789" not in recovered_content, "Sensitive data disclosed with wrong password!"
        assert "TEST_SECRET_ALPHA" not in recovered_content, "Sensitive data disclosed with wrong password!"

# =============================================================================
# REC-005: Tampered Recovery Package
# =============================================================================

@pytest.mark.requirement("REC-005")
@pytest.mark.critical
def test_rec_005_tampered_ciphertext(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-005 — Tampered Recovery Package: Ciphertext
    
    Modify ciphertext. Expected: Recovery fails safely.
    """
    # Arrange
    original_content = "Secret: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(original_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="password")
    assert redact_result.success
    
    # Tamper with ciphertext
    import json
    package = json.loads(redact_result.recovery_package_path.read_text(encoding="utf-8"))
    ciphertext = base64.b64decode(package["ciphertext"])
    # Flip a bit in the ciphertext
    tampered = bytearray(ciphertext)
    tampered[0] ^= 0xFF
    package["ciphertext"] = base64.b64encode(bytes(tampered)).decode()
    
    tampered_package = temp_recovery_file
    tampered_package.write_text(json.dumps(package), encoding="utf-8")
    
    # Act
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        tampered_package,
        "password",
        recovered_file
    )
    
    # Assert
    assert not recover_result.success, "Recovery should fail with tampered ciphertext"

@pytest.mark.requirement("REC-005")
@pytest.mark.critical
def test_rec_005_tampered_auth_tag(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-005 — Tampered Recovery Package: Authentication Tag
    """
    # Arrange
    original_content = "Secret: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(original_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="password")
    assert redact_result.success
    
    # Tamper with authentication tag
    import json
    package = json.loads(redact_result.recovery_package_path.read_text(encoding="utf-8"))
    tag = base64.b64decode(package["tag"])
    tampered = bytearray(tag)
    tampered[0] ^= 0xFF
    package["tag"] = base64.b64encode(bytes(tampered)).decode()
    
    tampered_package = temp_recovery_file
    tampered_package.write_text(json.dumps(package), encoding="utf-8")
    
    # Act
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        tampered_package,
        "password",
        recovered_file
    )
    
    # Assert
    assert not recover_result.success, "Recovery should fail with tampered auth tag"

@pytest.mark.requirement("REC-005")
def test_rec_005_tampered_salt(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-005 — Tampered Recovery Package: Salt
    """
    # Arrange
    original_content = "Secret: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(original_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="password")
    assert redact_result.success
    
    # Tamper with salt
    import json
    package = json.loads(redact_result.recovery_package_path.read_text(encoding="utf-8"))
    salt = base64.b64decode(package["salt"])
    tampered = bytearray(salt)
    tampered[0] ^= 0xFF
    package["salt"] = base64.b64encode(bytes(tampered)).decode()
    
    tampered_package = temp_recovery_file
    tampered_package.write_text(json.dumps(package), encoding="utf-8")
    
    # Act
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        tampered_package,
        "password",
        recovered_file
    )
    
    # Assert
    assert not recover_result.success, "Recovery should fail with tampered salt"

@pytest.mark.requirement("REC-005")
def test_rec_005_tampered_metadata(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-005 — Tampered Recovery Package: Metadata
    """
    # Arrange
    original_content = "Secret: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(original_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="password")
    assert redact_result.success
    
    # Tamper with metadata (version)
    import json
    package = json.loads(redact_result.recovery_package_path.read_text(encoding="utf-8"))
    package["version"] = 999  # Invalid version
    
    tampered_package = temp_recovery_file
    tampered_package.write_text(json.dumps(package), encoding="utf-8")
    
    # Act
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        tampered_package,
        "password",
        recovered_file
    )
    
    # Assert - Should fail or handle gracefully
    assert not recover_result.success or recover_result.error is not None

@pytest.mark.requirement("REC-005")
def test_rec_005_tampered_document_hash(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-005 — Tampered Recovery Package: Document Hash
    """
    # Arrange
    original_content = "Secret: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(original_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="password")
    assert redact_result.success
    
    # Tamper with document hash
    import json
    package = json.loads(redact_result.recovery_package_path.read_text(encoding="utf-8"))
    package["document_hash"] = "tampered_hash_value"
    
    tampered_package = temp_recovery_file
    tampered_package.write_text(json.dumps(package), encoding="utf-8")
    
    # Act
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        tampered_package,
        "password",
        recovered_file
    )
    
    # Assert
    assert not recover_result.success, "Recovery should fail with tampered document hash"
    assert "hash mismatch" in recover_result.error.lower() or "tampered" in recover_result.error.lower()

# =============================================================================
# REC-006: Tampered Redacted Document
# =============================================================================

@pytest.mark.requirement("REC-006")
@pytest.mark.critical
def test_rec_006_tampered_redacted_document(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-006 — Tampered Redacted Document (CRITICAL)
    
    Modify the redacted document before recovery.
    Expected: Recovery should detect document identity/integrity mismatch.
    """
    # Arrange
    original_content = "SSN: FAKE_SSN_123-45-6789 and Email: synthetic@example.invalid"
    input_file = temp_text_file(original_content)
    
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    recovery_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="password")
    assert redact_result.success
    
    # Tamper with redacted document
    tampered_redacted = temp_output_file.with_suffix(".tampered.txt")
    redacted_content = temp_output_file.read_text(encoding="utf-8")
    tampered_content = redacted_content.replace("███████████", "TAMPERED")
    tampered_redacted.write_text(tampered_content, encoding="utf-8")
    
    # Act
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        tampered_redacted,
        redact_result.recovery_package_path,
        "password",
        recovered_file
    )
    
    # Assert
    assert not recover_result.success, "Recovery should fail with tampered redacted document"
    assert "hash mismatch" in recover_result.error.lower() or "integrity" in recover_result.error.lower() or "tampered" in recover_result.error.lower()

# =============================================================================
# REC-007: Recovery Package Replay
# =============================================================================

@pytest.mark.requirement("REC-007")
@pytest.mark.critical
def test_rec_007_recovery_package_replay(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-007 — Recovery Package Replay (CRITICAL)
    
    Attempt to use a recovery package against an unrelated document.
    Expected: Recovery fails.
    """
    # Arrange - Document A
    doc_a_content = "Document A: SSN FAKE_SSN_123-45-6789"
    input_file_a = temp_text_file(doc_a_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    redact_result_a = recovery_engine.redact(input_file_a, temp_output_file, create_recovery=True, password="password")
    assert redact_result_a.success
    
    # Document B (different content)
    doc_b_content = "Document B: Different content entirely"
    input_file_b = temp_text_file(doc_b_content)
    
    # Redact B (without recovery) to get a redacted version
    redact_result_b = recovery_engine.redact(input_file_b, temp_output_file.with_suffix(".b.txt"))
    assert redact_result_b.success
    
    # Act - Try to use Document A's recovery package on Document B's redacted output
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result_b.output_path,  # Document B's redacted output
        redact_result_a.recovery_package_path,  # Document A's recovery package
        "password",
        recovered_file
    )
    
    # Assert
    assert not recover_result.success, "Recovery should fail when replaying package on different document"
    assert "hash mismatch" in recover_result.error.lower() or "mismatch" in recover_result.error.lower()

# =============================================================================
# Additional Recovery Tests
# =============================================================================

@pytest.mark.requirement("REC-003")
def test_rec_003_recovery_without_password_fails(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    Recovery without password should fail.
    """
    input_content = "Secret: FAKE_SSN_123-45-6789"
    input_file = temp_text_file(input_content)
    recovery_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="password")
    
    # Try to recover without password (empty string)
    recovered_file = temp_output_file.with_suffix(".recovered.txt")
    recover_result = recovery_engine.recover(
        redact_result.output_path,
        redact_result.recovery_package_path,
        "",  # Empty password
        recovered_file
    )
    
    assert not recover_result.success

@pytest.mark.requirement("REC-002")
def test_rec_002_plaintext_scan(recovery_engine, temp_text_file, temp_output_file, temp_recovery_file):
    """
    REC-002 / REC-049 — Recovery Mapping Plaintext Scan
    
    Inspect the encrypted recovery file for known sensitive values.
    Expected: Sensitive original values should not appear in plaintext.
    """
    # Arrange
    sensitive_values = [
        "FAKE_SSN_123-45-6789",
        "synthetic@example.invalid",
        "TEST_SECRET_ALPHA",
        "TEST_SECRET_ALPHA",
        "AKIAIOSFODNN7EXAMPLE",
    ]
    input_content = " ".join(sensitive_values)
    input_file = temp_text_file(input_content)
    
    for val in sensitive_values:
        if "@" in val:
            recovery_engine.add_rule({"id": "email", "pattern": val, "case_sensitive": True})
        elif val.startswith("sk_live"):
            recovery_engine.add_rule({"id": "api", "pattern": val, "case_sensitive": True})
        elif val.startswith("AKIA"):
            recovery_engine.add_rule({"id": "aws", "pattern": val, "case_sensitive": True})
        elif "Secret" in val:
            recovery_engine.add_rule({"id": "pwd", "pattern": val, "case_sensitive": True})
        else:
            recovery_engine.add_rule({"id": "ssn", "pattern": val, "case_sensitive": True})
    
    # Act
    redact_result = recovery_engine.redact(input_file, temp_output_file, create_recovery=True, password="scan_test_password")
    
    # Assert
    assert redact_result.success
    
    package_str = redact_result.recovery_package_path.read_text(encoding="utf-8")
    
    # Verify NO sensitive values in plaintext
    for value in sensitive_values:
        assert value not in package_str, \
            f"REC-002/REC-049 FAILED: Sensitive value '{value}' found in plaintext in recovery package!"

# =============================================================================
# Requirement Coverage Map
# =============================================================================

REQUIREMENT_TESTS = {
    "REC-001": [
        "test_rec_001_mapping_creation",
    ],
    "REC-002": [
        "test_rec_002_recovery_mapping_encryption",
        "test_rec_002_nonce_uniqueness",
        "test_rec_002_salt_uniqueness",
        "test_rec_002_plaintext_scan",
    ],
    "REC-003": [
        "test_rec_003_recovery_success",
        "test_rec_003_recovery_preserves_structure",
        "test_rec_003_recovery_without_password_fails",
    ],
    "REC-004": [
        "test_rec_004_wrong_password",
    ],
    "REC-005": [
        "test_rec_005_tampered_ciphertext",
        "test_rec_005_tampered_auth_tag",
        "test_rec_005_tampered_salt",
        "test_rec_005_tampered_metadata",
        "test_rec_005_tampered_document_hash",
    ],
    "REC-006": [
        "test_rec_006_tampered_redacted_document",
    ],
    "REC-007": [
        "test_rec_007_recovery_package_replay",
    ],
}

def get_requirement_coverage():
    return REQUIREMENT_TESTS

if __name__ == "__main__":
    pytest.main([__file__, "-v", "--traceability"])