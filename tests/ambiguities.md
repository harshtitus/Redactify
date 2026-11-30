# Ambiguities and Unresolved Questions

This document tracks ambiguities found in the REDACTIFY_TEST_REQUIREMENTS.md that affect test design and implementation.

## RED-007: Word Boundary Default Behavior

**Ambiguity**: Whether word boundary matching is enabled by default or must be explicitly configured.

**Impact**: Tests for word boundary behavior may fail if the default behavior differs from test assumptions.

**Test Strategy**: Tests cover both explicit word_boundary=True and word_boundary=False cases. The default behavior should be documented in implementation.

**Resolution Needed**: Implementation must document and implement clear default behavior for word boundaries.

---

## RED-011: "Extremely Long Rule" Limits

**Ambiguity**: What constitutes "extremely long" and what are the specific resource limits?

**Impact**: Test RED-011 uses 10,000 characters, but actual limits may differ.

**Test Strategy**: Test uses 10,000 characters as a reasonable "extremely long" value. Implementation should define actual limits.

**Resolution Needed**: Implementation should specify maximum pattern length and resource limits.

---

## RED-REGEX-003: ReDoS Protection Specifics

**Ambiguity**: What specific ReDoS protection mechanisms are required? Timeout values? Match limits?

**Impact**: Tests verify protection exists but don't specify exact timeout values.

**Test Strategy**: Tests use 2-second timeout threshold. Implementation should document actual timeout and limits.

**Resolution Needed**: Implementation must specify ReDoS protection parameters (timeout, max matches, backtracking limits).

---

## PII/Financial/Credential Preset Patterns

**Ambiguity**: Exact regex patterns for built-in presets are not specified in requirements.

**Impact**: Tests use representative patterns but actual implementation may use different patterns.

**Test Strategy**: Tests use commonly accepted patterns for SSN, email, credit cards, etc. Implementation may differ.

**Resolution Needed**: Implementation should document exact patterns used for each preset, or provide configuration.

---

## PDF-002/005: "True PDF Redaction" Verification

**Ambiguity**: What exactly constitutes "true redaction" vs. visual overlay? How to verify programmatically?

**Impact**: Tests use pypdf text extraction to verify no text remains, but some PDFs may have text in images/fonts.

**Test Strategy**: Tests extract text with pypdf and verify sensitive values absent. This may not catch all cases (e.g., vector graphics, embedded fonts).

**Resolution Needed**: Implementation should specify redaction approach (text removal, image replacement, etc.) and verification method.

---

## REC-002: AES-256-GCM Implementation Details

**Ambiguity**: What cryptographic library is used? What are the exact KDF parameters (iterations, algorithm)?

**Impact**: Tests verify structure but not specific library or iteration count.

**Test Strategy**: Tests check for salt, nonce, ciphertext, tag structure and proper lengths. Implementation should document library and parameters.

**Resolution Needed**: Implementation must document cryptographic library, KDF algorithm, iteration count, and verify against known test vectors.

---

## CRY-007/008: Key/Password Storage Scope

**Ambiguity**: What exactly constitutes "storage"? Runtime memory? Config files? Logs?

**Impact**: Tests verify keys/passwords not in plaintext in recovery packages or logs, but runtime memory analysis is out of scope.

**Test Strategy**: Tests check recovery package contents, logs, and config files for plaintext secrets. Memory analysis requires source review.

**Resolution Needed**: Implementation should document threat model for key/password handling (memory, disk, logs).

---

## NETWORK_ISOLATION: "No Network Dependencies"

**Ambiguity**: What constitutes a network dependency? Update checks? Telemetry? OCR services?

**Impact**: Tests verify no network calls during redaction, but some features may legitimately need network (updates).

**Test Strategy**: Tests verify redaction workflow works offline. Implementation should document which features require network.

**Resolution Needed**: Implementation should specify which operations require network and which must work offline.

---

## TAURI_CAPABILITY: Least Privilege Assessment

**Ambiguity**: What specific Tauri capabilities are considered "unnecessary"?

**Impact**: Tests verify conservative defaults but don't define exact capability matrix.

**Test Strategy**: Tests check that network/shell are disabled by default. Implementation should document required capabilities per feature.

**Resolution Needed**: Implementation should document capability requirements per feature and justify each.

