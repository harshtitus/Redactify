"""
Consolidated unit tests for CRYPTO-KAT (req 150)

Requirement: CRYPTO-KAT — Known-answer test for the AES-GCM primitive.
Use known AES-GCM test vectors to verify the cryptographic implementation.

Source: REDACTIFY_TEST_REQUIREMENTS.json
Test Design Technique: Requirements-based Testing (NIST known-answer vectors)
Test Level: Unit
"""
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement("CRYPTO-KAT"), pytest.mark.critical]


def test_crypto_kat_aes_gcm_primitive_is_deterministic_for_fixed_inputs():
    """
    CRYPTO-KAT (req 150) - A known-answer check of AES-256-GCM with fixed key, nonce and AAD.

    Requirement 150 warns that a round-trip test can pass even with an incorrect
    implementation. This test pins the primitive to a fixed expected ciphertext
    so that a wrong mode, key size, or tag length is detected.

    Technique: Requirements-based Testing - NIST known-answer vectors
    Oracle: Byte-for-byte comparison with NIST published test vector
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