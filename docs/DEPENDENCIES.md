# Redactify — Dependencies

This file lists everything needed to build Redactify with `.\tools\build_app.ps1`
and to launch it on Windows 10/11 x64, and every production dependency with its
purpose, licence, network behaviour and security notes. It is derived from
`src-tauri/Cargo.toml`, `package.json` and `requirements.txt`; the lockfiles
(`src-tauri/Cargo.lock`, `package-lock.json`, `requirements.lock.txt`) hold the
exact resolved versions.

**Needed for:** **Build** = `build_app.ps1 -Quick`; **Full** = also the default
`build_app.ps1` (installers and tests); **Run** = launching the app;
**Optional** = one specific test or tool.

No environment variables are required to build or run Redactify.

## Quick setup

| Step | Command |
|---|---|
| 1. C++ Build Tools and Windows SDK | `winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"` |
| 2. Rust (MSVC host, 1.94 or later) | `rustup default stable-x86_64-pc-windows-msvc` |
| 3. Node.js 18 or later, then frontend packages | `npm install` |
| 4. Python 3.13 venv (Full only) | `py -3.13 -m venv .venv` then `.\.venv\Scripts\python.exe -m pip install -r requirements.txt -r requirements.lock.txt pytest` |
| 5. Build | `.\tools\build_app.ps1 -Quick` or `.\tools\build_app.ps1` |

## C / C++ (native toolchain)

| Item | Version | Needed for | Notes |
|---|---|---|---|
| Microsoft C++ Build Tools (or Visual Studio) | 2022 or later | Build | Workload "Desktop development with C++" (`Microsoft.VisualStudio.Workload.VCTools`). Supplies `link.exe` and the MSVC runtime libraries. |
| Windows SDK | 10.0.x (any current) | Build | Added by `--includeRecommended` or selected in the installer. Provides `kernel32.lib`, `user32.lib`, `ntdll.lib` and the other import libraries. Without it linking fails with `LNK1181: cannot open input file 'kernel32.lib'`. |
| PDFium (prebuilt `pdfium.dll`) | chromium/8193 (`src-tauri/pdfium/VERSION`) | Build, Run | In the repository; loaded at run time, never linked, shipped beside the executable. BSD-3-Clause or Apache-2.0 (see `src-tauri/pdfium/THIRD-PARTY-LICENSES.txt`). Nothing to install. |

`rustc` finds MSVC and the Windows SDK on its own. Neither a `LIB` variable nor a
`src-tauri/.cargo/config.toml` is needed. If linking only works after setting
`LIB` by hand, the SDK component is missing or damaged: repair the Build Tools
install instead.

## Rust

| Item | Version | Needed for | Notes |
|---|---|---|---|
| Rust toolchain via rustup | 1.94 or later, `stable-x86_64-pc-windows-msvc` | Build | 1.94 is `rten` 0.26's MSRV, the highest in the graph. Use the MSVC host, not `-gnu`. |
| `clippy`, `rustfmt` (`rustup component add clippy rustfmt`) | with the toolchain | Required for `verify_all.ps1` | Static analysis and formatting (TRD §2.1): the gate's `clippy` and `rustfmt` checks. The build does not need them. |
| `cargo-audit` (`cargo install cargo-audit --locked`) | 0.23 or later | Optional | Dependency advisory check (see the audit section). |

Cargo fetches the crates on the first build, which needs the network once (or a
populated `~/.cargo/registry`).

### Crates (`[dependencies]`)

