# Redactify — Project Status

**Date:** 2026-12-22
**Specification of record:** `docs/REDACTIFY_TRD_1_4.md`, version 1.4, **Approved** 2026-11-29 (D-78)
**Git status:** public repository on GitHub, branch `main`. CI runs on every push. The protected-file check compares with the last commit.

This page summarises status. The TRD is normative; where they differ, the TRD wins.

## What is shipped (release 1)

- Two redaction modes: Irreversible Sanitisation, and Reversible + Encrypted Recovery (TRD §38).
- Replacement modes `fixed` (`[RDT]`), `labelled` (the default for a new installation, D-166; `[RDT-<LABEL>-<NNNN>]`, one number per distinct value, one global counter) and `blank` (TRD §38.1). The app always sends the mode the panel shows (D-165); the backend still falls back to `blank` for a PDF request that names no mode.
- Formats: PDF, DOCX, XLSX, PPTX, TXT, CSV/TSV, JSON, Markdown, HTML, PNG, JPEG, TIFF, BMP, GIF, with 20 extensions in all (TRD §24). OCR for images and scanned PDF pages through the bundled PP-OCRv6 tiny text detector (D-171) and the patched `ocrs`, with per-word confidence bands (TRD §34, §35).
- Recovery: format 3 is written for every reversible job. Formats 1 to 4 are read. The format 4 writer and migration are built behind the Cargo feature `recovery-v4`, off until the independent cryptographic review (TRD §43.2, §48.5).
- Exact restoration of every format. Rehydration of a returned document for DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX, XLSX and PDF text (D-116, D-128, D-138): reconciliation, decisions, a separate output and re-verification (TRD §44 to §46). Original images and document-property parts are restored for DOCX, PPTX and XLSX (TRD §43.4).
- Built-in presets: PII (9 rules), Financial (8), Credential (11), Legal (6) and Project (2), 36 rules in all. Custom preset save, list, delete, rename, import and export (TRD §57, §59, §60).
- Candidate detection for review (`scan_candidates`), and residual-risk warnings W1 to W3 (TRD §3.3.1, §59.7).
- 51 Tauri commands (TRD §8), including the work folder (D-179), reference lists and match evidence (D-115), the job registry (D-123), preset trust pins (D-129) and manual regions (D-143).
- An **Open folder** button in the Presets tab shows the folder of the user's own words files (D-172).
- PDF text is read through its fonts, including hex strings and composite (CID) fonts, which is how browsers and many word processors write a PDF (D-168), and text inside form XObjects (D-170). Before 2026-12-21 that text was not matched, and a job could finish with nothing redacted.
- Matching ignores soft hyphens and zero-width characters and reads no-break spaces as spaces, so they cannot hide a value from a rule (F23, 2027-01-01).
- PDF: a warning names text pages whose images were not read, and the setting **PDF: run OCR on every page** reads them (D-180). A page with a drawn box ships as a picture of itself (D-181), and **Verify Redaction** re-runs the drawn-box check (F34).
- PDF: a `%` comment in page content no longer hides the text after it (F16); `/ActualText`, `/Alt` and `/E` strings are removed on save (D-182); an `/Info` dictionary written inline in the trailer, or with entries stored as separate objects, is now redacted (F17, F59). A font code renamed to a glyph with no known character, and with no `/ToUnicode` entry, reads as unread text (U+FFFD) instead of a Latin-1 letter (F37). Forms: a text form a page lists but never draws is removed (F19), a form whose `/Subtype` is stored indirectly is read (F40), and a nested form found through the page's resources is read (F39).
- HTML: comment removal takes every comment, including after a stray `-->` and ones closed by `--!>` (F10), and a CRLF comment is replaced whole (F27).
- A byte-order mark no longer sticks to the first value of a reference list (F51); preset words that start or end with `²`, `₂` or `½` now match (F58); a ToUnicode map keeps one entry per code, so a crafted map cannot exhaust memory (F45); JSON integers too large for 64 bits are reported as unread and fail verification (F60); embedded HTML in the Word preview runs in an empty sandbox (F57). An Office file whose parts declare more than 512 MiB together is refused (F54), and a literal occurrence that runs past the word the previous one covered is now covered to its end (F52).
- Verification searches every part, including the Markdown code, link targets and front matter, and JSON keys a job's scope skipped, and fails on a match there (D-183). When two rules' matches partly overlap, the winner grows over the part of the other nothing covers, in both engines (D-185). PDF: a value drawn as back-to-back pieces on one line, such as `(Ja) Tj (ne) Tj`, is matched and redacted by both engines and masked in the live preview, and both engines restore it (D-184). The Python engine writes a tag into the first piece of a PDF value and blanks the rest; a block character, which a standard PDF font cannot draw, is blanked and restored at its recorded position. Python also reads text in hexadecimal strings, which it used to read as hex digits, so it neither redacted nor verified a value stored that way, and text in a two-byte (Type0) font through the font's ToUnicode map, text inside form XObjects, nested ones included, and one-byte fonts with a named or `/Differences` encoding or a ToUnicode map (2027-01-02).
- Both themes meet WCAG AA (4.5:1) for every text colour on the background it is used on (FE-THEME-017, TRD 6.2.6); four tokens were moved to the nearest passing shade on 2027-01-02: light and dark `--color-success`, dark `--color-danger-strong` and dark `--color-primary-strong`.
- Pushing a version tag builds the installers, hashes them and drafts the GitHub release (D-167). Not yet run on GitHub.
- The Python engine is a reference and test engine and is **not shipped** (D-3, TRD §73).

