# Redactify — Project Status

**Date:** 2026-11-29
**Specification of record:** `docs/REDACTIFY_TRD_1_4.md`, version 1.4, **Approved** 2026-11-29 (D-78)
**Git status:** git repository with no commits yet, so `tools/verify_all.ps1` reports `protected-diff SKIP`. The protected-file check is **not verified** until the owner makes the first commit.

This page summarises status. The TRD is normative; where they differ, the TRD wins.

## What is shipped (release 1)

- Two redaction modes: Irreversible Sanitisation, and Reversible + Encrypted Recovery (TRD §38).
- Replacement modes `fixed` (`[RDT]`), `labelled` (the default for a new installation, D-166; `[RDT-<LABEL>-<NNNN>]`, one number per distinct value, one global counter) and `blank` (TRD §38.1). The app always sends the mode the panel shows (D-165); the backend still falls back to `blank` for a PDF request that names no mode.
- Formats: PDF, DOCX, XLSX, PPTX, TXT, CSV/TSV, JSON, Markdown, HTML, PNG, JPEG, TIFF, BMP, GIF, with 20 extensions in all (TRD §24). OCR for images and scanned PDF pages through the bundled, patched `ocrs`, with per-word confidence bands (TRD §34, §35).
- Recovery: format 3 is written for every reversible job. Formats 1 to 4 are read. The format 4 writer and migration are built behind the Cargo feature `recovery-v4`, off until the independent cryptographic review (TRD §43.2, §48.5).
- Exact restoration of every format. Rehydration of a returned document for DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX and XLSX (D-116, D-128): reconciliation, decisions, a separate output and re-verification (TRD §44 to §46). Original images and document-property parts are restored for DOCX, PPTX and XLSX (TRD §43.4).
- Built-in presets: PII (9 rules), Financial (7) and Credential (9). Custom preset save, list, delete, rename, import and export (TRD §57, §59, §60).
- Candidate detection for review (`scan_candidates`), and residual-risk warnings W1 to W3 (TRD §3.3.1, §59.7).
- 45 Tauri commands (TRD §8), including reference lists and match evidence (D-115), the job registry (D-123), preset trust pins (D-129) and manual regions (D-143).
- The Python engine is a reference and test engine and is **not shipped** (D-3, TRD §73).

## Built: your own words for the built-in presets (D-144, D-145, 2026-12-12; TRD 59.8, uncommitted)

Text files `pii.txt`, `financial.txt`, `credential.txt`, `legal.txt` and `project.txt` in `%APPDATA%\Redactify\presets\` add whole-word, case-insensitive words to the matching built-in preset; a commented starter file is created for each. Words only, loaded automatically, limits 1 MiB / 1000 words / 100 characters a word. Fixed at the same time (D-145): built-in preset patterns were matched as literal text, and 11 built-in rules were refused by the label check, so four of the five presets could not be enabled. Tests were written first. A last good copy is kept in `preset-words.json` (D-146): a broken file leaves it in use with a line-numbered warning, a missing file is recreated from it. Known limit: a words file is read when the preset list loads, not watched. Not tried in the running desktop app.

## Built: manual region redaction (D-143, 2026-12-12; TRD section 80 applied, uncommitted)

Draw a box on a PDF page or an image and remove what is under it. Irreversible only; PDF and standalone images only. As built: the report carries a NOTICE for every PDF page with a box; removed text becomes width-matched spaces (from the font's `/Widths`); text touching a box edge may be removed; hex-string and CID text is caught only by verification, which fails the job; drawing is mouse-only. Documentation and the failing tests were written first: `src-tauri/tests/manual_region_redaction.rs`, `src/services/regionService.test.ts`, `src/components/RegionTool/RegionTool.test.tsx` and `e2e/regions.e2e.ts`. The TRD describes the feature in section 80 (applied from `docs/Reports/12122026_TRD_MANUAL_REGIONS_AMENDMENT.md`, uncommitted), and its command count is now 45.

## Open work

All 28 approved deviations are closed and are part of the TRD's requirements (D-132). Work for a later release is in TRD §72.1:

- **Later release:** DEF-1 (schedule-context dates, Excel register import), DEF-2 (`detection/` module, proximity rules, named validators), DEF-4 (`analyse_evidence`), DEF-5 (rule `context`, matching by list name), DEF-6 (person names, amounts, quotations), DEF-7 (OCR preprocessing; measured with no gain, D-122), DEF-9 (operational logging), DEF-11 (format 4 schemas and independent review), DEF-13 (splitting a tag into two entities), DEF-15 (PDF and image rehydration), DEF-16 (local model; feasibility shown, D-131, not built), DEF-17 (signed rule packs; unsigned warning and SHA-256 pins built), DEF-18 (tag positions), DEF-19 (audit checkpoint).
- DEF-11 and DEF-19 gate enabling the format 4 writer (RFV-07).
- D-127 fixed a defect where DOCX, PPTX and XLSX text with XML character references was not matched. The unfinished detection module from a second session is quarantined in `Archive/` (D-110).

## Verification run on 2026-11-29

| Check | Result |
|---|---|
| `.\tools\verify_all.ps1 -Quick` | PASS with warnings: py-syntax, cargo-check, tsc, vitest, ocr-engine, quality-gates, qg-lang-py and audit-cov all PASS; protected-diff SKIP (not verified) |
| `tools/audit_test_coverage.py` | 50 rows, 47 checked, 3 missing, 0 failed |

The full Rust, pytest and vitest suites were **not** run on 2026-11-29. The TRD approval changed only documentation.

## Commands

```powershell
.\tools\verify_all.ps1 -Quick       # quick gate
.\tools\verify_all.ps1              # full gate
.\.venv\Scripts\python.exe -m pytest -q
cargo test --manifest-path src-tauri/Cargo.toml -q
npm test
npm run e2e:ui                      # Playwright UI flows (needs Chromium)
.\.venv\Scripts\python.exe .\tools\audit_test_coverage.py
```
