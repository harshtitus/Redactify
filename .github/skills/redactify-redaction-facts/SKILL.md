---
name: redactify-redaction-facts
description: "Use when diagnosing, verifying or fixing Redactify redaction output (PDF or DOCX): leaked or over-redacted words, wrong or missing replacement tags, layout shift, 'the filter didn't work', or comparing an output to a reference. Holds tag formats, replacement-mode behaviour, matching-flag pitfalls, the two-engine layout and the tools/ command map, including which probe or verification command to run for a redaction problem."
---

# Redactify redaction facts

## Count survivors correctly

Strip tags first, then count. A labelled tag contains the word it removed.

```python
TAG = r"\[REDACTED[A-Za-z0-9_-]*\]|\[NOUN-\d+\]"
stripped = re.sub(TAG, "", text)
```

- Report raw and stripped counts. Only stripped means "survived".
- Counts are case-insensitive SUBSTRING counts on the text layer. A word split
  across a line break or hyphen is invisible to them.
- `tools/count_words.py` strips with `[A-Z0-9-]*` and never strips `[NOUN-\d+]`, so it
  misses lowercase and reference tags. Do not use it for a verdict.

## Tags and replacement modes

Rust/GUI modes (`src-tauri/src/engine/replacement.rs`):

| Mode | Output text | Layout |
|---|---|---|
| `Blank` | no tag; value removed | preserves length, so it should not shift |
| `Fixed` | `[REDACTED]` by default (`DEFAULT_TAG`) | following text shifts by tag width minus value width |
| `Labelled` | `[REDACTED-<LABEL>-<NNNN>]`, built by `labelled_tag` | same shift, wider tags |

`Blank` is the PDF default (`TRD §35.1`, `§51c`); `Fixed` is the application default
elsewhere. The Python engine (`redactify/matcher.py`) has no `Blank` mode: its default
is `char` — one `\u2588` per matched character, also length-preserving — plus `fixed`
(`[REDACTED]`), `type` (`[REGEX]`) and `category` (`[PII]`).

- The Word-made reference `test-output.pdf` uses `[NOUN-<NNNN>]`. Compare it to
  app output only after normalising every tag to one token (`leak_report.py --reference`).
- Tag count should equal source occurrences 1:1 when the same rules ran. In `blank`
  or `char` mode there are no tags, so survivors decide, not tag count.
- Never call a shift a defect before you know the mode that produced the file.

## Matching pitfalls

- A new custom rule defaults to `whole_word: false`, i.e. substring matching
  (`createRuleDraft` in `src/types/rules.ts`). `proposal` matches inside `proposals`
  and leaves `[REDACTED]s`.
- Flipping `whole_word` to true would MISS `Proposals` entirely (a leak). Do not
  "fix" a plural by flipping it.
- Job shape for a repro through the library (`tools/verify_pdf_fix.py`):

```python
from redactify import redact
JOB = {"rules": [{"id": "rule-x", "name": "x", "pattern": "guidelines",
                  "match_type": "literal", "case_sensitive": False,
                  "whole_word": True, "enabled": True, "replacement": None,
                  "category": "custom", "priority": 0, "confidence": None}],
       "replacement_mode": "fixed", "replacement_text": "[REDACTED]"}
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
| Whole gate (syntax, cargo check, tsc, cargo test, pytest, protected diff) | `.\tools\verify_all.ps1` (`-Quick` skips the test suites) |
| Python syntax only | `.\.venv\Scripts\python.exe tools\check_syntax.py [paths]` |
| Leak report for PDFs | `.\.venv\Scripts\python.exe tools\leak_report.py --source S.pdf --output O.pdf --words a,b [--reference R.pdf] [--strict]` |
| Prove the probe works first | `.\.venv\Scripts\python.exe tools\leak_report.py --self-test` |
| DOCX integrity and per-part survivors | `.\.venv\Scripts\python.exe tools\check_docx.py src.docx out.docx --term a --term b` |
| Fixed-criteria PDF gate for the `test.pdf` fixture | `.\.venv\Scripts\python.exe tools\verify_redactify.py [-v] [--no-regen]` |
| Python tests | `.\.venv\Scripts\python.exe -m pytest -q` |
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml -q` |

Keep output small: filter test names first (`pytest -q -k name`, `cargo test name`),
use `git diff --stat` before a full diff, and never print whole-page text.

## Which probe for which question

Start with `leak_report.py`. Reach for these only to answer a narrower question:

- `compare_outputs.py <got> <expected>`: per-page extent, lines and word wrap.
- `inspect_segments.py <src> <word>`: why a rule misses; shows adapter segmentation.
- `compare_extraction.py <pdf>`: extracted text vs raw string operands; tells you if
  blanking by character position is unsound.
- `check_docx.py`: malformed XML, lost runs, unscanned parts in DOCX.
- The older `diag_*.py`, `check_overlap.py`, `compare_layouts.py` hardcode filenames such
  as `test.pdf`, `test-1.pdf`, `test-output.pdf` in the current directory. Prefer
  `leak_report.py`, which takes paths as arguments.
- Other scripts in `tools/` are one-offs: read the docstring before running.

## Protected: never edit

See `AGENTS.md`; the single source is the `$protected` array in
`tools/verify_all.ps1`.
