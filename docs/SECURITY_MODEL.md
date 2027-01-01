# Redactify — Security Model

Implemented security controls, informed by the Australian ISM and consistent
with the PRD/TRD wording. This document describes what Redactify **does**; it
does not claim that Redactify is fully secure or ISM-certified.

## 1. Trust boundaries

```text
┌────────────────────────────────────────────────────────────┐
│ Untrusted                                                  │
│   Imported documents (may be malformed or malicious)       │
│   Frontend webview (may be compromised by XSS)             │
├────────────────────────────────────────────────────────────┤
│ Tauri command layer — validation, permission checks        │
├────────────────────────────────────────────────────────────┤
│ Trusted                                                    │
│   Rust core (rule engine, formats, crypto, recovery)       │
│   Controlled local filesystem                              │
└────────────────────────────────────────────────────────────┘
```

Every imported document is treated as potentially malformed or malicious
(spec §3.3). The frontend is treated as untrusted: it may not access the
filesystem directly, execute shell commands, or perform cryptographic
operations (spec §3.2). All sensitive processing occurs in Rust.

## 2. Implemented controls

### 2.1 Desktop runtime and IPC

| Control | Implementation | Verified by |
|---|---|---|
| Least-privilege capability | `capabilities/default.json` grants `core:default`, window set-title/close and the dialog plugin only. No shell, http, process or filesystem permission is granted. | Python source_review capability review; `tauri build` schema validation |
| Exposed command surface | Only the 51 commands listed in `src-tauri/src/lib.rs::run()` (`generate_handler!`; TRD 1.4 §8). | `lib.rs` review |
| Frontend input re-validated in Rust | Every command re-validates paths and payloads; `validate_path` runs again on each call. | `commands::tests::rejects_traversal`, `rejects_nul_byte`, `rejects_path_outside_root` |
| No arbitrary shell execution | The backend starts one program: the system's file manager, by its full path, with the presets folder as its only argument (`open_presets_folder`, D-172). React sends no path or argument, and no shell is used. | `commands::rules::presets_folder` test; the line carries a `source-review: justified` marker the owner approved (2026-12-22) |
| Restrictive CSP | `tauri.conf.json` sets `default-src 'self'`, `object-src 'none'`, `base-uri 'none'`, `form-action 'none'`, `frame-ancestors 'none'`. Prototype pollution is mitigated by `freezePrototype: true`. No `dangerousDisableAssetCspModification`. | Source review; config review |
| Offline operation | Nothing links an HTTP client. CSP `connect-src` permits only `self`, `ipc:` and `http://ipc.localhost`. | `scripts/verify-offline.ps1`; network-activity review |

### 2.2 Filesystem security

| Control | Implementation | Verified by |
|---|---|---|
| Path validation | `commands::validate_path` / `validate_output_path` reject `..` traversal components and NUL bytes. They also refuse every path outside the folder the user chose in the native picker (`choose_work_folder`, held in `session.allowed_root`), and every path at all until one is chosen (D-179). Reference list import, preset import and export go through the same check. | `commands::tests`, `commands::rules`, `commands::reference` |
| No unintended overwrite | Output paths are validated separately; writing over the open input document is refused. | `engine::pipeline::tests::writing_over_the_input_is_refused` |
| Temporary files | Created through `tempfile`; the storage layer removes them on drop. | `storage::tests::temp_file_is_removed_on_drop` |
| File signature validation | Detection uses leading-byte signatures, not extensions alone (PRD 5.2). | `formats::text::tests::rejects_binary_content`; registry tests |
| Input size limits | A 512 MB ceiling applies to both redaction (`PipelineOptions::max_file_bytes`) and scanning; scanning enforces it directly so a hostile oversized file cannot be read into memory before any job starts. | `engine::pipeline` size check; `commands::redaction::scan_document_impl` |
| Archive resource limits | Untrusted ZIP/OOXML containers are capped at 8 192 members and 256 MB decompressed per member (`formats::check_member_count`, `read_member_bounded`); PDF streams and image files are bounded by the same per-object ceiling during verification. Exceeding a limit refuses the input (`ResourceLimitExceeded`) and verification fails closed rather than scanning a partial listing. | `formats::security_limits_tests`; `verification` raw-content error path |
| Image dimension limits | A 100-megapixel cap is checked from the DECLARED header dimensions before any pixel buffer is allocated, so a header-only decompression bomb is refused without decoding. | `image::tests::an_oversized_declared_image_is_refused_before_decode`, `within_pixel_limit_boundary` |

### 2.3 Cryptography

