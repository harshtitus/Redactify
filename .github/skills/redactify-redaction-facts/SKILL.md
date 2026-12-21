---
name: redactify-redaction-facts
description: "Use when diagnosing, verifying or fixing Redactify redaction output (PDF or DOCX): leaked or over-redacted words, wrong or missing replacement tags, layout shift, 'the filter didn't work', or comparing an output to a reference. Also for finding unused, duplicated or deletable repository files. Holds tag formats, replacement-mode behaviour, matching-flag pitfalls, the two-engine layout and the tools/ command map, including which probe or verification command to run for a redaction problem."
---

# Redactify redaction facts

## Count survivors correctly

Strip tags first, then count. A labelled tag contains the word it removed.

```python
TAG = r"\[(?:RDT|REDACTED)[A-Za-z0-9_-]*\]|\[NOUN-\d+\]"
stripped = re.sub(TAG, "", text)
```

The app writes `RDT` tags; older outputs and `tools/verify_redactify.py` use
`REDACTED`. Both the prefix and the fixed tag can be changed by the user: if the
job set its own, add it to the pattern.

- Report raw and stripped counts. Only stripped means "survived".
- Counts are case-insensitive SUBSTRING counts on the text layer. A word split
  across a line break or hyphen is invisible to them.

## Tags and replacement modes

Rust/GUI modes (`src-tauri/src/engine/replacement.rs`):

| Mode | Output text | Layout |
|---|---|---|
| `Blank` | no tag; value removed | preserves length, so it should not shift |
| `Fixed` | `[RDT]` unless the user changed it (`DEFAULT_TAG`) | following text shifts by tag width minus value width |
| `Labelled` | `[RDT-<LABEL>-<NNNN>]`, built by `labelled_tag`; a label may hold hyphens (`AU-POSTCODE`), so the number is what follows the last one | same shift, wider tags |

`Labelled` is the default for a new installation, PDF included (D-166), and the app
always sends the mode the panel shows (D-165). Only a request that names no mode
falls back to `Blank` for a PDF and `Fixed` otherwise. The Python engine (`redactify/matcher.py`) has no `Blank` mode: its default
is `char` — one `\u2588` per matched character, also length-preserving — plus `fixed`
(`[RDT]`), `type` (`[REGEX]`) and `category` (`[PII]`).

- The Word-made reference `test-output.pdf` uses `[NOUN-<NNNN>]`. Compare it to
  app output only after normalising every tag to one token (`leak_report.py --reference`).
- Tag count should equal source occurrences 1:1 when the same rules ran. In `blank`
  or `char` mode there are no tags, so survivors decide, not tag count.
- Never call a shift a defect before you know the mode that produced the file.

## Matching pitfalls

- A new custom rule defaults to `whole_word: false`, i.e. substring matching
  (`createRuleDraft` in `src/types/rules.ts`). `proposal` matches inside `proposals`
  and leaves `[RDT]s`.
- Flipping `whole_word` to true would MISS `Proposals` entirely (a leak). Do not
  "fix" a plural by flipping it.
- Job shape for a repro through the library:

```python
from redactify import redact
JOB = {"rules": [{"id": "rule-x", "name": "x", "pattern": "guidelines",
                  "match_type": "literal", "case_sensitive": False,
                  "whole_word": True, "enabled": True, "replacement": None,
                  "category": "custom", "priority": 0, "confidence": None}],
       "replacement_mode": "fixed", "replacement_text": "[RDT]"}
```

## Two engines: confirm which one produced a file

- Python package `redactify` at the repo root: `from redactify import redact`,
  `python -m redactify`, pytest suite under `tests/`. The CLI shim
  `tools/redactify_cli.cmd` is used by tests when `REDACTIFY_ENGINE=cli` and
  `REDACTIFY_BIN` points at it.
- Rust crate `src-tauri/` (the GUI app). GUI path: `commands::redaction` ->
  `RedactionRequest::resolved_replacement_mode` -> `engine::pipeline::run_pipeline`.
  A harness calling `run_pipeline` directly can bypass mode plumbing: reproduce
  through the command path.
- `tools/verify_redactify.py` regenerates `test-1.pdf` with
  `cargo run --quiet --example regenerate_test1` (cwd `src-tauri`) and gates on fixed
  criteria for `test.pdf`, e.g. 60 tags and 7 link annotations. Those numbers are only
  valid for that fixture.
- Before diffing two outputs, confirm the rules, replacement mode and matching flags
  that produced each. Byte-identical files (same sha256) are the same run.

## Environment

- Interpreter: `.\.venv\Scripts\python.exe`. `pypdf` and `pymupdf` are installed.
  `pdf2image` and poppler are NOT: use `pymupdf` for text and rendering.
- Run everything from the repo root in PowerShell.

## Commands

| Need | Command |
|---|---|
| Whole gate | `.\tools\verify_all.ps1` (`-Quick` skips the slow suites; see `AGENTS.md`) |
| Redact and restore one file as the GUI does | `cargo run --manifest-path src-tauri/Cargo.toml --example gui_job` with `REDACTIFY_IN`, `REDACTIFY_OUT`, `REDACTIFY_RULES`, `REDACTIFY_RESTORE_OUT`; then compare the restored file with the source |
| Python syntax only | `.\.venv\Scripts\python.exe tools\check_syntax.py [paths]` |
| Leak report for PDFs | `.\.venv\Scripts\python.exe tools\leak_report.py --source S.pdf --output O.pdf --words a,b [--reference R.pdf] [--strict]` |
| Prove the probe works first | `.\.venv\Scripts\python.exe tools\leak_report.py --self-test` |
| DOCX integrity and per-part survivors | `.\.venv\Scripts\python.exe tools\check_docx_layout.py src.docx out.docx --content-only --term a --term b` (drop `--content-only` to check layout and page count too) |
| Fixed-criteria PDF gate for the `test.pdf` fixture | `.\.venv\Scripts\python.exe tools\verify_redactify.py [-v] [--no-regen]` |
| Python tests | `.\.venv\Scripts\python.exe -m pytest -q` |
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml -q` |

Keep output small: filter test names first (`pytest -q -k name`, `cargo test name`),
use `git diff --stat` before a full diff, and never print whole-page text.

## Which probe for which question

Start with `leak_report.py`. Reach for these only to answer a narrower question:

- `check_justification.py <src.pdf> <out.pdf>`: justified PDF lines whose right edge moved.
- `check_ocr_detection.py <file.pdf>`: which pages need OCR.
- `check_docx_layout.py <src> <out>`: malformed XML, lost runs, unscanned parts, layout drift and page count in DOCX.
- Other scripts in `tools/` are one-offs: read the docstring before running.

## Which files are unused

Run `.\.venv\Scripts\python.exe tools\file_purpose_audit.py`; write any `--out` file
outside the repository. It only suggests:

- Confirm each candidate yourself. A name search alone is not proof: manifests,
  `mod` modules, `__init__`, Cargo tests and examples, and generated schemas are
  used even when nothing names them.
- `src-tauri/gen/schemas/*` duplicates are expected.
- Report a one-line reason per file. Move files only when the owner asks, by
  `AGENTS.md` hard rule 11.

## Protected: never edit

See `AGENTS.md`; the single source is `protected_paths()` in
`tools/verify_all.py`.
