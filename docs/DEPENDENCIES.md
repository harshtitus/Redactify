# Redactify — Production Dependencies

This file lists every production dependency, its purpose, licence, whether it executes locally,
whether it introduces network behaviour, security considerations, and whether it is required at
runtime or build time. The list is derived from `Cargo.toml` ([dependencies]) and `package.json`
(dependencies). Optional features are called out.

## Rust dependencies (Cargo.toml)

| Package | Purpose | Licence | Local execution | Network behaviour | Security considerations | Required at |
|---|---|---|---|---|---|---|
| `tauri` | Desktop runtime and IPC | MIT or Apache-2.0 | Yes | No (IPC only) | Capability system limits the webview to declared commands; no fs/http/shell permissions by default | Runtime |
| `tauri-plugin-dialog` | File picker and dialogs | MIT or Apache-2.0 | Yes | No | Uses the OS file picker; paths are validated in Rust before any filesystem access | Runtime |
| `serde` / `serde_json` | Serialisation for typed IPC payloads (TRD §9) | MIT or Apache-2.0 | Yes | No | Does not execute code; only (de)serialises data structures | Runtime |
| `thiserror` | Structured error types (TRD §56) | MIT | Yes | No | Error variants carry stable codes and safe messages; no sensitive data in variants | Runtime |
| `aes-gcm` | AES-256-GCM encryption for the recovery container | MIT or Apache-2.0 | Yes | No | Uses a maintained cryptographic crate; never hand-rolled (PRD SEC‑012) | Runtime |
| `argon2` | Argon2id password hashing for key derivation | MIT or Apache-2.0 | Yes | No | Uses a maintained password‑hashing crate; parameters are stored in the header so future releases can raise them without breaking older files (TRD §41) | Runtime |
| `sha2` | SHA‑256 hashing (TRD §42) | MIT or Apache-2.0 | Yes | No | Used only for container integrity and document hashes; never exposed to the user | Runtime |
| `rand` | Cryptographically‑secure random salt and nonce | MIT or Apache-2.0 | Yes | No | Uses the OS CSPRNG via `rand`; neither salt nor nonce is derived from the password, plaintext or a counter (PRD SEC‑009, SEC‑011) | Runtime |
| `zeroize` | Zeroising secrets when they go out of scope | MIT or Apache-2.0 | Yes | No | Guarantees keys and derived material are wiped from memory when dropped | Runtime |
| `lopdf` | PDF parsing and text extraction | MIT | Yes | No | Never executes remote code; all parsing is local and deterministic. **Known issue:** RUSTSEC-2026-0187 (stack overflow via deeply nested PDF objects); upgrade 0.32 → 0.42 requires breaking API migration across PDF adapter, tracked separately | Runtime |
| `font-kit` | Enumerating the fonts installed on the OS | MIT or Apache-2.0 | Yes | No | Read-only enumeration of installed font metadata (names, metrics, ASCII advance widths) via DirectWrite on Windows; the fonts themselves are referenced by name in the output, never embedded or modified | Runtime |
| `zip` | Reading OOXML (DOCX/XLSX/PPTX) as a ZIP archive | MIT or Apache-2.0 | Yes | No | Validates `[Content_Types].xml` to reject non‑OOXML ZIPs; never executes remote code | Runtime |
| `quick-xml` | Parsing the XML inside OOXML packages | MIT | Yes | No | Streaming, non‑allocating XML parser; never executes remote code | Runtime |
| `csv` | Streaming CSV parser | dual MIT/Apache-2.0 | Yes | No | Configured to treat the first row as data, not a header; never executes remote code | Runtime |
| `image` | Decoding/encoding PNG, JPEG, TIFF, BMP, GIF for image redaction | MIT | Yes | No | Never executes remote code; all image manipulation is local | Runtime |
| `html5ever` / `markup5ever` | HTML parsing per WHATWG spec (TRD §31) | MIT | Yes | No | Real tokeniser that reports exact source spans; never executes remote code or evaluates script | Runtime |
| `regex` | Regular‑expression engine for the rule engine | MIT or Apache-2.0 | Yes | No | Used only when `MatchType::Regex` is selected; compilation errors are caught and reported as `InvalidRule` | Runtime |
| `encoding_rs` | Unicode‑aware case folding and normalisation for literal/phrase matches | MIT or Apache-2.0 | Yes | No | Enables case‑insensitive matching without normalising the document (which would shift offsets) | Runtime |
| `base64` | Encoding a rendered page preview (PNG) for the IPC reply, D-143 | MIT or Apache-2.0 | Yes | No | Encodes bytes only; already in the lock file through other crates, version 0.22 | Runtime |
| `tempfile` | Creating temporary files in a controlled location | MIT or Apache-2.0 | Yes | No | Files are created in an application‑managed location and removed when no longer required | Runtime |
| `dunce` | Windows‑specific path‑case normalisation (used by the validator) | MIT or Apache-2.0 | Yes | No | Purely a path‑normalisation helper; never executes remote code | Runtime |
| `log` / `env_logger` | Structured logging (diagnostic only; never logs sensitive data) | MIT or Apache-2.0 | Yes | No | Logging is opt‑in and never receives document text, passwords or keys (PRD SEC‑024) | Runtime |

