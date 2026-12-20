---
title: "Testing"
description: "How Redactify is tested: Rust, Vitest, pytest with an independent Python reference engine, UI end-to-end tests and the one-command verification gate."
---

# Testing

Run the whole gate from the repository root:

```powershell
.\tools\verify_all.ps1          # everything
.\tools\verify_all.ps1 -Quick   # without the build, offline check, cargo test, pytest, PDF check and UI end-to-end
```

It runs syntax checks, `cargo check`, TypeScript, Vitest, Clippy, Rustfmt,
ESLint, Prettier, the OCR engine check, quality gates, coverage audit, the
frontend build, the offline check, `cargo test`, pytest, a PDF output check, the UI end-to-end tests and a check
that protected files are unchanged.

The OCR engine check needs Tesseract and the UI end-to-end tests need
Playwright's Chromium (`npx playwright install chromium`); a skipped step
counts as not verified. The test quality gates enforce traceability (every
test file cites a requirement) and no weakening (no skipped or ignored test);
see the
[README](https://github.com/harshtitus/Redactify/blob/main/README.md#quality-gates-verification).

| Suite | Command |
|---|---|
| Rust | `cargo test --manifest-path src-tauri/Cargo.toml` |
| Frontend | `npx vitest run` |
| Python | `.\.venv\Scripts\python.exe -m pytest -q` |
| UI end-to-end | `npm run e2e:ui` |

The `redactify/` Python package is an independent second engine over the same
rules, so the tests check the app against something other than itself.

Tests never use real documents, and no test may be skipped or weakened to pass.