## Built: your own words for the built-in presets (D-144, D-145, 2026-12-12; TRD 59.8)

Text files `pii.txt`, `financial.txt`, `credential.txt`, `legal.txt` and `project.txt` in `%APPDATA%\Redactify\presets\` add whole-word, case-insensitive words to the matching built-in preset; a commented starter file is created for each. Words only, loaded automatically, limits 1 MiB / 1000 words / 100 characters a word. Fixed at the same time (D-145): built-in preset patterns were matched as literal text, and 11 built-in rules were refused by the label check, so four of the five presets could not be enabled. Tests were written first. A last good copy is kept in `preset-words.json` (D-146): a broken file leaves it in use with a line-numbered warning, a missing file is recreated from it. Known limit: a words file is read when the preset list loads, not watched. Not tried in the running desktop app.

## Built: manual region redaction (D-143, 2026-12-12; TRD section 80)

Draw a box on a PDF page or an image and remove what is under it. Irreversible only; PDF and standalone images only. As built: the report carries a NOTICE for every PDF page with a box; removed text becomes width-matched spaces (from the font's `/Widths`); text touching a box edge may be removed; hex-string and composite-font text is removed the same way (D-168); drawing is mouse-only. Documentation and the failing tests were written first: `src-tauri/tests/manual_region_redaction.rs`, `src/services/regionService.test.ts`, `src/components/RegionTool/RegionTool.test.tsx` and `e2e/regions.e2e.ts`. The TRD describes the feature in section 80.

## Open work

All 28 approved deviations are closed and are part of the TRD's requirements (D-132). Work for a later release is in TRD §72.1:

- **Later release:** DEF-1 (schedule-context dates, Excel register import), DEF-2 (`detection/` module, proximity rules, named validators), DEF-4 (`analyse_evidence`), DEF-5 (rule `context`, matching by list name), DEF-6 (person names, amounts, quotations), DEF-7 (OCR preprocessing; measured with no gain, D-122), DEF-9 (operational logging), DEF-11 (format 4 schemas and independent review), DEF-13 (splitting a tag into two entities), DEF-15 (image rehydration), DEF-16 (local model; feasibility shown, D-131, not built), DEF-17 (signed rule packs; unsigned warning and SHA-256 pins built), DEF-18 (tag positions), DEF-19 (audit checkpoint).
- DEF-11 and DEF-19 gate enabling the format 4 writer (RFV-07).
- D-127 fixed a defect where DOCX, PPTX and XLSX text with XML character references was not matched. The unfinished detection module from a second session is quarantined in `Archive/` (D-110).

## OCR accuracy (measured 2026-12-22, D-171)

Words read exactly, previous detector against PP-OCRv6 tiny, on rendered pages. No real scan has been measured.

| Page | Clean | Degraded | Tilted 2 degrees |
|---|---|---|---|
| 11 pt text (590 words) | 95.8% → 97.6% | 86.6% → 96.1% | 89.5% → 93.1% |
| 8 pt text (1135 words) | 94.8% → 97.3% | 68.8% → 91.0% | 80.7% → 79.6% |
| `test.pdf` (147 words) | 95.2% → 97.3% | 85.7% → 96.6% | 91.2% → 97.3% |

Finding the text takes about 0.28 s a page, up from 0.19 s. Pages tilted by about 5 degrees are read poorly by both (DEF-7).

## Known faults (audit of 2026-12-22)

Each was reproduced through the command path or read in the code. Those marked TRD are where the code does not meet the TRD. Rows marked **Fixed** were fixed on 2026-12-22, each with a test that reproduces the fault; the rest are open.

| # | Fault | Where | TRD |
|---|---|---|---|
| 1 | **Fixed.** In a picture with more than one match, every box after the first lands on the wrong word, or the job stops with `INVALID_DOCUMENT` | `formats/image.rs` `replace_segment`; `formats/docx.rs` `redact_image_word` | §36 |
| 2 | **Fixed.** OCR text is matched one word at a time, so a value with spaces is missed and the report can still pass | `formats/image.rs`, `docx.rs`, `pdf.rs` `segments` | §16, §34 |
| 3 | **Fixed.** Saved custom presets are not shown after a restart; saving or deleting one then overwrites the file | `commands/rules.rs` | §57 |
| 4 | **Fixed.** A saved literal rule comes back without its match type and case setting, so it runs as a case-sensitive pattern | `commands/rules.rs` `load_presets_impl` | §57 |
| 5 | **Fixed.** A restore whose output is the redacted file destroys that file | `commands/recovery.rs` | §52 |
| 6 | **Fixed.** XLSX: a tag in a number cell gives a workbook that openpyxl cannot read; text split by formatting inside a cell is not matched | `formats/xlsx.rs` | §31 |
| 7 | **Fixed** (D-175): numbers are searched; a matched number becomes a text tag and restores as a number. Also fixed: a match in a top-level or nested list, or under a key with a dot, was refused or written to the wrong key; two keys given the same tag merged) | `formats/json_format.rs` | §27 |
| 8 | CSV: rows of different lengths make the save fail | `formats/csv_format.rs` | §26 |
| 9 | **Fixed 2026-12-31 (D-179).** The authorised root is never set outside tests, so paths are not confined to it. Now every path must lie in the folder the user chose; none is accepted before one is | `commands/document.rs` | §8, §61 |
| 10 | Time grows with the square of the number of matches in CSV and XLSX (8000 CSV matches: 71 s in a debug build) | `engine/pipeline.rs`, `formats/xlsx.rs` | |
| 11 | Deleting a saved preset leaves its rules active: they are looked up after the preset is gone | `src/stores/ruleStore.ts` `deletePreset` | §57 |
| 12 | When the OCR engine fails on one picture, the result is the same as "no text found" and is not reported | `formats/ocr.rs` | §34 |
| 13 | A damaged `custom-presets.json` is read as empty and replaced by the next save | `storage/mod.rs` | §57 |
| 14 | A failed save can delete a file that was already at the destination | `engine/pipeline.rs` `StagedOutput` | |
| 15 | An exactly restored DOCX keeps the `redactify-job` marker in its custom properties; its text is identical to the original, and rehydration does strip the marker | `commands/recovery.rs` | §44 |

## Known gaps in the built-in presets (measured 2026-12-21)

All five presets were run on `test.pdf`, `test.docx` and a file of 70 made-up values, and 69 were removed whole (D-169). What stays:

- **BSB without a hyphen:** `062 000` is removed only after the word `BSB`.
- **Private key in Word:** each line of the key is a paragraph, so a last line shorter than 64 characters stays, and so does the `-----END…-----` line.
- **Foreign SWIFT codes** with no digit are removed only after `SWIFT` or `BIC`.
- **False positives:** a four-digit number is tagged `AU-POSTCODE` unless the words around it mark a year.
- **Custom presets saved earlier** keep the patterns they were saved with.

## Known gap in PDF verification (measured 2026-12-21)

Verification also runs the rules over embedded font data. Broad number rules, such as the postcode, match numbers there, so a job with the PII preset on a PDF with embedded fonts reports `passed: false` with a count of matches that are not text (3275 on `test.pdf`). Versions before D-168 do the same. XLSX and DOCX files give the same false failure, from numbers in their internal parts (435 on `test.docx`).

## Verification run on 2026-12-22

The steps of `.\tools\verify_all.ps1`, run in parts: the quick gate, then the Rust tests beside pytest.

| Check | Result |
|---|---|
| Python syntax, cargo check, tsc, Vitest, Clippy, Rustfmt, ESLint, Prettier | pass |
| OCR engine, quality gates, coverage audit | pass |
| Frontend build, offline check | pass |
| cargo test (all targets) | pass, 939 tests |
| pytest | pass, 574 tests; 3 expected failures for rotated pages (DEF-7) |
| PDF output check on `test.pdf` | pass |
| UI end-to-end | pass, 21 tests |
| Release build driven through its own window on `test.pdf` and `test.docx`, all 49 commands | pass; outputs read back with pypdf, PyMuPDF and lxml: no matched word left, restored text identical |
| Protected files | changed: `docs/REDACTIFY_TRD_1_4.md` only, for D-171, D-172 and known fault 9 |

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
