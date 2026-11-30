Written for: the repo owner and whoever runs release builds.

# Redactify: Plan to Build a Standalone Executable

**Status: SUPERSEDED by execution on 2026-11-27.** This plan was carried out
with the owner's decisions recorded in `docs/IMPLEMENTATION_DECISIONS.md`
(D-3, D-4, D-5 of 2026-11-27). See `docs/RELEASE_CHECKLIST.md` for the
executed checklist and `docs/DEPLOYMENT.md` for the updated deployment guide.

---

Original proposal (kept for reference):

## 1. Goal

Produce a Windows program that a user can run with no development toolchain,
no Python, no Node, no Vite dev server and no network connection. The product
is offline by requirement (TRD 1.1 §1, PRD SEC-030).

"Standalone executable" is read here as the Tauri GUI application. The shipped
product is the Rust crate in `src-tauri/`, with the React frontend embedded. The
Python package `redactify/` is the reference engine and test oracle; it is not
part of the shipped GUI and is out of scope unless §6 decision D-3 says
otherwise.

Scope: the Tauri bundle targets are Windows only (msi, nsis). macOS and Linux targets are not configured (DEPLOYMENT.md §4.1), so "standalone" here means a Windows program.

## 2. Current state (from the source)

| Item | Where | State |
|---|---|---|
| Frontend embedded in binary | `src-tauri/tauri.conf.json` `build.frontendDist = ../dist` | Set. `tauri build` embeds `dist/`. |
| Installer targets | `tauri.conf.json` `bundle.targets = ["msi","nsis"]` | Set. |
| OCR models shipped | `bundle.resources = ["models/*"]`; `src-tauri/models/` (2 `.onnx`, ~12 MB) | Set for installers only. |
| OCR model lookup | `src-tauri/src/formats/ocr.rs` `model_dir()`: (1) `REDACTIFY_OCR_MODELS`, (2) `CARGO_MANIFEST_DIR/models` baked at compile time, (3) `<exe dir>/models` | Works for an installed copy. A bare `.exe` copied alone has no models beside it, and OCR then returns "no engine". |
| Release profile | `Cargo.toml [profile.release]` | `panic=abort`, LTO, strip, `codegen-units=1`. |
| Build helper | `tools/build_app.ps1 [-Bundle]` | Runs `tauri build`, logs to `.build.log`. |
| Installer build history | `docs/DEPLOYMENT.md` §2 | States both installers built on 2026-10-17. Not re-verified here. .build.log records only the exe build ("Built application at ...redactify.exe"); no MSI or NSIS step is visible in its last 25 lines. |
| Signing | `docs/DEPLOYMENT.md` §4.1 | Installers are unsigned. |
| Packaging decisions | `docs/IMPLEMENTATION_DECISIONS.md` | None recorded for installer type, signing or Python shipping. |
| Git | repo root | Not a git repository. `verify_all.ps1` will print `protected-diff SKIP`, which is "not verified", never a pass. |

Gaps the plan has to close:

1. **No portable single-file build.** The OCR models only resolve beside the
   exe, so a lone `redactify.exe` silently loses OCR.
2. **WebView2 at install time.** The default Tauri WebView2 bootstrapper
   downloads the runtime over the network. On an offline machine the install
   fails or the app will not start.
3. **Build-path leak.** The `CARGO_MANIFEST_DIR/models` fallback bakes the
   developer's source path into the binary. It is useful for `cargo test` and
   should not be a runtime path in the shipped build.
4. **No clean-machine evidence.** Nothing shows the artifact runs with no
   toolchain and no network.
5. **Unsigned artifacts.** SmartScreen will warn.

## 3. Recommended approach

Ship the Tauri bundle as the primary artifact. Add a portable single-file exe
only if D-1 asks for it. Make the offline behaviour explicit in the build
configuration rather than relying on the developer's machine.

## 4. Phases

Each phase ends with a gate. Do not start the next phase until the gate passes
or its failures are written down.

### Phase 0: Baseline (no code changes)