| Package | Purpose | Licence | Network | Security considerations | Required at |
|---|---|---|---|---|---|
| `tauri` 2.12 | Desktop runtime and IPC | MIT or Apache-2.0 | No (IPC only) | The capability system (`capabilities/default.json`) limits the webview to declared commands | Runtime |
| `tauri-plugin-dialog` 2.8 | File picker and dialogs | MIT or Apache-2.0 | No | Uses the OS file picker; paths are validated in Rust before any filesystem access. Pulls in `tauri-plugin-fs` transitively | Runtime |
| `serde` / `serde_json` | Serialisation for typed IPC payloads (TRD §9) | MIT or Apache-2.0 | No | Data (de)serialisation only | Runtime |
| `thiserror` | Structured error types (TRD §67) | MIT or Apache-2.0 | No | Variants carry stable codes and safe messages; no sensitive data | Runtime |
| `aes-gcm` | AES-256-GCM encryption for the recovery container (TRD §49) | MIT or Apache-2.0 | No | Maintained crate, never hand-rolled (PRD SEC-012) | Runtime |
| `argon2` | Argon2id password-based key derivation (TRD §50) | MIT or Apache-2.0 | No | Parameters stored in the header so later releases can raise them | Runtime |
| `hkdf` / `hmac` | Key derivation and message authentication for the recovery container | MIT or Apache-2.0 | No | Maintained RustCrypto crates | Runtime |
| `sha2` | SHA-256 hashing (TRD §51) | MIT or Apache-2.0 | No | Container integrity and document hashes | Runtime |
| `rand` | Cryptographically secure salt and nonce | MIT or Apache-2.0 | No | OS CSPRNG; salt and nonce are never derived from the password, plaintext or a counter (PRD SEC-009, SEC-011) | Runtime |
| `zeroize` | Wiping secrets when they go out of scope | MIT or Apache-2.0 | No | Keys and derived material are cleared on drop | Runtime |
| `lopdf` 0.47 | PDF parsing and rewriting | MIT | No | Local, deterministic parsing | Runtime |
| `pdfium-render` 0.9.6 | Reading and editing PDFs through PDFium (TRD §37.5, DEF-15) | MIT or Apache-2.0 | No | Binds `pdfium.dll` at run time; `thread_safe` serialises access | Runtime |
| `flate2` / `weezl` | zlib (FlateDecode) and LZW streams | MIT or Apache-2.0 | No | Codec only | Runtime |
| `font-kit` | Enumerating installed fonts | MIT or Apache-2.0 | No | Read-only metadata via DirectWrite; fonts are referenced by name, never embedded or modified | Runtime |
| `zip` 9 | Reading and writing OOXML (DOCX/XLSX/PPTX) packages | MIT | No | Only the `deflate` feature is enabled; `[Content_Types].xml` is validated | Runtime |
| `csv` | CSV parsing | MIT or Unlicense | No | Local parsing only | Runtime |
| `image` 0.25 | PNG, JPEG, TIFF, BMP, GIF decode/encode | MIT or Apache-2.0 | No | Only the listed codecs are enabled | Runtime |
| `html5ever` 0.39 | WHATWG HTML parsing (TRD §33) | MIT or Apache-2.0 | No | Real tokeniser with exact source spans; never evaluates script | Runtime |
| `regex` / `fancy-regex` | Rule engine; `fancy-regex` adds the look-arounds the preset patterns need | MIT or Apache-2.0 / MIT | No | Compile errors are reported as invalid rules | Runtime |
| `aho-corasick` 1.1 | Multi-literal search for literal rules, chiefly job-scoped reference lists of up to 100 000 values (TRD §59.6): one pass over a segment instead of one regex per value | Unlicense or MIT | No | Literal matching only, no regex syntax; local and deterministic. Already in the tree through `regex` | Runtime |
| `rust-stemmers` | English Porter stemmer for label derivation and inflection grouping | MIT or BSD-3-Clause | No | Pure Rust, no data files | Runtime |
| `encoding_rs` | Character-encoding handling | (Apache-2.0 or MIT) and BSD-3-Clause | No | Local only | Runtime |
| `unicode-normalization` | Unicode Normalization Forms for matching (TRD §16) | MIT or Apache-2.0 | No | Matching keeps a map back to original offsets | Runtime |
| `base64` | Encoding rendered page previews for IPC (D-143) | MIT or Apache-2.0 | No | Encoding only | Runtime |
| `tempfile` | Temporary files in a controlled location | MIT or Apache-2.0 | No | Removed when no longer needed | Runtime |
| `dunce` | Windows path normalisation | CC0-1.0 or MIT-0 or Apache-2.0 | No | Path helper only | Runtime |
| `chrono` | Timestamps (with `serde`) | MIT or Apache-2.0 | No | Local clock only | Runtime |
| `log` / `env_logger` | Diagnostic logging | MIT or Apache-2.0 | No | Never receives document text, passwords or keys (PRD SEC-024) | Runtime |

`quick-xml` and `markup5ever` are in `Cargo.lock` only as transitive
dependencies; the application code does not use them directly.

### OCR feature `ocr` (on by default)