| Control | Implementation | Verified by |
|---|---|---|
| Primitive provenance | `aes-gcm` 0.10, `argon2` 0.5, `sha2` 0.10. No primitive is hand-rolled. | `crypto::tests::sha256_matches_known_vector` |
| Encryption | AES-256-GCM, 256-bit key, 96-bit nonce, authenticated encryption. Authentication happens before any plaintext is parsed. | `crypto::tests::tampered_ciphertext_is_rejected`, `wrong_password_is_rejected_without_plaintext` |
| Key derivation | Argon2id with versioned parameters recorded in the container header (time cost, memory cost, parallelism). Unique 16-byte salt per container. | `crypto::tests::nonces_and_salts_are_unique` |
| Password handling | The password is never stored, never logged, never returned over IPC. An empty password is refused at the command layer. | `commands::recovery::tests::empty_password_is_refused`, `crypto::tests::empty_password_is_refused` |
| Key/secret zeroisation | `zeroize` for derived keys and decrypted buffers. | Source review |
| Constant-time comparison | `subtle` for equality checks on secrets. | Source review |

### 2.4 Data confidentiality

| Control | Implementation | Verified by |
|---|---|---|
| No matched values in logs | Log calls never receive document text, matched values, passwords or keys. | `check_sensitive_data_in_logs` (pytest source_review) |
| No private key material in source | PEM headers in Rust source are `concat!()` fragments so detection patterns cannot be mistaken for keys. | `test_hardcoded_no_private_key_material_anywhere` |
| Minimal IPC payloads | The preview contains segment metadata only, deliberately without original values (D-14). Errors carry a code and a safe message; OS IO messages are discarded because they may contain paths. | Command tests; `error.rs` review |
| No secret fields in settings | `Settings` has no field that could hold a password, key or document value. | `storage::tests::settings_has_no_secret_fields` |

### 2.5 Fail-closed behaviour

When uncertain whether a document can be safely sanitised, Redactify fails
closed (spec §49):

- a structured adapter whose parser fails reports `CORRUPTED_DOCUMENT`, never
  a text fallback that would claim success;
- a recovery file whose stored redacted-document hash differs from the
  selected document stops by default (`RecoveryHashMismatch`);
- verification cannot succeed for an unreadable output
  (`verification::tests::unreadable_output_is_not_verified`);
- unsupported content produces an explicit warning rather than being silently
  skipped.

## 3. Residual risks

See section §5 and `docs/FINAL_IMPLEMENTATION_REPORT.md` for the
"Remaining risks".

---

## 4. Security Policy

### Supported versions

| Version | Supported |
|---|---|
| 0.1.x | Yes |

### Reporting a vulnerability

Report suspected vulnerabilities privately to the maintainer. Do not open a
public issue for a security report.

Please include:

- the version and build of Redactify;
- the steps to reproduce;
- the affected component (frontend, Rust core, recovery container, packaging);
- any document or recovery file that reproduces the issue (synthetic data
  only — never attach real confidential material).

### Security commitments

Redactify implements selected security controls informed by the Australian
Information Security Manual (ISM), consistent with the PRD and TRD wording.
Redactify does not claim to be fully secure, ISM-certified or
government-certified. See `docs/SECURITY_MODEL.md` for the implemented
controls and §5 below for the threat model.

Key commitments:

- All document processing happens locally. No cloud service, remote API,
  online OCR or telemetry is used.
- All cryptographic operations occur in Rust using AES-256-GCM, Argon2id and
  SHA-256 from maintained libraries. No primitive is hand-rolled.
- Recovery containers are authenticated-encrypted; authentication happens
  before any plaintext is parsed.
- Matched sensitive values are never written to logs, error messages or the
  frontend.
- Every path is validated in Rust; the frontend holds no filesystem
  permission.

### Verification

Security-relevant automated tests cover path traversal, malformed documents,
recovery tampering, wrong passwords, nonce uniqueness, sensitive logging,
temporary files, incomplete PDF redaction and hidden content. Run them with
the commands in `README.md`.

---

## 5. Threat Model

### 5.1 Scope and assumptions

- Single-user Windows 10/11 desktop application, running entirely offline.
- The user is authorised to redact the documents they open.
- An attacker controls document content (a malicious or malformed file may be
  imported) and may compromise the frontend webview, but not the operating
  system or the Rust core.
- The attacker does not have the user's recovery password.

### 5.2 Threats and mitigations