1. Run `.\.venv\Scripts\python.exe -m pytest -q` and
   `cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast`, redirecting
   output to `out_review\` as AGENTS.md requires. Record counts only.
2. Run `npm ci` in a clean copy, then `npx tauri build`. Record the output paths
   and their `Get-FileHash` values.
3. Gate: both suites pass as they do today, and the build produces an exe and
   both installers. Any failure is reported before Phase 1.

### Phase 1: Make model resolution correct for every artifact

1. Decide D-2 (how models reach a portable exe).
2. Change `model_dir()` in `ocr.rs` so the `CARGO_MANIFEST_DIR` fallback is
   compiled only under `#[cfg(debug_assertions)]`. Release builds then use
   `REDACTIFY_OCR_MODELS` or the exe-dir `models/`. Keep the existing ordering
   test and extend it to cover the release-only candidate list.
3. If D-2 is "embed": replace the file lookup with `include_bytes!` of the two
   models, loaded through `rten::Model::load_static_slice` (verify that API in
   the pinned `rten` 0.26 before relying on it). This makes the exe about
   12 MB larger.
4. Gate: `cargo test` passes. An OCR test that runs with `REDACTIFY_OCR_MODELS`
   unset and the models absent must fail loudly, not report "no engine".
   Silent loss of OCR is the failure to rule out.

### Phase 2: Offline WebView2 and installer settings

1. In `tauri.conf.json`, under `bundle.windows`, set `webviewInstallMode` to
   the offline installer (`{ "type": "offlineInstaller" }`) if D-4 chooses
   offline installation. Confirm the key name against the Tauri v2 schema the
   build validates; a wrong key fails `tauri build`.
2. Keep `bundle.copyright` and the version fields in sync (DEPLOYMENT.md §4.2):
   `tauri.conf.json`, `package.json`, `src-tauri/Cargo.toml`.
3. Set `bundle.icon` to `icons/Icon.ico` to match the file on disk. Done in the 2026-11-15 agent run (cargo check only; tauri build not run).
4. Gate: `tauri build` succeeds. The installer's size change matches the
   expectation recorded in D-4.

### Phase 3: Artifact verification

1. Run `.\tools\verify_all.ps1` (full gate). Record `RESULT` and the
   `protected-diff` line. `SKIP` is reported as "not verified".