| Crate | Purpose | Notes |
|---|---|---|
| `ocrs` 0.13 | Locally bundled OCR engine (TRD §2.1, §34) | MIT or Apache-2.0. Pure Rust: no system library, no vcpkg, no separate install. The build uses the vendored, patched copy in `src-tauri/vendor/ocrs` (`[patch.crates-io]`), which adds per-character confidence. |
| `rten` 0.26 | ONNX runtime used by `ocrs` | MIT or Apache-2.0. Pinned to the minor version `ocrs` 0.13 uses: a second `rten` would be a different type and would not compile. |
| `rten-imageproc` 0.26, `rten-tensor` 0.26 | Rotated boxes and arrays for the text detector (`formats/ocr_detect.rs`) | MIT or Apache-2.0. Already in the graph through `ocrs`; now also used directly. |

| Model in `src-tauri/models/` | Purpose | Licence and source |
|---|---|---|
| `text-detection-ppocrv6-tiny.onnx` (1.8 MB) | Finds the text in an image (D-171) | Apache-2.0, PaddlePaddle, `PP-OCRv6_tiny_det_onnx` |
| `text-recognition.onnx` | Reads each line | CC-BY-SA-4.0, the `ocrs` project |

Hashes, links and the licence text are in `src-tauri/models/README.md`. The models
are in the repository and ship with the app (`bundle.resources` in
`tauri.conf.json`). A folder named by `REDACTIFY_OCR_MODELS` must hold both files
under these names. Nothing is downloaded at build or
run time for OCR. Recognition is Latin-script only.

### Build-time crates (`[build-dependencies]`)

| Package | Purpose |
|---|---|
| `tauri-build` 2.0 | Tauri build-time code generation |

## JavaScript / TypeScript

| Item | Version | Needed for | Notes |
|---|---|---|---|
| Node.js and npm | 18 or later | Build | Run `npm install` in the repository root. `build_app.ps1` stops if `node_modules` has no Tauri CLI. |

Each Tauri package must have the same minor version on the JS and Rust sides;
`tauri build` refuses a mismatch. It compares every `@tauri-apps/plugin-*`
folder present in `node_modules`, not only the packages in `package.json`.

The frontend does not use `@tauri-apps/plugin-fs`, so it is not in
`package.json`, while the Rust crate `tauri-plugin-fs` comes in through
`tauri-plugin-dialog`. If a build stops with
`tauri-plugin-fs (v2.7.x) : @tauri-apps/plugin-fs (v2.x.y)`, a stale package was
left in `node_modules` by an earlier install. Run `npm prune` (or `npm ci`) to
make `node_modules` match `package-lock.json`; do not add the package to
`package.json`.

### Runtime packages (`dependencies`)

| Package | Purpose | Licence | Network | Security considerations |
|---|---|---|---|---|
| `@tauri-apps/api` | Typed Tauri IPC bridge | MIT or Apache-2.0 | No | Same IPC contract as the Rust side; no broad permissions |
| `@tauri-apps/plugin-dialog` | JavaScript side of the dialog plugin | MIT or Apache-2.0 | No | Paths are validated again in Rust |
| `react` / `react-dom` 18 | UI framework | MIT | No | Client-side rendering only |
| `zustand` | State management | MIT | No | In-memory store |
| `docx-preview` | Rendering DOCX previews in the window | Apache-2.0 | No | Renders local bytes only |

### Build and test packages (`devDependencies`, not bundled)

| Package | Purpose |
|---|---|
| `@tauri-apps/cli` | `tauri dev` / `tauri build` |
| `vite` / `@vitejs/plugin-react` | Dev server, bundler, React JSX |
| `typescript` / `@types/react` / `@types/react-dom` | Type checking |
| `vitest` / `jsdom` / `@testing-library/jest-dom` / `@testing-library/react` / `@testing-library/user-event` | Unit tests |
| `@playwright/test` | UI end-to-end tests |
| `eslint` / `@eslint/js` / `typescript-eslint` / `globals` | Linting |
| `prettier` | Formatting |

## Python

Python is the reference engine and test suite only; the shipped app does not use
it. `build_app.ps1 -Quick` does not need it.