| ID | Threat | Impact | Mitigation | Verification |
|---|---|---|---|---|
| T-01 | Path traversal: a crafted path or document path component escapes the authorised directory | Arbitrary file read/write | `validate_path` / `validate_output_path` reject `..` and NUL bytes on every command; outside-root paths only when a root is set, which the shipped app never does | `commands::tests::rejects_traversal`, `rejects_nul_byte`, `rejects_path_outside_root` |
| T-02 | Malformed document exploits the format parser | Memory unsafety, arbitrary code execution | Rust (memory-safe) parsers; a parser failure is reported as `CorruptedDocument`, never a text fallback | `tests/fixtures/malicious/` regression corpus; registry tests |
| T-03 | Decompression bomb (deeply nested or oversized ZIP/DOCX/XLSX/PPTX) | Resource exhaustion, denial of service | Bounded resource usage and configured size limits (`ResourceLimitExceeded`); ZIP structure validated before parsing | Malformed-file tests; `tests/fixtures/malicious/` |
| T-04 | Invalid JSON imported as rules, presets or settings | Unsafe configuration, disabled security controls | Every imported JSON is validated against a versioned schema; incompatible schemas are rejected safely; `validate_settings` refuses a value that would weaken a security control | `commands::rules::tests`, `commands::settings::tests`, `formats::json_format::tests::invalid_json_is_rejected` |
| T-05 | Invalid regular expression in a user rule | Parser crash, catastrophic backtracking | `regex` crate (linear-time guarantee); a non-compiling rule is rejected as `RegexError` before any rule is stored | `commands::rules::tests::rejects_a_regex_that_does_not_compile`, `engine::matcher::tests::invalid_regex_is_reported` |
| T-06 | Tampered recovery container (modified ciphertext, hash or header) | Restoration into wrong positions, corrupted original | AES-256-GCM authentication before plaintext parsing; hash mismatch stops recovery by default | `crypto::tests::tampered_ciphertext_is_rejected`, `recovery::tests::modified_document_is_detected` |
| T-07 | Wrong password against a recovery file | Plaintext disclosure under brute force | Argon2id (memory-hard); authentication fails before any document is touched; no plaintext is returned | `recovery::tests::wrong_password_is_rejected`, `crypto::tests::wrong_password_is_rejected_without_plaintext` |
| T-08 | Nonce or salt reuse across containers | Distinguishability, weakened AEAD | Cryptographically secure unique nonce (12 B) and salt (16 B) per container | `crypto::tests::nonces_and_salts_are_unique` |
| T-09 | Sensitive values in logs | Disclosure of redacted material | Logs never receive source text, matched values, passwords or keys | `check_sensitive_data_in_logs` |
| T-10 | Temporary sensitive files left on disk | Recovery of "deleted" material | `tempfile`; removal on drop | `storage::tests::temp_file_is_removed_on_drop` |
| T-11 | Unexpected network activity exfiltrates documents | Disclosure of sensitive documents offline | No HTTP client linked; CSP `connect-src` restricted to IPC; no telemetry | `scripts/verify-offline.ps1`; network-activity review |
| T-12 | Incomplete PDF redaction (hidden text, overlays, extractable originals) | Sensitive content survives in output | Redaction rewrites/removes matched bytes in place, never a visual overlay; verification re-opens the output and re-runs the rules | `formats::pdf::tests`, `verification::tests`; real-document e2e probes |
| T-13 | Hidden content in Office/HTML documents (scripts, comments, embedded objects) | Sensitive content survives in output | Adapters scan hidden content where detectable; sanitisation removes scripts/comments when asked; unsupported content produces a warning, never a silent skip | `formats::html::tests`, `formats::docx::tests`; unsupported-content warnings |
| T-14 | Arbitrary command execution from the frontend | Full system compromise | Capability system grants no shell/process permission; React cannot invoke one | Capability review; `tauri build` schema validation |
| T-15 | Prototype pollution / XSS in the webview | Compromised frontend, IPC abuse | Restrictive CSP, `freezePrototype`, no remote content | Source review; config review |
| T-16 | Frontend sends a forged IPC payload to disable a control | Weakened security | Input re-validated in Rust; settings validated before persisting | `commands::settings::tests` |

### 5.3 Out of scope

- Compromise of the operating system or another application.
- Physical access to the machine while the application is running.
- Brute-force recovery of a strong password protected by Argon2id (see
  `FINAL_IMPLEMENTATION_REPORT.md` "Known limitations").
- Semantic PII detection: pattern-based detection is a detection aid, and the
  PRD is explicit that it produces both false positives and false negatives.

### 5.4 Attack surface

The complete attack surface is:

- 51 Tauri commands (`src-tauri/src/lib.rs`);
- the document parsers for TXT, CSV, JSON, Markdown, HTML, PDF, DOCX, XLSX,
  PPTX, TIFF, JPEG, PNG;
- the `.rcpt` recovery container parser;
- the settings/rules/presets JSON files in the OS configuration directory.

Nothing else accepts untrusted input. The frontend grants no filesystem,
shell, process or HTTP permission.

### 5.5 Residual risks

1. PDF verification re-extracts text and re-runs the rules; content the rules
   do not describe (for example text inside an unsupported embedded object) is
   reported as a warning rather than verified.
2. The OCR engine is on by default (`ocr` Cargo feature) and can be left out
   of a build; a build without it reports
   scanned PDFs as unsupported rather than pretending to redact them.
3. UI-level WebDriver E2E is a documented limitation; E2E coverage runs the
   Rust real-document probes through the full pipeline.
