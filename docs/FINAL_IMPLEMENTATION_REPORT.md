# Redactify — Final Implementation Report

## Build version

- Version: 1.0.0
- Target platform: Windows 10/11 desktop (Tauri 2, WebView2)

## Implemented features

The processing backend is a reusable Rust library (`redactify_lib`) organised
into four layers — application service, job orchestration, redaction engine +
format adapters, verification + recovery — exposed to the GUI through typed
Tauri commands that are thin wrappers over `redactify_lib::service`. The
layering, the service contract and the path to a future CLI or local API are
documented in `docs/ARCHITECTURE.md`.

- Document selection through the system file picker, with path validation and
  metadata inspection.
- Rule engine independent of format adapters: literal, phrase and
  regular-expression matching, case sensitivity, whole-word matching, Unicode
  (NFC/NFD alternation for literal patterns), overlap resolution with
  deterministic precedence, priority, enabled/disabled state, categories,
  value-group rules.
- Built-in presets (Personally Identifiable Information, Financial,
  Credentials) as versioned data, plus custom rules and custom presets with
  persistence.
- Replacement modes: `Fixed` (`[RDT]` default since 2026-11-28, previously `[REDACTED]`; configurable), `Labelled`
  (`[RDT-<LABEL>-<NNNN>]`, per-document unique numbering) and `Blank`
  (space fill, PDF default).
- Reversible redaction: sanitised output plus an encrypted `.rcpt`
  recovery container (AES-256-GCM, Argon2id, SHA-256), with password-protected
  restoration, integrity verification and fail-closed hash comparison.
- Irreversible redaction: no recovery mapping, explicit warning that
  restoration is unavailable.
- Output verification: the output is re-opened and the rules re-run; residual
  content fails the job.
- PDF processing: text and scanned content distinguished, permanent redaction
  by rewriting/removing matched bytes in place (never a visual overlay),
  metadata sanitisation, unsupported-content warnings. Verified on a real
  19-page PDF: `guidelines` (21 occurrences) and `total` (4) are no longer
  extractable by any extractor after redaction (decision D-18).
- Office document processing for DOCX, XLSX and PPTX with structured-content
  awareness and metadata sanitisation.
- HTML processing with a real parser (`html5ever`), script/comment sanitisation.
- React frontend with the required layout, typed state model, progress,
  cancellation, warnings, recovery controls and accessibility support.

## Supported formats

TXT, CSV, JSON, Markdown, HTML, PDF, DOCX, XLSX, PPTX, TIFF, JPEG, PNG.
Scanned PDFs are supported when the optional locally bundled OCR engine is
enabled (see limitations). Per-format notes: `docs/FORMAT_SUPPORT.md`.

## Known limitations

1. **OCR is optional and off by default.** The `ocr` cargo feature (optional
   `tesseract` dependency) is not enabled in the default build. A build
   without it reports scanned PDFs as unsupported content rather than
   pretending to redact them.
2. **UI-level WebDriver E2E.** `npm run e2e` runs the Rust real-document
   probes through the full pipeline. tauri-driver UI automation requires a
   WebView2-matched msedgedriver on PATH and proved fragile on the build
   machine, so click-level UI E2E is not automated.
3. **PDF verification limits.** Verification re-extracts text and re-runs the
   rules. Content the rules do not describe — for example text inside an
   unsupported embedded object — is reported as a warning rather than
   verified.
4. **No Python lockfile.** The Python reference engine's `requirements.txt`
   uses `>=` bounds; `Cargo.lock` (538 crates) is committed.
5. **Brute-force recovery of a strong password** is protected by Argon2id but
   not immune to unbounded offline attack on a captured container.

## Unsupported document structures

- PDF content inside unsupported embedded objects (reported as a warning).
- Office embedded objects that cannot safely be inspected or sanitised
  (reported rather than claimed complete).
- Scanned PDFs without the `ocr` feature enabled (reported as unsupported).
- Binary content in text-format files (rejected, never parsed as text).

## Security controls implemented

See `docs/SECURITY_MODEL.md` for the full table. Summary:

- Least-privilege Tauri capabilities: no shell, process, HTTP or filesystem
  permission granted to the webview.
- Every path validated in Rust on every command (traversal, NUL byte,
  outside-root).
- AES-256-GCM + Argon2id + SHA-256 from maintained libraries; authentication
  before plaintext parsing; unique nonce/salt; keys and passwords never logged
  or stored.
