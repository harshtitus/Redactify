---
title: "Testing"
description: "Run Redactify's verification gate and test suites, and the rules every test follows."
---

# Testing

```powershell
.\tools\verify_all.ps1          # the whole gate
.\tools\verify_all.ps1 -Quick   # skips the build, offline check, cargo test, pytest, PDF check and UI end-to-end
```

The gate runs type and syntax checks, Clippy, Rustfmt, ESLint, Prettier, the
test suites, the offline check, a PDF output check, UI end-to-end tests and a
check that protected files are unchanged. The OCR check needs Tesseract and the
UI tests need Playwright Chromium (`npx playwright install chromium`). A
skipped step counts as **not verified**.

| Suite | Command |
|---|---|
| Rust | `cargo test --manifest-path src-tauri/Cargo.toml` |
| Frontend | `npx vitest run` |
| Python | `.\.venv\Scripts\python.exe -m pytest -q` |
| UI end-to-end | `npm run e2e:ui` |

The Python package in `redactify/` is a second, independent engine, so the
tests check the app against something other than itself.

## Rules for tests

- Every test file cites the requirement it checks.
- No test is skipped, ignored or weakened to pass.
- Tests use synthetic documents only, never real ones.

How tests are designed and traced to requirements:
[test suite specification](https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md).
