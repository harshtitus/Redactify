# AGENTS.md — Redactify

Offline redaction tool with two engines and no network access, no telemetry and
no update checks.

- **Rust crate** `src-tauri/` — the shipped Tauri GUI app; React/TS frontend in
  `src/`.
- **Python package** `redactify/` — reference engine and CLI shim, driven by the
  pytest suite under `tests/`.

Formats: PDF, DOCX, TXT, CSV, JSON, Markdown, XLSX, PPTX, HTML, and images (PNG,
JPEG, TIFF, BMP, GIF). OCR for images and scanned PDFs is the `ocr` Cargo
feature, on by default.

## Confirm which engine produced a file

- Python: `from redactify import redact`, `python -m redactify`, tests in `tests/`.
- Rust/GUI command path: `commands::redaction` ->
  `RedactionRequest::resolved_replacement_mode` -> `engine::pipeline::run_pipeline`.

Reproduce through the command path, never by calling `run_pipeline` directly: a
harness that does bypasses the replacement-mode plumbing and produces a
different document. The examples `regenerate_test1_docx` (DOCX) and
`review_jobs` (PDF, driven by `REDACTIFY_IN`/`REDACTIFY_OUT`) go through
`service::apply_redactions`. `regenerate_test1` calls `run_pipeline` directly
and exists only to reproduce that pipeline's own output; do not use it as a
model of the command path.

## Environment and commands

Run from the repo root in PowerShell. Interpreter: `.\.venv\Scripts\python.exe`.

| Need | Command |
|---|---|
| Whole gate (syntax, cargo check, tsc, cargo test, pytest, protected diff) | `.\tools\verify_all.ps1` (`-Quick` skips the test suites) |
| Python tests | `.\.venv\Scripts\python.exe -m pytest -q` |
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml -q` |
| Every Rust target even after a failure | `cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast` |
| One integration target | `cargo test --manifest-path src-tauri/Cargo.toml --test <name>` | 
| Regenerate a sample output (command path) | `$env:REDACTIFY_IN = "$PWD\test.pdf"; $env:REDACTIFY_OUT = "$PWD\out_review\<name>"` then `cargo run --manifest-path src-tauri/Cargo.toml --example review_jobs` (PDF); `$env:REDACTIFY_OUT = ...` then `--example regenerate_test1_docx` (DOCX) |
Audit the scope of test coverage | `.\.venv\Scripts\python.exe .\tools\audit_test_coverage.py` | 
Perform `ai_assisted_review` and `gui_job` |  `.\.venv\Scripts\python.exe .\tools\verify_ai_assisted.py` |

Write generated outputs to `out_review/`. Without `REDACTIFY_OUT` the examples
overwrite `test-1.pdf` / `test-1.docx` in the repo root.

**Git and the protected check.** `verify_all.ps1` runs `git diff HEAD` over the protected paths. In a git repository with at least one commit it prints
`protected-diff clean` or `CHANGED`. Otherwise it prints `protected-diff SKIP`:
report that as "not verified", never as a pass, and do not work around it. The
owner makes the commits; you do not.

## PowerShell pitfalls

This is Windows PowerShell, not bash.

- No heredocs (`python3 << 'EOF'`). Pipe a here-string:
  `@'...'@ | .\.venv\Scripts\python.exe -`.
- `Set-Content -Encoding utf8` on Windows PowerShell 5.1 writes a BOM, and the
  Rust sources have none. Write source with
  `[IO.File]::WriteAllText($p, $text, (New-Object Text.UTF8Encoding($false)))`
  and keep each file's own line endings (check before rewriting).
- A filtered pipe (`... | Select-String`) hides the panic text and the exit
  status. To see why a test failed, redirect with
  `cmd /c "cargo test ... > out_review\log.txt 2>&1"`, then read `$LASTEXITCODE`
  and the lines around `panicked`.
- An edit that fails with "No match found" means the file is not what you
  remember. Re-read it; do not retry the same string.
- Delete only files you created in this session. Never delete `trial_review/`,
  `out_review/`, `tests/fixtures/**` or sample documents unless asked.

## Protected: never edit

`AGENTS.md`, `Archive/`, `tests/fixtures/**`, `Agents/tests/fixtures/**`,
`Agents/config/default-presets.json`, `Agents/PROTECTED.sha256`, `docs/REDACTIFY_TRD_1_4.md`, `docs/REDACTIFY_CONOPS.md`, `.github/hooks/**`, `.github/agents/**`.

`$protected` in `tools/verify_all.ps1` is what the gate actually checks. It must list the same paths; if it does not, report the difference rather than editing either side. Read fixtures freely and load them from tests — never copy their expectations into your own test files.

## Hard rules

1. All code shall be verified and compliant to `docs/REDACTIFY_TRD_1_4.md`. State when a file isn't complaint to the TRD.
2. Never weaken a test, regex or assertion to make output look correct. No   `#[ignore]`, no `pytest.mark.skip`, no `xfail`.
3. Never claim a word survived or was removed from a raw text search. A labelled tag contains the word it removed; strip tags first.
4. Claim only what you ran. Anything you did not run is "not verified".
5. One change at a time. Revert a fix that does not work before trying another.
6. Do not commit, push or create branches unless asked.
7. Counts and failing lines only. Never print whole-page text or whole logs.
8. Check an output with a reader independent of the app's own detector
   (`pikepdf`, `pdfplumber`, `pypdf`, `zipfile` + `lxml`), after stripping tags.
   The app's `verification passed` is not by itself evidence.
9. Check lineage before analysing a file: `Get-FileHash` the input and the
   output, and regenerate through the command path. The root `test.pdf`,
   `test.docx` and `test-1.*` can be stale, swapped or from another run.
10. Owner decisions (`D-n` in `docs/IMPLEMENTATION_DECISIONS.md`) are not yours to
   take. List the options in five lines and stop. A test expectation may change
   only for a recorded requirement change, with the owner's approval and every
   change listed as old -> new -> reason. If more tests change than the brief
   expects, stop and report.
11. When a file is needed to be deleted or quarentined, move this to the `Archive/` folder and warn the owner of this action and state the reason it has been quarentined and the recommended action of Delete, Refactor, or Superceeded.
12. Use webscraping tools/skills to research when your uncertain. Use documentation for codebases, implement open source standards. Don't guess if you don't know the answer. At the end, state where you got your information from and whether you were able to find the information or if you require assistance from the owner to provide.

## Read on demand

- Redaction mechanics — tag formats, replacement modes, matching pitfalls, the
  `tools/` command map: skill `redactify-redaction-facts`.
- Spec of record: `docs/REDACTIFY_TRD_1_4.md` (cite sections as `TRD §38.1`).
  It supersedes `docs/REDACTIFY_TRD_1_3.md`, which stays as the baseline; §72
  lists the known deviations. Test-suite rules:
  `docs/REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md`.
- Dated files in `docs/` (`DDMMYYYY_*.md`) are session history and can be out
  of date. `docs/STATUS.md` covers candidate detection and more. Build and run
  instructions are in `README.md`. Update this if the functionality or the method of usage changes.
- `Agents/` is a **historical** greenfield build pack for a v1 that was never
  built that way. It says PDF/DOCX are unsupported and prescribes
  `bash scripts/gates.sh`. Both are wrong for the shipped product: do not follow it for current work.