- Restrictive CSP with `freezePrototype`; no remote content.
- Fail-closed behaviour: parser failures, unreadable outputs and hash
  mismatches never report success.
- Matched values never reach logs, errors or the frontend; the preview
  contains no original document text.

## Tests executed

All results below were executed on 2026-10-17 as part of the stabilisation
and release-readiness run; every number was taken from the run's own output.
The font-substitution work (below) re-ran the full set later the same day
with the updated counts.

| Suite | Result |
|---|---|
| Rust unit + integration (`cargo test`) | 294 lib passed, 0 failed, 8 ignored |
| Rust e2e probes (`cargo test --lib -- --ignored`) | 8 passed, 0 failed (real-document criteria, reversible PDF round-trip in all three tag modes) |
| Application-service integration (`cargo test --test service_api`) | 2 passed: the full reversible workflow driven through `redactify_lib::service` with no Tauri runtime |
| Rust clippy (`cargo clippy --all-targets -- -D warnings`) | Passed |
| Rust format (`cargo fmt -- --check`) | Passed |
| Frontend unit tests (`npx vitest run`) | 138 passed, 0 failed (15 files) |
| Frontend typecheck (`tsc --noEmit`) | Clean |
| Frontend format (`prettier --check src`) | Passed |
| Independent output inspection (`tools/verify_redactify.py`) | VERIFY PASSED (9/9) |
| Independent justification check (`tools/check_justification.py`) | 438/438 justified lines kept |
| Independent OCR-need check (`tools/check_ocr_detection.py`) | Self-test passed; verdict for `test.pdf`: no page requires OCR |

The 7 Rust ignores are the real-document e2e probes, which require `test.pdf`
on disk and are run with `--ignored`; all pass. The full gate is reproducible
with `powershell -ExecutionPolicy RemoteSigned -File scripts/verify-release.ps1`.

Per-requirement test evidence, including the defects fixed in this run and
their regression tests, is recorded in `docs/REQUIREMENT_TRACEABILITY.md`
(section "Executed evidence — stabilisation run 2026-10-17").

## Static analysis results

- `cargo clippy --all-targets -- -D warnings`: clean (all pedantic-and-default
  lints resolved: derivable impls, needless question mark, collapsible match,
  field reassignment, pointer arguments, unnecessary mut).
- ESLint 9 with typescript-eslint: clean (`no-explicit-any` and `no-console`
  enforced for `src/`).
- Rustfmt and Prettier checks: clean.

## Dependency audit

`docs/DEPENDENCIES.md` documents every production dependency with version,
purpose, licence, local-execution, network behaviour, security considerations
and runtime/build-time classification. No HTTP client is linked on either
side; the offline review verifies this against the built bundle.

## Network/offline verification

`scripts/verify-offline.ps1` passed: the production bundle contains no
network behaviour. The only `https://` constants in the bundle are inert
error-message strings inside React and zustand (whitelisted with a documented
reason, decision D-17); the CSP blocks every non-IPC connection regardless.

## Release artifacts

- Release binary: `src-tauri/target/release/redactify.exe` — built
  2026-10-17 with `npx tauri build --no-bundle` (6,708,736 bytes), launched
  and render-verified.
- Windows installers (MSI/NSIS): NOT produced in this run — the bundling
  step of `npx tauri build` was not executed. This is an open item on
  `docs/RELEASE_CHECKLIST.md`.
- Release checklist: `docs/RELEASE_CHECKLIST.md`

## Remaining risks

1. OCR not enabled in the default build: scanned PDFs are reported as
   unsupported rather than redacted until the `ocr` feature is enabled and
   validated on representative documents.
2. UI-level click-through E2E is not automated (limitation 2); user workflows
   are covered by the Rust real-document probes and frontend component tests.
3. PDF verification cannot attest to content inside unsupported embedded
   objects; such content is surfaced as a warning, and the application fails
   closed where verification cannot establish the security property.
4. Pattern-based detection is a detection aid; the PRD is explicit that it
   produces both false positives and false negatives. Users must review
   results; low-confidence matches are highlighted for review.
5. The Windows installer bundle was not built in this run (see Release
   artifacts); the checklist items "installer installs and launches" and
   "release package is generated" remain unticked.

Redactify implements selected security controls informed by the Australian
ISM. It is not stated that Redactify is fully secure, ISM-certified or
government-certified.
