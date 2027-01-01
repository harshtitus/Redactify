<p align="center">
  <a href="https://github.com/harshtitus/Redactify/releases">
    <img src="src-tauri/icons/redactify-banner.png" alt="Redactify" width="1000">
  </a>
</p>

<p align="center">
  <a href="https://github.com/harshtitus/Redactify/releases"><img src="https://img.shields.io/github/v/release/harshtitus/Redactify?include_prereleases&style=for-the-badge&color=blue" alt="GitHub Release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11-blue?style=for-the-badge&logo=windows&logoColor=white" alt="Platform">
  <img src="https://img.shields.io/badge/offline-100%25-green?style=for-the-badge" alt="Offline">
  <img src="https://img.shields.io/badge/license-MIT-green?style=for-the-badge" alt="License">
  <img src="https://img.shields.io/badge/rust-1.94%2B-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/node-24%2B-green?style=for-the-badge&logo=node.js&logoColor=white" alt="Node.js">
</p>

# Redactify — Offline Document Redaction for Windows

Offline-first desktop document redaction and sanitisation. Redactify redacts
sensitive information from documents entirely offline: no network connection,
cloud service or external API is used at any point.

Redactify implements selected security controls informed by the Australian
Information Security Manual (ISM). It is not claimed to be fully secure or
ISM-certified. See [`docs/SECURITY_MODEL.md`](docs/SECURITY_MODEL.md).

**Documentation:** <https://harshtitus.github.io/Redactify/> has install steps, how-to guides for each
format, the FAQ and the developer documentation.

## Screenshot

<p align="center">
  <img src="docs/assets/screenshots/02-rules-and-preview.png" alt="Redactify window: rules on the left, a document preview with matched values hidden in the middle, and the redaction mode and replacement tag on the right" width="900">
</p>

The preview hides every value the rules matched. The example document is
synthetic.

## Contents