| Item | Version | Needed for | Notes |
|---|---|---|---|
| Python | 3.13 or later | Full | The suite uses `Path.read_text(newline=...)`, which 3.13 added. |
| Virtual environment `.venv\` | — | Full | Create it on this machine. A `.venv` copied from another machine points at that machine's interpreter (`home =` in `.venv\pyvenv.cfg`) and fails with "python.exe not found". |

Packages (`requirements.txt`; pinned set in `requirements.lock.txt`): `cryptography`,
`pypdf`, `python-docx`, `openpyxl`, `python-pptx`, `pillow`, `pytesseract`,
`pymupdf`, `pyyaml`, `regex`, plus `pytest` for the suite. None may make a
network call (PRD SEC-030). The documentation site uses `requirements-docs.txt`
(`zensical` and its dependencies).

## Other tools (optional)

| Item | Needed for | Notes |
|---|---|---|
| Tesseract OCR 5.4 or later (`winget install UB-Mannheim.TesseractOCR`) | Required for `verify_all.ps1` | The gate's `ocr-engine` check FAILS without it. pytest only skips its OCR tests, and the build does not need it. Selected through `REDACTIFY_OCR_BIN` (`verify_all.ps1` sets it when `C:\Program Files\Tesseract-OCR\tesseract.exe` exists). The app itself uses `ocrs`. |
| Playwright Chromium (`npx playwright install chromium`) | Required for a full `verify_all.ps1` | UI end-to-end step; without it the step reports SKIP, which counts as not verified. |
| Git | Optional | Protected-diff check in `verify_all.ps1`. |

## Build-time downloads (full build only)

The installer step of `tauri build` downloads WiX (MSI), NSIS and the ~295 MB
WebView2 offline installer the first time (`webviewInstallMode` is
`offlineInstaller`). `-Quick` downloads none of them.

## Running the app

| Item | Needed for | Notes |
|---|---|---|
| Windows 10/11 x64 | Run | |
| Microsoft Edge WebView2 Runtime | Run | Present on current Windows 10/11; the installers embed the offline installer. |

## Dependency audit status

The release workflow runs all three audits and stops on a failure; this section
holds the dated result and is refreshed at least once per release (TRD 1.4
§2.3, D-161).

| Date | Tool | Result |
|---|---|---|
| 2026-12-19 | `cargo audit` (cargo-audit 0.23.0) | 0 vulnerabilities, 7 warnings (below) |
| 2026-12-19 | `npm audit --omit=dev` | 0 vulnerabilities |
| 2026-12-19 | `pip-audit -r requirements.txt` (pip-audit 2.10.1) | No known vulnerabilities |

### `cargo audit` (2026-12-19, cargo-audit 0.23.0, `src-tauri/Cargo.lock`, 565 crates)

0 vulnerabilities after `serde_json` was updated 1.0.154 -> 1.0.157 the same
day. The first run that day reported 3, all in `serde_json` 1.0.154 and all fixed
in 1.0.157: RUSTSEC-2026-0649 (deserialising `RawValue` from a map skips JSON
validation), RUSTSEC-2026-0650 (parsing a `Value` from untrusted input can
overflow the stack) and RUSTSEC-2026-0659 (a `bool` map key can produce a
non-UTF-8 error message).

7 warnings: `chrono` 0.4.45 unmaintained (RUSTSEC-2026-0543);
`proc-macro-error` 1.0.4 unmaintained (RUSTSEC-2024-0370, transitive); `glib`
0.18.5 unsound (RUSTSEC-2024-0429, transitive via `font-kit`); `rustix` 1.1.5
unsound (RUSTSEC-2026-0486, transitive); `serde`, `serde_core` and
`serde_derive` 1.0.229 yanked.

The `lopdf` advisory RUSTSEC-2026-0187 recorded on 2026-10-17 is no longer
reported at `lopdf` 0.47.

### Earlier results (2026-10-17, pre-deployment hardening pass; superseded by the 2026-12-19 table above)

| Tool | Result |
|---|---|
| `cargo audit` | Superseded by the 2026-12-19 run above. At the time the three `zip` advisories (RUSTSEC-2026-0367/0368/0369) were cleared by upgrading `zip` 2.1 -> 9.0. |
| `npm audit --omit=dev` | 0 vulnerabilities. All findings were in devDependencies (`vite`, `vitest`, `esbuild`, `tinypool`, `source-map-js`, `vite-node`, `@vitest/mocker`), which are not bundled. Clearing them needs Vite 5 -> 6/7 and Vitest 2 -> 4, tracked separately. |
| `pip-audit -r requirements.txt` | No known vulnerabilities. Test-only Python environment. |
