# Redactify — Release Checklist

Final acceptance gate, first drawn up from the agent build specification §44 (now archived; superseded by TRD 1.4 and AGENTS.md). Tick a box only
after running the verification and confirming the output.

State as of the release preparation run on **2026-11-27**. Executed-command evidence
for every tick is in `docs/REQUIREMENT_TRACEABILITY.md` (section "Executed
evidence — release preparation 2026-11-27").

## Build and install

- [x] `npm run build` succeeds (typecheck + production frontend build)
- [x] `npx tauri build --no-bundle` produces the release binary
- [x] `npx tauri build` produces the Windows installer/package (MSI + NSIS)
      — verified 2026-10-17; re-verified 2026-11-27
- [ ] Installer installs and launches successfully — requires code signing
      (EV/OV certificate) for production distribution; unsigned installers
      trigger SmartScreen warnings
- [x] WebView2 offline installer embedded (`bundle.windows.webviewInstallMode = { "type": "offlineInstaller" }`)
- [x] Version 1.0.0 consistent across `tauri.conf.json`, `Cargo.toml`, `package.json`
- [x] Pre-build version consistency check in `tools/build_app.py`, and in pytest (`test_this_repository_has_one_version`)

## Offline operation

- [x] Runs without internet access (no HTTP client linked; verified against
      the built bundle)
- [x] `scripts/verify-offline.ps1` reports no unexpected network activity
- [x] No CDN resources, remote JavaScript or external fonts in the bundle

## Functionality

- [x] Supported formats open successfully (TXT, CSV, TSV, JSON, Markdown,
      HTML, PDF, DOCX, XLSX, XLMS, PPTX, TIFF, JPEG, PNG, BMP, GIF) —
      adapter unit tests per format
- [x] Custom rules work (frontend + command tests)
- [x] Regex works (`commands::rules::tests::rejects_a_regex_that_does_not_compile`
      and matcher tests)
- [x] Presets work (built-in + custom) — `presets::tests`, drift guard
- [x] Preview works (frontend component tests)
- [x] Reversible mode works — reversible round-trip e2e passes in Fixed,
      Labelled and Blank
- [x] Recovery files are encrypted — `recovery::tests::container_holds_no_plaintext`
- [x] Recovery integrity is verified (hash mismatch stops recovery) —
      `recovery::tests::modified_document_is_detected`
- [x] Irreversible mode does not create recovery mappings —
      `commands::redaction::tests::an_irreversible_job_does_not_require_a_password`
- [x] PDF permanent redaction is verified (no extractable original text) —
      `real_document_criteria` (ignored, passes) and `tools/verify_redactify.py`
- [x] OCR works locally (built with the `ocr` feature, ON by default) —
      `formats::ocr::tests::a_real_ocr_run_reads_a_word_out_of_an_image`,
      `formats::ocr::tests::the_engine_is_available_in_this_repository`
- [x] Unsupported content is reported —
      `verification::tests::a_document_with_uninspected_content_is_not_verified`
- [x] OCR model lookup fixed for release builds — `CARGO_MANIFEST_DIR` only in debug builds
- [x] OCR unavailable banner and error handling implemented (owner decision D-6)

## Security

- [x] Sensitive values are absent from logs —
      `check_sensitive_data_in_logs`
- [x] Temporary sensitive files are handled safely —
      `storage::tests::temp_file_is_removed_on_drop`
- [x] Path traversal tests pass — `commands::tests::rejects_traversal` and
      siblings; plus `a_job_whose_output_equals_its_input_is_refused`
- [x] Malformed-input tests pass — garbage magic, truncated containers,
      impossible declared lengths (`crypto::tests`), malformed CSV
      (`a_failed_job_leaves_no_partial_output`)
- [x] Recovery tampering tests pass — `crypto::tests::tampered_ciphertext_is_rejected`,
      `a_tampered_header_is_rejected`
- [x] Wrong-password tests pass — `recovery::tests::wrong_password_is_rejected`,
      `crypto::tests::wrong_password_is_rejected_without_plaintext`
- [x] Capability review passes (no shell/http/process/fs grants) —
      reviewed in the TRD 1.2 audit; grants unchanged
- [x] CSP review passes (no `dangerousDisableAssetCspModification`) —
      confirmed by `verify-offline.ps1`'s CSP check
- [x] Static analysis passes — clippy `-D warnings`, ESLint, both formatters

## Tests

- [x] Unit tests pass (`cargo test` 634 lib + integration; pytest suite 695)
- [x] Integration tests pass (preset drift guard, real-PDF integration test)
- [x] E2E probes pass (`cargo test --lib -- --ignored`, 10 passed)
- [x] Lint passes (`npm run lint`, `cargo clippy --all-targets -- -D warnings`)
- [x] Formatting checks pass (`npm run format:check`, `cargo fmt -- --check`)
- [x] Fixtures verified — `tools/generate_fixtures.py --check` (96 fixtures)

## Release artifacts

- [x] Release package is generated — `npx tauri build` produces MSI + NSIS
      installers and the release binary
- [x] Version information updated (`package.json`, `tauri.conf.json`,
      `Cargo.toml`) — 1.0.0 consistent across all three
- [x] Release documentation complete (`docs/FINAL_IMPLEMENTATION_REPORT.md`,
      `docs/REQUIREMENT_TRACEABILITY.md` updated 2026-11-27)
- [x] Final regression results recorded in `docs/FINAL_IMPLEMENTATION_REPORT.md`
- [x] `docs/REQUIREMENT_TRACEABILITY.md` up to date
- [x] SHA256SUMS.txt generated for both installers
- [ ] From the next version, push a `v<version>` tag: `.github/workflows/release.yml` builds and
      hashes the installers and drafts the release (D-167; not yet run on GitHub). Do not upload
      locally built installers to that release

## Documentation updates

- [x] `SECURITY.md` combined into `SECURITY_MODEL.md` (section 4: Security Policy)
- [x] `THREAT_MODEL.md` combined into `SECURITY_MODEL.md` (section 5: Threat Model)
- [x] `DEPENDENCIES.md` — noted lopdf HIGH vulnerability RUSTSEC-2026-0187 tracked
- [x] `FORMAT_SUPPORT.md` — clarified OCR feature is ON by default; noted preprocessing/confidence gaps
- [x] `DEPLOYMENT.md` — updated `bash Agents/scripts/gates.sh` → `tools/verify_all.ps1`
- [x] `ARCHITECTURE.md` — noted benchmark harness gap is tracked
- [x] `REDACTIFY_PRD_1_1.md` created — version 1.1, Shipped/Implemented status
- [x] `DOCS_ASSESSMENT_20261115.md` — documentation assessment report
- [x] `TEST_ASSESSMENT_20261115.md` — test suite assessment report
- [x] `AUDIT_REPORT_20261114.md` — full audit report
- [x] `docs/Reports/28112026_REPORT.md` — comprehensive audit report
- [x] `STANDALONE_BUILD_PLAN.md` — marked superseded by this execution (archived 2026-12-12)
- [x] `IMPLEMENTATION_DECISIONS.md` — recorded D-3, D-4, D-5 as owner decisions of 2026-11-27