- [Features](#features)
- [Quick start](#quick-start)
- [Build and run](#build-and-run)
- [Using the application](#using-the-application)
- [Known limitations](#known-limitations)
- [Development](#development)
- [Project layout](#project-layout)
- [Configuration](#configuration)
- [Documentation](#documentation)
- [AI assistance](#ai-assistance)
- [Contributing](#contributing)
- [License](#license)

## Features

- Document selection through the system file picker, with metadata inspection.
- Rule matching: literal, phrase and regular-expression rules with case
  sensitivity, whole-word matching and Unicode support.
- Built-in presets (Personally Identifiable Information, Financial,
  Credentials, Legal, Project) plus user-defined custom rules and presets. You
  can add your own words to each built-in preset from text files (see
  *Configuration*).
- Reference lists: import a TXT or CSV list of values (for example staff names)
  for the open document; the list is held in memory only.
- Preset files are unsigned. You can mark a file as trusted; it is remembered by
  its SHA-256, which does not show who made it.
- AI-assisted round trip: a reversible job with `Labelled` tags can restore
  approved values into an edited copy (rehydration) for DOCX, TXT, Markdown,
  CSV, JSON, HTML, PPTX, XLSX and PDF. Images cannot be rehydrated or restored. A
  returned PDF is read with the bundled PDFium library (`pdfium/` beside the
  program); a restored value may be drawn in a different font from its line.
  Nothing is restored until you approve it.
- PDF clean-up: attached files and XMP metadata are removed from the redacted
  PDF. Attached files are not inspected, and the output no longer carries them.
- Auto-Detect: a review tab that proposes likely sensitive values (structured
  identifiers, value shapes and contextual cues) for you to select and turn
  into rules.
- Replacement modes: `Labelled` (the default, `[RDT-<LABEL>-<NNNN>]`, prefix
  configurable), `Fixed` (`[RDT]`, configurable) and `Blank` (space fill, which
  keeps the value's length). A PDF job uses the mode the panel shows.
- Reversible redaction: sanitised output plus an encrypted `.rcpt`
  recovery container (AES-256-GCM, Argon2id), with password-protected
  restoration and integrity verification. Available in every replacement mode,
  for every supported format except standalone images, which can only be
  redacted irreversibly. For a scanned PDF page, see Known limitations.
- Irreversible redaction: no recovery mapping is retained, with a clear
  warning that restoration is unavailable. An irreversible DOCX job also ships
  no restore bookkeeping inside the document.
- Metadata and structure: document metadata, and PDF bookmark titles, are run
  through the same rules as the body text.
- Draw-a-box redaction (PDF and images, irreversible only): mark rectangles
  on a page and everything under them is removed, for content no rule can
  describe, such as a signature or a photograph. See
  [Using the application](#using-the-application).
- Output verification: the output is re-opened and the rules re-run to confirm
  no residual content remains.
- Supported formats: TXT, CSV, JSON, Markdown, HTML, PDF, DOCX, XLSX, PPTX,
  PNG, JPEG, TIFF, BMP, GIF. See [`docs/FORMAT_SUPPORT.md`](docs/FORMAT_SUPPORT.md)
  for per-format notes.
- OCR for images and scanned PDFs, run locally and on by default (see
  [OCR](#ocr)).

## Install

<p align="center">
  <a href="https://github.com/harshtitus/Redactify/releases"><img src="https://img.shields.io/github/v/release/harshtitus/Redactify?include_prereleases&style=for-the-badge&color=blue" alt="GitHub Release"></a>
  <a href="https://github.com/harshtitus/Redactify/releases"><img src="https://img.shields.io/badge/Windows%2010%2F11-1.0.0-blue?style=for-the-badge&logo=windows11&logoColor=white" alt="Windows 10/11"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-brightgreen?style=for-the-badge&logo=opensource&logoColor=white" alt="License"></a>
</p>

### Download

Published releases appear on [GitHub Releases](https://github.com/harshtitus/Redactify/releases).
If none is listed, [build the installers](#build-the-windows-installers) from source.

### Verify

Each release lists the SHA-256 of every installer in its release notes. Check
the file you downloaded against it:

```powershell
Get-FileHash -Algorithm SHA256 Redactify_1.0.0_x64_en-US.msi
Get-FileHash -Algorithm SHA256 Redactify_1.0.0_x64-setup.exe
```

The value must match the one in the release notes. A release built by the
release workflow also carries the same values in `SHA256SUMS.txt`.

### Choose an installer

<table>
<tr><td align="center"><strong>MSI</strong><br><code>Redactify_1.0.0_x64_en-US.msi</code></td><td align="center"><strong>NSIS</strong><br><code>Redactify_1.0.0_x64-setup.exe</code></td></tr>
<tr><td>System-wide install, requires administrator<br>Suitable for IT deployment via Group Policy.</td><td>Per-user install, no administrator required<br>Installs to `%LOCALAPPDATA%\Redactify`</td></tr>
</table>

### SmartScreen warning

The installers are **unsigned** (owner decision D-5). Windows SmartScreen will show a warning:

> "Windows protected your PC"

Click **More info** → **Run anyway**. This warning appears because the installer is not code-signed with an EV/OV certificate. The application itself is fully offline and makes no network connections.

### System requirements

- Windows 10/11 x64
- Microsoft Edge WebView2 Runtime (the installers include the offline WebView2 installer, so installing needs no internet)

### Settings and uninstall

- Settings are stored in `%APPDATA%\Redactify\settings.json` and `%APPDATA%\Redactify\custom-presets.json`
- Uninstall via Windows "Add or remove programs"
- The settings folder is preserved on uninstall (expected)

### Offline guarantee

Redactify makes **zero outbound network connections** at runtime. The application:
- Has no HTTP client linked
- Has no auto-updater
- Has no telemetry or analytics
- Runs entirely offline once installed

## Quick start

<p align="center">
  <a href="#run-in-development"><img src="https://img.shields.io/badge/run%20in%20dev-npx%20tauri%20dev-blue?style=for-the-badge&logo=tauri&logoColor=white" alt="Run in Dev"></a>
  <a href="#build-the-release-binary"><img src="https://img.shields.io/badge/build%20release-npx%20tauri%20build-orange?style=for-the-badge&logo=tauri&logoColor=white" alt="Build Release"></a>
  <a href="#build-with-the-development-wrapper"><img src="https://img.shields.io/badge/build%20wrapper-.%5Ctools%5Cbuild__app.ps1%20--Quick-purple?style=for-the-badge&logo=powershell&logoColor=white" alt="Build Wrapper"></a>
</p>

## Build and run

### Requirements

| Tool | Version | Needed for |
|---|---|---|
| Node.js and npm | 24 or later | Frontend build and the Tauri CLI |
| Rust (MSVC toolchain) | 1.94 or later | Backend and the Tauri shell (1.94 is `rten` 0.26's MSRV, the highest in the dependency graph) |
| Microsoft C++ Build Tools | "Desktop development with C++" workload, with the Windows SDK | Linking the Rust backend on Windows |
| Microsoft Edge WebView2 Runtime | current | Rendering the window (present on current Windows 10/11) |
| Python | 3.13 or later | Optional: the pytest suite only. The suite uses `Path.read_text(newline=...)`, which 3.13 introduced |

The full list of dependencies, grouped by language (C/C++, Rust,
JavaScript/TypeScript, Python), with install commands, is in
[docs/DEPENDENCIES.md](docs/DEPENDENCIES.md). To check what this machine is
missing, run `python tools/doctor.py`: it prints one line per prerequisite with
the command that fixes it, and changes nothing.

The desktop application targets Windows 10/11. The general Tauri 2
prerequisites are listed at <https://v2.tauri.app/start/prerequisites/>.

### Run in development

```powershell
npm install        # once, and after dependency changes
npx tauri dev      # Vite dev server on localhost:1420 plus the app window
```

### Build the release binary

```powershell
npm install
npx tauri build --no-bundle
```

The executable is written to `src-tauri\target\release\redactify.exe`. Run it
directly:

```powershell
.\src-tauri\target\release\redactify.exe
```

`--no-bundle` builds the executable only and needs no packaging tools.

### Build with the development wrapper

```powershell
.\tools\build_app.ps1 -Quick
```

This builds the executable only (no installers, no tests) and writes a
timestamped `.build.log` to the repository root. For a full build with
installers and the complete test suite:

```powershell
.\tools\build_app.ps1
```

The wrapper prints a phase-by-phase progress banner, runs `cargo test` and
`pytest`, and emits a build timing summary at the end. Each test suite's output
appears only when that suite finishes, so the pytest step shows nothing for
about 4 to 5 minutes (measured 2026-12-22); it is not hung. A stray `content`
on the screen there is expected: a test of Windows reserved names writes to
`CON`, which is the console.

### Build the Windows installers

```powershell
npx tauri build
```

This also produces an MSI and an NSIS installer under
`src-tauri\target\release\bundle\`. Tauri may download the WiX and NSIS
packaging tools, and the WebView2 offline installer that it embeds, so that step
can use the network at **build** time. Embedding WebView2 makes each installer
about 300 MB (measured 2026-12-01). The application itself never does.

### Notes

- `cargo build` on its own is not a way to run the app. A plain dev binary
  bakes in the dev URL and shows a browser error page unless the Vite dev
  server is running. Use `npx tauri dev`, or the release binary above.
- `tools\build_app.ps1` and `tools\launch_app.ps1` wrap the build and launch
  steps and write `.build.log`, `.launch.log` and `.launch.err.log` to the
  repository root. `.\tools\build_app.ps1` also builds the installers.
  Both are development aids, not part of the application.
- No environment variables are required to build or run Redactify.

## Using the application

1. **Open File**. The first time, choose the folder you will work in: the app
   opens, imports and saves files only inside it. **Change Folder** picks
   another. Then pick a document.
2. Add rules, tick a preset, or select values on the *Auto-Detect* tab.
3. **Analyse Document** to see every match, and choose **Redacted** in the
   preview to see the document as it will be written, with tags in place.
4. Pick a replacement mode (`Fixed`, `Labelled` or `Blank`) and
   *Irreversible* or *Reversible* (which also writes an encrypted `.rcpt`
   recovery file).
5. **Convert File**, then read the verification report.

Step-by-step guides for PDF, Word, spreadsheets, images, drawn boxes,
restoring and the AI-assisted workflow are on the
[documentation website](https://harshtitus.github.io/Redactify/guides/redact-pdf/).

## Known limitations

Redaction finds only what the rules describe; drawn boxes are PDF and image
only and irreversible; PDF tags can be shrunk or drawn in a substitute font;
some PDF and DOCX metadata fields are kept; the app is tested on Windows only.
The full list is on the
[known limitations page](https://harshtitus.github.io/Redactify/reference/limitations/).

## Development

### Frontend

```text
npm install                 install frontend dependencies
npm run dev                 Vite dev server only
npm run build               typecheck + production frontend build (dist/)
npm run typecheck           TypeScript check
npm test                    Vitest unit tests
npm run lint                ESLint
npm run format:check        Prettier check
npm run format              Prettier write
```

### Backend

Run from the repository root:

```text
cargo test --manifest-path src-tauri/Cargo.toml                       Rust unit + integration tests
cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast        run every test target even if one fails
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings      linting (warnings fail, as in the gate)
cargo fmt --manifest-path src-tauri/Cargo.toml --check                formatting check
npm run e2e:ui                                                        UI end-to-end tests (Playwright, fake backend; needs its Chromium browser)
```

### One-command verification

```powershell
.\tools\verify_all.ps1                    # Full gate (below)
.\tools\verify_all.ps1 -Quick             # skips the frontend build, offline check, cargo test, pytest, the PDF output check and UI end-to-end
.\tools\verify_all.ps1 -SkipQualityGates  # skips the quality gates and the coverage audit
```

The full gate runs, in order: Python syntax, `cargo check`, `tsc`, Vitest,
Clippy, Rustfmt, ESLint, Prettier, the OCR engine check, the quality gates, the
coverage audit, the frontend build, the offline check (`tools/verify_offline.py`),
`cargo test`, pytest, the PDF output check, the UI end-to-end tests and the protected-file check. `tools/verify_all.py` runs the same checks
on any OS (`--quick`, `--skip-quality-gates`).

The script is read-only and prints one line per check. The OCR engine check
fails without Tesseract, and the UI end-to-end step is skipped without
Playwright Chromium (see [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md)). The
protected-file check needs a git repository with at least one commit and is
skipped otherwise. A skipped step is not verified.

### Quality gates verification

```powershell
.\.venv\Scripts\python.exe .\tools\verify_quality_gates.py                       # Python, TypeScript and Rust test files
.\.venv\Scripts\python.exe .\tools\verify_quality_gates.py --skip-rust           # Python and TypeScript only
.\.venv\Scripts\python.exe .\tools\verify_quality_gates.py --language-checkers   # add a per-language table
.\.venv\Scripts\python.exe .\tools\verify_quality_gates.py --verbose             # list every report-only gap
.\.venv\Scripts\python.exe .\tools\verify_quality_gates.py --json                # machine-readable report
```

A static check of the test files: no test is run. **Gates 1 and 7 are
enforced** (a failure exits 1); Gates 2, 3 and 6 are reported as counts, and
Gates 4 and 5 need manual review (owner decision 2026-12-19). Gate 1 accepts a
`Requirement:` tag, a TRD or spec section, a `DEF-n` or `D-n` item or a PRD ID.
Gate 7 fails on `pytest.mark.skip`/`skipif`, an `xfail` without `strict=True`
and a `DEF-n` reason, `#[ignore]`, and `it.skip`/`.only`/`.todo`/`xit`; a
runtime `pytest.skip()` is reported as a warning.

The gates are the seven test quality gates of the test-suite specification
(`docs/REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md` §20):
1. **Traceability** - Every test references a requirement ID
2. **Technique tags** - Tests are tagged with technique
3. **Oracle independence** - Tests don't use the system under test to verify itself
4. **Meaningful failure** - Tests fail when the feature is broken
5. **Determinism** - Tests produce consistent results
6. **Synthetic data** - Tests use synthetic/generated data, not production data
7. **No weakening** - No #[ignore], pytest.mark.skip, xfail, or weakening assertions

### Audit test coverage

```powershell
.\.venv\Scripts\python.exe .\tools\audit_test_coverage.py
```

Checks that every covered row of the TRD §62 testing table
(`docs/TESTING_TABLE_AUDIT.md`) names a test file that exists and contains the
named test. It is a static check: it does not run the tests. Currently 47 of 50
rows are covered and checked (3 marked MISSING).

### OCR

OCR is behind the `ocr` Cargo feature, which is **on by default**. It uses the
pure-Rust `ocrs` engine with `rten`. PP-OCRv6 tiny finds the text and the `ocrs`
model reads it; both ONNX models, in
`src-tauri/models/`, are bundled with the app. No system OCR install is needed
and no network service is called. Recognition is Latin-script only.

To build without OCR:

```powershell
cargo build --manifest-path src-tauri/Cargo.toml --no-default-features
```

Without OCR, images still open, but the app warns that text inside them could
not be inspected, and scanned PDF pages are reported as needing OCR.

### Python reference engine and test suite

The `redactify/` Python package is an independent second engine over the same
ruleset, used by the pytest suite to validate behaviour without testing the
implementation with the implementation. Set up its virtual environment once:

```powershell
py -3.13 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt -r requirements.lock.txt pytest
```

Create `.venv` on the machine that uses it; a copied one points at another
machine's Python and fails. Then run the suite:

```powershell
.\.venv\Scripts\python.exe -m pytest -q
```

It tests the Python engine (`backend: library` in `tests/test_settings.yaml`).
To drive a built executable instead, set `$env:REDACTIFY_ENGINE = "cli"` and
`$env:REDACTIFY_BIN` to its path. The suite's `tests/source_review/` tests also scan the
Rust, TypeScript and config sources for forbidden patterns.

### Python engine verification

```powershell
.\.venv\Scripts\python.exe -m pytest -q
```

The Python tests cover replacement, prefix, numbering, case comparison,
label validation, preset rules, serialisation, recovery and verification.

### Other scripts

```text
scripts/verify-offline.ps1            network-activity review (tools/verify_offline.py also runs in the full gate)
scripts/generate-test-documents.ps1   regenerate the deterministic test fixtures
```

The `tools/` directory also holds PDF and DOCX output probes (for example
`tools/check_docx_layout.py`). `src-tauri/examples/regenerate_test1.rs` and
`regenerate_test1_docx.rs` rebuild the local sample outputs; set
`REDACTIFY_OUT` to write somewhere other than the repository root.

## Project layout

```text
src/            React + TypeScript frontend (Vite, Zustand, Vitest)
src-tauri/      Rust backend and Tauri 2 shell: engine, format adapters,
                crypto, recovery, verification, IPC commands
src-tauri/models/  bundled OCR models
redactify/      Python reference engine, used only by the pytest suite
tests/          pytest suite and generated fixtures
presets/        importable JSON exports of the built-in presets
scripts/        release, offline and fixture verification scripts (PowerShell)
tools/          build/launch wrappers, verification gate, fixture generator
                and PDF/DOCX output probes
docs/           product, technical and security documentation
website/        documentation website pages (Zensical; zensical.toml)
.github/        agent definitions and hooks used for AI-assisted development
```

### Key development scripts

| Script | Purpose |
|---|---|
| `.\tools\build_app.ps1` | Build executable (+ installers with default), run tests, timing summary |
| `.\tools\build_app.ps1 -Quick` | Build executable only (no installers, no tests) |
| `.\tools\launch_app.ps1` | Launch built binary, verify window renders |
| `.\tools\close_app.ps1` | Close every running Redactify window and confirm it has gone (exit 1 if one is left) |
| `.\tools\verify_all.ps1` | Full gate (see [One-command verification](#one-command-verification)) |
| `.\tools\verify_all.ps1 -Quick` | Gate without the frontend build, offline check, cargo test, pytest, the PDF output check and UI end-to-end |
| `.\tools\verify_all.ps1 -SkipQualityGates` | Gate without the quality gates and coverage audit |
| `.\.venv\Scripts\python.exe .\tools\verify_quality_gates.py` | Test quality gates (test-suite spec §20): Gates 1 and 7 enforced, the rest reported |
| `.\.venv\Scripts\python.exe .\tools\audit_test_coverage.py` | Static check of the TRD §62 testing table |
| `.\.venv\Scripts\python.exe .\tools\verify_ai_assisted.py` | AI-assisted workflow check (TXT and DOCX) with independent readers |
| `.\.venv\Scripts\python.exe .\tools\doctor.py` | Check the build prerequisites (Rust, Node, Python, Tesseract, PDFium; WebKitGTK on Linux, Xcode tools on macOS) |

## Configuration

Settings are stored in the operating system's application configuration
directory (`Redactify/` under the platform config dir): `settings.json` and
`custom-presets.json` (your custom presets; on Windows the directory is
`%APPDATA%\Redactify\`). Recovery files are never automatically stored inside the
configuration directory.

**Your own words for the built-in presets.** The *Presets* tab shows a folder
and an *Open folder* button for it,
`%APPDATA%\Redactify\presets\` on Windows (created for you). It holds a starter
file for each preset, `pii.txt`, `financial.txt`, `credential.txt`, `legal.txt`
and `project.txt`, listing what that preset already finds. The built-in rules
are examples you cannot change; you add words to them. Write one word or phrase per line. Blank lines and
lines starting with `#` are ignored. Each word matches as a whole word, ignoring
case, and characters such as `.` or `*` mean themselves, not a pattern. Click
*Reload* in the Presets tab after editing, or restart the app. The app keeps a
copy of the last words it read without a problem (`preset-words.json`, beside
the settings). If you break a file, it goes on using that copy and tells you the
file, line and reason. If you delete a file, it recreates it from the copy. To
remove your words, empty the file rather than deleting it. The words are
added to that preset whenever you tick it. A file over 1 MiB, with more than 1000
words, with a word over 100 characters or a tab, or that is not UTF-8, is not
applied, and the tab says why. The
files are not signed or pinned: they hold words only and can only add redaction.

Built-in presets are compiled into the app (`src-tauri/src/presets.rs`). The
`presets/*.json` files are importable exports of the same definitions,
regenerated with `cargo run --manifest-path src-tauri/Cargo.toml --example export_presets`
and checked for drift by `src-tauri/tests/presets_data.rs`, so change
`presets.rs` and re-export rather than editing the JSON. The Python reference
engine has its own definitions in `redactify/presets.py`.

## Documentation

| Document | Purpose |
|---|---|
| [`docs/REDACTIFY_PRD_1_2.md`](docs/REDACTIFY_PRD_1_2.md) | Product requirements |
| [`docs/REDACTIFY_TRD_1_4.md`](docs/REDACTIFY_TRD_1_4.md) | Technical architecture and requirements |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Architecture overview |
| [`docs/REDACTIFY_UI_UX_IMPLEMENTATION_SPEC.md`](docs/REDACTIFY_UI_UX_IMPLEMENTATION_SPEC.md) | Interface and interaction requirements |
| [`docs/REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md`](docs/REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md) | Test suite and fixture generation |
| [`docs/IMPLEMENTATION_DECISIONS.md`](docs/IMPLEMENTATION_DECISIONS.md) | Recorded implementation decisions |
| [`docs/IPC_SPEC.md`](docs/IPC_SPEC.md) | Tauri command contract |
| [`docs/RECOVERY_FORMAT.md`](docs/RECOVERY_FORMAT.md) | `.rcpt` container format |
| [`docs/FORMAT_SUPPORT.md`](docs/FORMAT_SUPPORT.md) | Per-format support and limitations |
| [`docs/SECURITY_MODEL.md`](docs/SECURITY_MODEL.md) | Implemented security controls |
| [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md) | Dependency audit |
| [`docs/DEPLOYMENT.md`](docs/DEPLOYMENT.md) | Deployment notes |
| [`docs/REQUIREMENT_TRACEABILITY.md`](docs/REQUIREMENT_TRACEABILITY.md) | Requirement, implementation and test mapping |
| [`docs/RELEASE_CHECKLIST.md`](docs/RELEASE_CHECKLIST.md) | Release checklist |
| [`docs/STATUS.md`](docs/STATUS.md) | Implementation status |
| [`docs/FINAL_IMPLEMENTATION_REPORT.md`](docs/FINAL_IMPLEMENTATION_REPORT.md) | Final implementation report |

## AI assistance

AI tools were used to aid in the construction of Redactify: **NVIDIA NIM**,
**ChatGPT** (OpenAI) and **Claude** (Anthropic).

This is about how the app was built, not how it runs. Redactify itself makes no
network connection and calls no AI service, these included: every redaction,
verification and restoration runs on your machine
(`tests/security/test_no_network.py` checks this). The AI-assisted workflow in
the app only prepares a document for you to take to an external tool of your
choice, and restores it when you bring it back.

## Contributing

[`AGENTS.md`](AGENTS.md) sets the rules for AI coding agents working in this
repository, including the files they must not edit and the requirement that a
claim is only made about something that was run. Human contributors should
follow the same rules: do not weaken or skip a test to make it pass, and run
`.\tools\verify_all.ps1` before proposing a change.

## License

MIT. See [`LICENSE`](LICENSE).