2. Run `tools/generate_fixtures.py --check` (DEPLOYMENT.md §4.6).
3. Regenerate sample outputs through the command path only:
   `regenerate_test1` and `regenerate_test1_docx` with `REDACTIFY_OUT` set to
   `out_review\`. Check each output with an independent reader (`pikepdf`,
   `pypdf`, `zipfile` + `lxml`) after stripping tags, per AGENTS.md rule 7.
4. `scripts/verify-offline.ps1` and `scripts/verify-release.ps1` already exist. verify-offline checks dist/ for remote URLs and the linked Rust code for an HTTP client. It does not show runtime behaviour, so the Phase 4 network capture is still required.
5. Record SHA-256 for the input, the output and every artifact.

### Phase 4: Clean-machine and offline test

1. Use a Windows VM or Windows Sandbox with no Node, Rust, Python or Visual
   Studio installed, and with networking disabled.
2. Install the chosen artifact. Confirm WebView2 is present or is installed
   from the bundled installer.
3. Run a redaction-and-verify workflow for: a PDF, a DOCX, a CSV, and an image
   with text (to exercise OCR). Confirm the image output is not reported as
   "uninspected" because OCR was missing. Include a PDF with a subset-embedded font (for example a Cambria document). formats/system_fonts.rs enumerates installed fonts through font-kit, so tag rendering depends on the machine's fonts, with a standard-14 fallback.
4. While the workflow runs, capture network activity (for example Process
   Monitor, filtered to the process, or `netstat` before and after). Gate: no
   outbound connection.
5. Uninstall. Confirm nothing is left in the install folder beyond the removal
   the installer expects.
6. Record results as counts and pass/fail per format. Note any test not run.

### Phase 5: Release

1. Sign the MSI and NSIS installers with `signtool sign /fd SHA256` using the
   certificate chosen under D-5, if any. Timestamp the signature.
2. Publish a `SHA256SUMS.txt` next to the artifacts.
3. Complete `docs/RELEASE_CHECKLIST.md`. Run `cargo audit`, `npm audit
   --omit=dev` and `pip-audit`, and record the results against
   `docs/DEPENDENCIES.md`.
4. Do not commit or tag until the owner asks (AGENTS.md rule 5).

## 5. Work breakdown

| # | Task | Files | Depends on |
|---|---|---|---|
| 1 | Baseline run and hashes | none | — |
| 2 | Release-only model fallback (+ test) | `src-tauri/src/formats/ocr.rs` | D-1, D-2 |
| 3 | Embed models (only if D-2 = embed) | `ocr.rs`, `Cargo.toml` | 2 |
| 4 | Offline WebView2 setting | `src-tauri/tauri.conf.json` | D-4 |
| 5 | Version and copyright sync | three version files | — |
| 6 | Full gate and artifact checks | `tools/verify_all.ps1` | 2–5 |
| 7 | Clean-machine offline test | none (manual) | 6 |
| 8 | Sign, hash, release notes | release folder | 7, D-5 |

Task 2 touches `ocr.rs`. That file is not in the protected list in AGENTS.md,
but the change must keep the existing ordering test.

## 6. Decisions for the owner

These are `D-n` items under AGENTS.md rule 9. They are not taken here.

**D-1: Artifact type.**
- (a) Installers only (MSI and NSIS). Simplest. Matches current config.
- (b) Installers plus a portable single-file exe. Needs Phase 1 embed.
- (c) Portable folder zip (exe plus `models/`). No embed, no installer.

**D-2: How OCR models reach a portable exe.** Only needed for (b) or (c).
- (a) Embed both models in the exe. Single file, about 12 MB larger.
- (b) Ship a `models/` folder beside the exe. Smaller exe, two files to move.
- (c) Not applicable: installers only.

**D-3: Python engine.**
- (a) Not shipped. The GUI does not need Python. Recommended.
- (b) Ship a CLI built with PyInstaller. Adds about 100 MB or more and needs
  the `pymupdf` license reviewed first (it is AGPL-licensed, and redistributing
  it changes the obligations).

**D-4: WebView2 install mode.**
- (a) Online bootstrapper. Small installer. Fails offline if the runtime is
  missing.
- (b) Offline installer. Works offline. Installer is much larger.

**D-5: Code signing.**
- (a) None. SmartScreen warns on each install.
- (b) OV certificate. Warnings reduce over time.
- (c) EV certificate. Recommended for distribution. Needs a hardware token.

Note: an unsigned installer triggers a SmartScreen warning on every install. General distribution depends on signing. The choice remains the owner's.

**D-6: OCR models in a portable exe, and behaviour when models are missing.** (not taken)
- (a) Embed both models in the exe. Single file, about 12 MB larger.
- (b) Ship a `models/` folder beside the exe. Smaller exe, two files to move.
- (c) Degrade and show UI state (OCR unavailable banner).
- (d) Fail the job with an error.

## 7. Risks

- **Lost OCR without error.** A portable exe without models currently reports
  images as uninspected rather than failing. Phase 1 gate 4 exists for this.
- **Stale artifacts.** `test-1.*` and `test.*` in the repo root may be from
  other runs (AGENTS.md rule 8). Always regenerate through the command path.
- **Build-path leak.** Removed by Phase 1 step 2. Confirm with a string search
  of the release exe, after stripping any hit that is inside a label.
- **Dependency advisories.** Documented in `docs/DEPENDENCIES.md`. Re-run the
  audits at release, not only the last recorded result.

## 8. Not verified in this plan

- No build, test or installer run was done for this document.
- The `rten` 0.26 embedding API (`load_static_slice`) exists in `rten` 0.26.0,
  auto-detects ONNX, no external-data support; models not yet confirmed
  self-contained.
- The Tauri `webviewInstallMode` key and value must be checked against the
  validated schema before Phase 2. Expected form: bundle.windows.webviewInstallMode set to {"type":"offlineInstaller"}. Confirm against the schema tauri build validates.
- The clean-machine results in Phase 4 are not yet available.
- `docs/REDACTIFY_TRD_1_1.md` is not in `docs/`. The 1.1 baseline is in
  `Archive/REDACTIFY_TRD_1_1.md`, and this plan read it from there. The
  requirements cited (§1, §3.1, OCR §32) are from that file and from TRD 1.2.
- `docs/THREAT_MODEL.md`, cited by DEPLOYMENT.md and scripts/verify-offline.ps1, was not in the reviewed upload.