---

## ZIPBOMB: Resource Limits

**Ambiguity**: What are the specific limits for ZIP bomb protection? Max decompression ratio? Max file count?

**Impact**: Tests verify protection exists but don't specify exact limits.

**Test Strategy**: Tests create a ZIP bomb and verify it doesn't hang/exhaust resources. Implementation should document limits.

**Resolution Needed**: Implementation must specify decompression limits (max size, max ratio, max files, timeout).

---

## DETERMINISM: Cryptographic Nonces/Salts

**Ambiguity**: The requirement says "Cryptographic outputs may differ because secure random nonces/salts are expected" but doesn't specify what should be deterministic.

**Impact**: Tests verify redaction pattern determinism but not cryptographic output determinism.

**Test Strategy**: Tests verify redaction positions and content are deterministic. Crypto outputs (recovery packages) are expected to differ.

**Resolution Needed**: Implementation should clarify determinism expectations for different operations.

---

## REPLACEMENT: Replacement Modes

**Ambiguity**: What replacement modes are required? Character replacement? Fixed string? Type-based? Hash-based?

**Impact**: Tests cover character, fixed, type, and hash modes but implementation may only support some.

**Test Strategy**: Tests implement multiple modes. Implementation should document supported modes.

**Resolution Needed**: Implementation should specify which replacement modes are supported.

---

## INDEPENDENT_VERIFICATION: Scope

**Ambiguity**: For which formats is independent verification required/practical?

**Impact**: Tests implement independent verification for text/JSON, but PDF/DOCX require external libraries.

**Test Strategy**: Tests use pypdf, python-docx, openpyxl for independent verification where practical. Some formats may not have good independent libraries.

**Resolution Needed**: Implementation should specify which formats require independent verification and acceptable libraries.

---

## LOG-001: Log Content Scope

**Ambiguity**: What log levels/formats are covered? Structured logs? Debug vs production?

**Impact**: Tests check mock logs but real implementation may use different logging framework.

**Test Strategy**: Tests verify no sensitive data in mock log entries. Implementation should specify logging framework and levels.

**Resolution Needed**: Implementation should document logging framework, levels, and sensitive data handling.

---

## REC-003: Recovery Correctness - "Exact" vs "Semantic"

**Ambiguity**: Does recovery require exact byte-for-byte reconstruction or semantic equivalence?

**Impact**: Tests verify exact content match. Some formats (PDF) may not support exact reconstruction.

**Test Strategy**: Tests verify exact text match. Implementation should document recovery fidelity per format.

**Resolution Needed**: Implementation should specify recovery fidelity expectations per format.

---

## CRY-006: Wrong Password - "Partial Plaintext Recovery"

**Ambiguity**: What constitutes "partial plaintext recovery"? Single block? Metadata?

**Impact**: Tests verify complete failure but don't test partial scenarios.

**Test Strategy**: Tests verify recovery fails completely with wrong password. Implementation should ensure all-or-nothing decryption.

**Resolution Needed**: Implementation should specify that AES-GCM authentication failure must reveal nothing.

---

## FS-002: "Default No Overwrite" - What is Default?

**Ambiguity**: What is the default output behavior? Same name with suffix? Different directory?

**Impact**: Tests verify original not overwritten but don't specify output naming convention.

**Test Strategy**: Tests verify original file unchanged. Implementation should document output naming.

**Resolution Needed**: Implementation should specify default output behavior and overwrite protection.

---

## OCR-004: OCR Residual Scan - Confidence Threshold

**Ambiguity**: What OCR confidence threshold triggers redaction? What about low-confidence detections?

**Impact**: Tests verify no residual text detected but don't specify confidence handling.

**Test Strategy**: Tests verify zero residual detections. Implementation should document confidence thresholds.

**Resolution Needed**: Implementation should specify OCR confidence thresholds for redaction vs. warning.

---

## META-001: Metadata Sanitisation Scope

**Ambiguity**: Which metadata fields are sanitized? Author? Timestamps? GPS? Custom properties?

**Impact**: Tests check for sensitive data in metadata but don't specify exact fields.

**Test Strategy**: Tests verify common metadata fields don't contain sensitive data. Implementation should document metadata fields processed.

**Resolution Needed**: Implementation should document metadata fields sanitized per format.