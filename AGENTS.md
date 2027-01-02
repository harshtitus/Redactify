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

The other examples: `regions_review` and `rehydrate_pdf_review` go through the
command path. `ai_assisted_review` calls `run_pipeline` directly, so treat its
output like `regenerate_test1`'s. `export_presets` writes the built-in presets
to `presets/*.json` and runs no job. `bench_matching` times the matcher only,
with and without the literal automaton, against a synthetic reference list; it
runs no job and writes no file.

## Environment and commands

Run from the repo root in PowerShell. Interpreter: `.\.venv\Scripts\python.exe`.

Prerequisites (C++ Build Tools with the Windows SDK, Rust MSVC 1.94+, Node 24+,
Python 3.13, Tesseract, Playwright Chromium) and every dependency are listed in
`docs/DEPENDENCIES.md`. Create `.venv` on this machine; never copy one.

| Need | Command |
|---|---|
| Whole gate (syntax, cargo check, tsc, vitest, Clippy, Rustfmt, ESLint, Prettier, OCR engine, quality gates, coverage audit, frontend build, offline check, cargo test, pytest, PDF output check, UI end-to-end, protected diff) | `.\tools\verify_all.ps1` (`-Quick` skips the frontend build, offline check, cargo test, pytest, the PDF output check and UI end-to-end; `-SkipQualityGates` skips the quality gates and coverage audit) |
| Build the app | `.\tools\build_app.ps1` (binary, MSI and NSIS installers, then cargo test and pytest); `-Quick` builds `src-tauri\target\release\redactify.exe` only |
| Lint and format (TRD §2.1) | `cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings`; `cargo fmt --manifest-path src-tauri/Cargo.toml --check`; `npm run lint`; `npm run format:check` |
| Python tests | `.\.venv\Scripts\python.exe -m pytest -q` |
| Frontend tests | `npx vitest run` |
| PDF output check on `test.pdf` | `$env:REDACTIFY_OUT = "$PWD\out_review\test-1.pdf"` then `.\.venv\Scripts\python.exe .\tools\verify_redactify.py` |
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml -q` |
| Every Rust target even after a failure | `cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast` |
| One integration target | `cargo test --manifest-path src-tauri/Cargo.toml --test <name>` |
| Regenerate a sample output (command path) | `$env:REDACTIFY_IN = "$PWD\test.pdf"; $env:REDACTIFY_OUT = "$PWD\out_review\<name>"` then `cargo run --manifest-path src-tauri/Cargo.toml --example review_jobs` (PDF); `$env:REDACTIFY_OUT = ...` then `--example regenerate_test1_docx` (DOCX) |
| Audit the scope of test coverage | `.\.venv\Scripts\python.exe .\tools\audit_test_coverage.py` |
| Regenerate the traceability matrix (runs pytest and Vitest, writes `tests/traceability.json`) | `.\.venv\Scripts\python.exe .\tools\update_traceability.py` |
| Verify the AI-assisted workflow (runs `ai_assisted_review`) | `.\.venv\Scripts\python.exe .\tools\verify_ai_assisted.py` |
| Run one job the way the GUI does | `cargo run --manifest-path src-tauri/Cargo.toml --example gui_job` |
| Time the matcher (compiled rules, literal automaton) | `$env:REDACTIFY_IN = "$PWD\test.docx"` then `cargo run --release --manifest-path src-tauri/Cargo.toml --example bench_matching` (prints counts and times only, writes no document) |

Write generated outputs to `out_review/`. Without `REDACTIFY_OUT`,
`regenerate_test1` and `regenerate_test1_docx` overwrite `test-1.pdf` /
`test-1.docx` in the repo root; `review_jobs` stops with an error.

`test.pdf` and `test.docx` in the repo root are third-party samples and are
gitignored: a fresh clone has neither. The PDF output check and the
regeneration commands need them; if they are missing, ask the owner for them
rather than substituting a fixture.

**Gate requirements.** `ocr-engine` FAILS without Tesseract, and `ui-e2e`
prints SKIP without Playwright Chromium. Report any SKIP as "not verified",
never as a pass.

**Git and the protected check.** `verify_all.ps1` runs `git diff HEAD` over the protected paths. In a git repository with at least one commit it prints
`protected-diff clean` or `CHANGED`. Otherwise it prints `protected-diff SKIP`:
report that as "not verified", never as a pass, and do not work around it. The
owner makes the commits; you do not.

**Shared tree.** Several sessions may edit this tree at once. Re-read a file
before editing it, and never restore or remove another session's files without
asking.

## PowerShell pitfalls

This is Windows PowerShell, not bash.

- No heredocs (`python3 << 'EOF'`). Pipe a here-string:
  `@'...'@ | .\.venv\Scripts\python.exe -`.
- `Set-Content -Encoding utf8` on Windows PowerShell 5.1 writes a BOM, and
  source files should have none. Write source with
  `[IO.File]::WriteAllText($p, $text, (New-Object Text.UTF8Encoding($false)))`
  and keep each file's own line endings (check before rewriting).
- A filtered pipe (`... | Select-String`) hides the panic text and the exit
  status. To see why a test failed, redirect with
  `cmd /c "cargo test ... > out_review\log.txt 2>&1"`, then read `$LASTEXITCODE`
  and the lines around `panicked`.
- An edit that fails with "No match found" means the file is not what you
  remember. Re-read it; do not retry the same string.
- Build fails with "Found version mismatched Tauri packages" naming a package
  that is not in `package.json` (e.g. `@tauri-apps/plugin-fs`): a stale folder
  in `node_modules`. Run `npm prune`; do not add the package.
- "did not find executable at ...python.exe": `.venv` was made on another
  machine. Recreate it (`docs/DEPENDENCIES.md`, Python section).
- Linking fails with `LNK1181 ... kernel32.lib`: the Windows SDK is missing.
  Repair the Build Tools install; do not set `LIB` or add a
  `.cargo/config.toml`.
- Delete only files you created in this session. Never delete
  `out_review/`, `tests/fixtures/**` or sample documents unless asked.

## Protected: never edit

`AGENTS.md`, `Archive/`, `tests/fixtures/**`, `Agents/tests/fixtures/**`,
`Agents/config/default-presets.json`, `Agents/PROTECTED.sha256`, `docs/REDACTIFY_TRD_1_4.md`, `docs/REDACTIFY_CONOPS.md`, `.github/hooks/**`, `.github/agents/**`.

`Archive/` is the one exception: you may add files and notes to it (rule 11), but never change or delete what is already there.

`protected_paths()` in `tools/verify_all.py` is what both gates (`verify_all.ps1` and `verify_all.py`) actually check. It must list the same paths; if it does not, report the difference rather than editing either side. Read fixtures freely and load them from tests — never copy their expectations into your own test files.

## Hard rules

1. All code shall be verified and compliant to `docs/REDACTIFY_TRD_1_4.md`. State when a file isn't compliant to the TRD.
2. Never weaken a test, regex or assertion to make output look correct. No `#[ignore]`, no `pytest.mark.skip`, no `xfail`. The one exception is `xfail(strict=True)` whose reason cites an open `DEF-n` item of TRD §72.1.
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
11. When a file is needed to be deleted or quarantined, move this to `Archive/quarantine_DDMMYYYY/`, keep its original path inside that folder, record the reason in a `README.md` there, and warn the owner of this action and state the reason it has been quarantined and the recommended action of Delete, Refactor, or Superseded.
12. Use webscraping tools/skills to research when you're uncertain. Use documentation for codebases, implement open source standards. Don't guess if you don't know the answer. At the end, state where you got your information from and whether you were able to find the information or if you require assistance from the owner to provide.

## Read on demand

- Redaction mechanics — tag formats, replacement modes, matching pitfalls, the
  `tools/` command map: skill `redactify-redaction-facts`.
- Spec of record: `docs/REDACTIFY_TRD_1_4.md` (cite sections as `TRD §38.1`).
  It supersedes TRD 1.3 (in `Archive/`, local only). §72.1 lists deferred work
  and §72.2 the history. Test-suite rules:
  `docs/REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md`.
- Dated files in `docs/Reports/` (`DDMMYYYY_*.md`, local only, not in git) are
  session history and can be out of date. `docs/STATUS.md` covers candidate detection and more. Build and run
  instructions are in `README.md`. Update this if the functionality or the method of usage changes.
- `Agents/` holds the leftovers of a **historical** build pack for a v1 that was
  never built that way. Do not follow it or run its scripts for current work.