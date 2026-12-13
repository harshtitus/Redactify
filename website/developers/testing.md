---
title: "Testing"
description: "How Redactify is tested: Rust, Vitest, pytest with an independent Python reference engine, UI end-to-end tests and the one-command verification gate."
---

# Testing

Run the whole gate from the repository root:

```powershell
.\tools\verify_all.ps1          # everything
.\tools\verify_all.ps1 -Quick   # no test suites
```

It runs syntax checks, `cargo check`, TypeScript, Vitest, the OCR engine check,
quality gates, coverage audit, `cargo test`, pytest, a PDF output check, the UI
end-to-end tests and a check that protected files are unchanged.

| Suite | Command |
|---|---|
| Rust | `cargo test --manifest-path src-tauri/Cargo.toml` |
| Frontend | `npx vitest run` |
| Python | `.\.venv\Scripts\python.exe -m pytest -q` |
| UI end-to-end | `npm run e2e:ui` |

The `redactify/` Python package is an independent second engine over the same
rules, so the tests check the app against something other than itself.

Tests never use real documents, and no test may be skipped or weakened to pass.
