---
title: "Developers: start here"
description: "Build Redactify from source, run it in development, and find where each part of the code lives."
---

# Start here

## Requirements

Node.js 18+, Rust 1.94+ (MSVC), Microsoft C++ Build Tools with the Windows SDK,
the WebView2 runtime, and Python 3.13 for the tests. The full gate also needs
Tesseract and Playwright Chromium. Install commands for each:
[`docs/DEPENDENCIES.md`](https://github.com/harshtitus/Redactify/blob/main/docs/DEPENDENCIES.md).

## Run and build

```powershell
npm install
npx tauri dev                 # run in development
npx tauri build --no-bundle   # src-tauri\target\release\redactify.exe
npx tauri build               # also the MSI and NSIS installers
```

`tools\build_app.ps1` builds both installers, then runs `cargo test` and pytest
(`-Quick`: the executable only). OCR is a default Cargo feature; build without
it using `--no-default-features`. Building the installers may download WiX,
NSIS and WebView2; the app itself never uses the network.

## Where the code is

| To change | Look in |
|---|---|
| Screens and dialogs | `src/components/`, sequencing in `src/App.tsx` |
| Frontend state and calls to the backend | `src/stores/`, `src/services/` (`tauriClient.ts`) |
| Commands the frontend calls | `src-tauri/src/commands/`, registered in `lib.rs` |
| A redaction job | `commands::redaction::apply_redactions` -> `RedactionRequest::resolved_replacement_mode` -> `engine::pipeline::run_pipeline` |
| Matching, overlaps, tags | `src-tauri/src/engine/` (`matcher`, `overlap`, `replacement`, `labelling`) |
| One file format | `src-tauri/src/formats/` (one adapter per format; OCR in `ocr_detect.rs` and `ocr.rs`) |
| Recovery files and encryption | `src-tauri/src/recovery/`, `src-tauri/src/crypto/` |
| Restoring AI-edited documents | `src-tauri/src/placeholder/`, `reconciliation/`, `restoration/` |
| Checking the output | `src-tauri/src/verification/` |
| Presets and settings | `src-tauri/src/presets.rs`, `src-tauri/src/storage/` |
| Python reference engine (tests only) | `redactify/` |

To reproduce a job, go through the command path, not `run_pipeline` directly.
Next: [architecture](architecture.md), [testing](testing.md),
[specifications](specs.md).
