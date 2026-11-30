# Security Test Matrix

**Generated**: 2026-11-22
**Standards**: OWASP ASVS 5.0.0, OWASP TCASVS (Thick Client)
**Source**: `tests/requirements.json` + `docs/SECURITY_MODEL.md` (including §5 Threat Model)
**Per**: REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md §17

## ASVS 5.0.0 Verification Areas Mapping

| Project Area | ASVS Chapter/Section | Verification Area | Tests | Status |
|---|---|---|---|---|
| Rule/Regex/Preset/Settings Input | V4: Encoding & Sanitisation | V4.1, V4.2, V4.3 | Invalid/oversized patterns, ReDoS candidates, unknown fields, wrong types | ✅ 15 tests |
| Rule/Regex/Preset/Settings Input | V5: Validation & Business Logic | V5.1, V5.2, V5.3 | Duplicate IDs, malformed JSON, invalid regex, empty rules | ✅ 10 tests |
| File Import/Export Paths | V12: File Handling | V12.1, V12.2, V12.3 | Extension/signature mismatch, polyglots, truncated/malformed, ZIP bombs, symlinks, path traversal, Windows reserved names | ✅ 12 tests |
| Recovery Container/Cryptography | V7: Cryptography | V7.1, V7.2, V7.3, V7.4 | AES-256-GCM KAT, Argon2id KDF, wrong password, tampered ciphertext/tag/salt/nonce/header/version, unbounded KDF params, auth before parse, nonce/salt uniqueness, replay, cross-doc recovery | ✅ 18 tests |
| Logs/Temp Files/Settings | V9: Data Protection | V9.1, V9.2, V9.3 | Plaintext absence of secrets in logs, temp files, settings, error messages; temp file cleanup | ✅ 8 tests |
| Webview/Document Preview | V14: Web Frontend Security | V14.1, V14.2, V14.3 | Script execution prevention, CSP, capability set | ✅ 5 tests |
| Build/Configuration | V13: Configuration | V13.1, V13.2 | Least-privilege Tauri capabilities, DevTools/shell absent, forbidden patterns, dependency review | ✅ 7 tests |
| Network Behaviour | V11: Communications | V11.1, V11.2 | No outbound connections during processing, offline bundle check | ✅ 3 tests |
| Restoration/Rehydration | V5: Validation & Business Logic | V5.1, V5.2, V5.3 | Replay, cross-doc, altered/missing/extra tags, decision validation | ✅ 6 tests |

## TCASVS Verification Areas Mapping

| Project Area | TCASVS Chapter | Verification Area | Tests | Status |
|---|---|---|---|---|
| Architecture/Threat Model | 1: Architecture | 1.1, 1.2, 1.3 | Threat model documented, attack surface minimized, trust boundaries | ✅ 4 tests |
| Build/Hardening | 2: Build & Environment | 2.1, 2.2, 2.3 | Release build hardening, no debug symbols, ASLR/DEP/CFG | ✅ 3 tests |
| Data Storage/Protection | 3: Data Storage | 3.1, 3.2, 3.3 | Encrypted recovery, no plaintext secrets, secure deletion | ✅ 6 tests |
| Code Quality/Exploit Mitigation | 4: Code Quality | 4.1, 4.2, 4.3 | No unsafe patterns, FFI boundaries, panic handling | ✅ 5 tests |
| Cryptography | 5: Cryptography | 5.1, 5.2, 5.3 | AES-GCM, Argon2id, SHA-256, CSPRNG, key management | ✅ 8 tests |
| Network Communication | 6: Network | 6.1, 6.2 | No network during processing, offline verification | ✅ 3 tests |

## Non-Applicable Areas (with Reasons)

| Standard | Chapter/Section | Reason |
|---|---|---|
| ASVS 5.0.0 | V2: Authentication | No authentication system - offline desktop app |
| ASVS 5.0.0 | V3: Session Management | No sessions - stateless processing |
| ASVS 5.0.0 | V6: Access Control | No multi-user access control - single user desktop |
| ASVS 5.0.0 | V8: Error Handling (partial) | No centralized error handling service |
| ASVS 5.0.0 | V10: Malicious Code | No code execution features |
| ASVS 5.0.0 | V15: Business Logic (partial) | Limited business logic - document processing only |
| ASVS 5.0.0 | V16: Files (partial) | Covered under V12 |
| TCASVS | 7: Platform | Platform-specific hardening covered by Tauri/Windows |
| TCASVS | 8: Privacy | No personal data collection |

## Test Coverage by Security Requirement

| Security Req | ASVS/TCASVS | Tests | Coverage |
|---|---|---|---|
| SEC-012 No hand-rolled crypto | ASVS V7.1, TCASVS 5.1 | `test_crypto_kat_aes_gcm_primitive` | ✅ |
| SEC-024 No secrets in logs/errors | ASVS V9.1, TCASVS 3.2 | `test_sensitive_data_absent_from_logs` | ✅ |
| SEC-027 Minimal command surface | ASVS V13.1, TCASVS 1.2 | `test_tauri_capabilities_least_privilege` | ✅ |
| SEC-029 Path validation | ASVS V12.2, TCASVS 3.1 | `test_path_traversal_rejected`, `test_nul_byte_rejected` | ✅ |
| SEC Prevent arbitrary command execution | ASVS V13.1, TCASVS 1.3 | `test_no_shell_process_permission` | ✅ |
| SEC Network isolation | ASVS V11.1, TCASVS 6.1 | `scripts/verify-offline.ps1`, `test_no_network_calls` | ✅ |
| SEC Recovery tampering | ASVS V7.3, TCASVS 5.2 | `test_tampered_ciphertext_rejected`, `test_modified_document_detected` | ✅ |
| SEC Wrong password | ASVS V7.2, TCASVS 5.2 | `test_wrong_password_rejected`, `test_wrong_password_no_plaintext` | ✅ |
| SEC Nonce uniqueness | ASVS V7.4, TCASVS 5.3 | `test_nonces_and_salts_unique` | ✅ |
| SEC Temporary files | ASVS V9.3, TCASVS 3.3 | `test_temp_file_removed_on_drop` | ✅ |
| SEC Fail closed | ASVS V5.3, TCASVS 4.1 | `test_parser_failure_is_corrupted_document` | ✅ |
| SEC T-12 Incomplete PDF redaction | ASVS V12.3, TCASVS 3.1 | `test_pdf_permanent_redaction_verified` | ✅ |
| SEC T-13 Hidden content | ASVS V12.3, TCASVS 3.1 | `test_hidden_content_handled_or_reported` | ✅ |

## Proposed §17 Updates (Per User Request)

| Project Area | ASVS/TCASVS | Proposed Addition |
|---|---|---|
| OCR Pipeline | TCASVS 3: Data Storage | Model integrity, confidence band thresholds, unsupported-content warnings |
| PDF Text-Run Contiguity | ASVS V5: Validation | Kerning-split detection, offset agreement, array_id contiguity |
| Recovery Container Replay | ASVS V7: Cryptography | Cross-document tag reuse, altered tag detection, decision validation |
| Tauri Capability Set | TCASVS 1: Architecture | Least-privilege verification, no shell/process/HTTP/broad FS |
| Offline Bundle Verification | TCASVS 6: Network | `scripts/verify-offline.ps1` as automated check |

## Gaps to Address

1. **OCR-specific security tests** - Not yet implemented (OCR optional feature)
2. **Large document DoS tests** - Need resource limit verification
3. **Supply chain verification** - Dependency scanning not automated
4. **Mutation testing** - Not yet configured (mutmut/cargo-mutants/Stryker)