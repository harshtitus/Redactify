---
title: "Build Redactify from source"
description: "Build and run Redactify, a Tauri 2 desktop app with a Rust backend and React frontend, from source on Windows."
---

# Build from source

## Requirements

| Tool | Version |
|---|---|
| Node.js and npm | 18 or later |
| Rust (MSVC toolchain) | 1.94 or later |
| Microsoft C++ Build Tools | "Desktop development with C++", with the Windows SDK |
| Microsoft Edge WebView2 Runtime | current |
| Python | 3.13 or later (tests only) |
| Tesseract OCR, Playwright Chromium | for the full verification gate only |

Every dependency, with install commands, is listed in
[DEPENDENCIES.md](https://github.com/harshtitus/Redactify/blob/main/docs/DEPENDENCIES.md).
See also the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/).

## Run in development

```powershell
npm install
npx tauri dev
```

## Build

```powershell
npx tauri build --no-bundle   # executable only: src-tauri\target\release\redactify.exe
npx tauri build               # also the MSI and NSIS installers
```

Building the installers may download the WiX and NSIS tools and the WebView2
offline installer. The application itself never uses the network.

`tools\build_app.ps1` builds the executable and both installers, then runs
`cargo test` and pytest (`-Quick` builds the executable only). OCR is on by default; build without it with
`cargo build --manifest-path src-tauri/Cargo.toml --no-default-features`.

## Project layout

```text
src/          React + TypeScript frontend
src-tauri/    Rust backend and Tauri shell: engine, formats, crypto, recovery, verification
redactify/    Python reference engine used by the tests
tests/        pytest suite
tools/        build, launch and verification scripts
docs/         product, technical and security documents
website/      this website
```

The full requirements are in the
[technical requirements document](https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md) and the
[decision log](https://github.com/harshtitus/Redactify/blob/main/docs/IMPLEMENTATION_DECISIONS.md).