### OCR feature (on by default)

| Feature | Crate | Purpose | Notes |
|---|---|---|---|
| `ocr` | `ocrs` | Locally‑bundled OCR engine (TRD §2.1, §32) | MIT or Apache‑2.0. Pure Rust: it needs no system library, no vcpkg and no separate install, which is what makes a locally bundled engine possible. It is ON by default (`default = ["ocr"]`), because with it off the application cannot inspect an image at all and every document holding one is reported as not fully sanitised. |
| `ocr` | `rten` | ONNX model runtime used by `ocrs` | MIT or Apache‑2.0. Pinned to the same minor version `ocrs` 0.13 depends on: `OcrEngineParams` takes an `rten::Model`, so a second copy of `rten` at another version would be a different type. |

The two models the engine runs, `src-tauri/models/text-detection.onnx` (2.5 MB) and
`src-tauri/models/text-recognition.onnx` (9.7 MB), ship with the application (they are listed in
`tauri.conf.json` under `bundle.resources`). **Nothing is downloaded at build time or at run
time**: the models are files in the repository, and the engine reads them from the app directory.
Recognition is Latin‑script only, so `ocr_language` is recorded for the report rather than used to
select a model. The engine executes locally and never phones home.

## Python dependencies (requirements.txt)

Python 3.13 or later is required to run the pytest suite: the suite uses
`Path.read_text(newline=...)`, an argument 3.13 added. The Tesseract binary
(5.5.x) is an optional external dependency, selected through
`REDACTIFY_OCR_BIN`; without it the OCR tests skip with an explicit reason
rather than fail.

## Node.js dependencies (package.json)

| Package | Purpose | Licence | Local execution | Network behaviour | Security considerations | Required at |
|---|---|---|---|---|---|---|
| `@tauri-apps/api` | Typed Tauri IPC bridge | MIT | Yes | No | Uses the same IPC contract as the Rust side; the frontend never receives broad permissions | Runtime |
| `@tauri-apps/plugin-dialog` | Dialogs from the Rust plugin exposed to JavaScript | MIT | Yes | No | Mirrors the Rust plugin; paths are validated again in Rust | Runtime |
| `react` / `react-dom` | UI framework | MIT | Yes | No | Pure‑client rendering; no network calls are made by these packages | Runtime |
| `zustand` | State management | MIT | Yes | No | In‑memory store; never serialises to the network | Runtime |

## Build‑time only dependencies

These appear in `Cargo.toml` ([build-dependencies]) or `package.json` (devDependencies) and are not
bundled with the final application.

| Package | Purpose | Required at |
|---|---|---|
| `tauri-build` | Tauri build‑time code generation | Build time |
| `@tauri-apps/cli` | Tauri CLI for `tauri dev` / `tauri build` | Build time |
| `@testing-library/jest-dom` / `@testing-library/react` / `@testing-library/user-event` | Vitest‑testing‑library integrations | Build time (test execution) |
| `@types/react` / `@types/react-dom` | TypeScript definitions for React | Build time |
| `@vitejs/plugin-react` | Vite plugin for React JSX | Build time |
| `jsdom` | DOM implementation for Vitest | Build time |
| `typescript` | TypeScript compiler | Build time |
| `vite` | Development server and build tool | Build time |
| `vitest` | Unit test runner | Build time |
| `eslint` / `@eslint/js` / `typescript-eslint` | Linter for TypeScript and JSX | Build time |
| `prettier` | Code formatter | Build time |
## Dependency audit status (2026-10-17, pre-deployment hardening pass)

| Tool | Result |
|---|---|
| cargo audit | 1 open HIGH: lopdf RUSTSEC-2026-0187 (stack overflow via deeply nested PDF objects; upgrade requires 0.32 -> 0.42, a breaking API migration across the PDF adapter, tracked separately). 2 accepted warnings with no fix available: proc-macro-error (unmaintained, transitive via 	hiserror-adjacent macros) and glib (unsound iterator impls, transitive via ont-kit). The three zip advisories (RUSTSEC-2026-0367/0368/0369) were cleared by upgrading zip 2.1 -> 9.0. |
| 
pm audit --omit=dev | 0 vulnerabilities. All findings are in devDependencies (ite, itest, esbuild, 	inypool, source-map-js, ite-node, @vitest/mocker), which are not bundled in the application. Upgrading Vite past the advisories requires a major-version migration (Vite 5 -> 6/7, Vitest 2 -> 4) and is tracked separately; the affected code paths (dev server, test runner) never ship. |
| pip-audit -r requirements.txt | No known vulnerabilities. Test-only Python environment. |
