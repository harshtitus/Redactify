# Redactify — Deployment and Release Guide

Redactify is an offline desktop application. There is no server, no container
and no runtime environment configuration: the deployable artifact is a signed
installer per platform. This document describes how the production artifact is
produced, what is verified about it, and what a release engineer must do
manually.

Redactify supports standard reversible redaction, irreversible sanitisation and
AI-assisted reversible redaction. The AI-assisted workflow remains offline and
local: Redactify never uploads a document or recovery mapping to an external AI
service, and the user manually transfers the sanitised document to the external
tool of their choice.

## 1. What "deploy" means for Redactify

| Artefact | Produced by | Notes |
|---|---|---|
| `Redactify_<version>_x64_en-US.msi` | `npx tauri build` | Windows installer (WiX) |
| `Redactify_<version>_x64-setup.exe` | `npx tauri build` | Windows installer (NSIS) |
| `src-tauri/target/release/redactify.exe` | `npx tauri build` | The packaged application binary |

There are no runtime environment variables. The application reads no `.env`
file, contacts no service, and has no updater configured (deliberate: an
offline tool must not require network access to run; an updater would be a
new network boundary and needs an explicit design decision). `RUST_LOG` is
honoured by `env_logger` for developer diagnostics only and is not set by the
installer; the default log level in `lib.rs::run()` is `warn`, and no document
content is ever passed to a log call.

The installer bundles the local OCR models and all format-processing capability.
No external AI provider, API key, account, cloud OCR service or remote
verification service is required.

## 2. Production build

```powershell
npm ci            # reproducible dependency install
npx tauri build   # frontend build (vite) + release Rust build + installers
```

`tauri.conf.json` drives the build:

- `build.frontendDist` is `../dist`; the frontend is bundled into the binary,
  so the installed application never needs the Vite dev server.
- `build.beforeBuildCommand` runs `npm run build` (`tsc --noEmit && vite build`),
  which fails the build on TypeScript errors.
- The Vite build emits no source maps (`sourcemap: false`), so no source is
  shipped in the bundle.
- `bundle.windows.webviewInstallMode = { "type": "offlineInstaller" }` embeds
  the WebView2 offline installer (each installer is about 300 MB, measured 2026-12-01).
- `bundle.copyright`, `publisher`, and `homepage` are populated.
- Version 1.0.0 in `tauri.conf.json`, `src-tauri/Cargo.toml`, and `package.json`.

Release profile hardening (`src-tauri/Cargo.toml`): `panic = "abort"`, LTO,
stripped symbols, `codegen-units = 1`.

### Verified about the artifact

- Both installers build on Windows (MSI via WiX, NSIS) — verified 2026-11-27.
- `dist/` contains only `index.html`, one JS bundle and one CSS file: no
  source maps, no fixtures, no logs, no `.env` files.
- The capability file shipped to the bundle is validated by `tauri build`
  against the Tauri permission schema; an unknown permission fails the build.
- The release build passes offline/network-isolation checks; no HTTP client is
  linked and no external AI integration is included.

## 3. Security posture baked into the build

- **Capability least privilege** (`src-tauri/capabilities/default.json`): only
  `core:default`, window title/close, and the dialog plugin. No shell, HTTP,
  process or filesystem permission is granted to the webview. DevTools access
  is not granted.
- **CSP** (`tauri.conf.json`): `script-src 'self'` in production;
  `object-src`, `base-uri`, `form-action`, `frame-ancestors` all locked down;
  `connect-src` allows only the Tauri IPC origins. `freezePrototype` is on.
- **Offline**: `scripts/verify-offline.ps1` confirms no HTTP client is linked.
  This also confirms that the AI-assisted workflow introduces no automatic
  external AI connection.
- **Path validation**: every IPC path is re-validated in Rust against the
  user-selected root (traversal, NUL, outside-root all refused).
- **Resource limits** (untrusted-input hardening): 512 MB input file cap,
  8 192 archive-member cap, 256 MB decompressed-per-member cap (ZIP/OOXML and
  PDF streams), 100-megapixel image cap checked from declared header
  dimensions before decode. Exceeding any limit refuses the input with
  `RESOURCE_LIMIT_EXCEEDED`; nothing is truncated silently and verification
  fails closed when content cannot be fully enumerated. These limits also apply
  to imported AI-modified documents and recovery-container processing.
- **Recovery confidentiality**: recovery containers use AES-256-GCM with
  Argon2id-derived keys. Original sensitive values, placeholder mappings and
  occurrence locations exist only inside the authenticated encrypted payload.
- **Frontend boundary**: the React frontend cannot decrypt recovery containers,
  generate keys, store original values persistently, perform restoration
  independently, or supply original values as restoration instructions.

## 4. Release verification gates

A release is not distributable until all applicable gates pass.

| Gate | Command / check | Required result |
|---|---|---|
| Rust tests | `cargo test` from `src-tauri/` | All unit, integration and security tests pass |
| Frontend tests | `npm test` | Vitest and React Testing Library suites pass |
| Static analysis | `cargo clippy`, `npm run lint` | No unaccepted findings |
| Fixtures | `tools/generate_fixtures.py --check` | All fixtures verified |
| Full verification | `tools/verify_all.ps1` | `RESULT: PASS` |
| Offline isolation | `scripts/verify-offline.ps1` | No HTTP client linked; no automatic external AI communication |
| Clean-room install | Install MSI on a machine without the development toolchain | Standard redaction/verification workflow succeeds |
| AI-assisted workflow | Sanitise, export, import a modified document, reconcile, restore and verify | Restoration report accurately reflects successful, partial or failed restoration |
| Recovery compatibility | Open and restore a pre-existing standard `.rcpt` container | Existing recovery behaviour is preserved |
| Recovery security | Incorrect password, tampered container, unsupported version and association-mismatch cases | Restoration is refused or blocked; no sensitive value is exposed |

The AI-assisted gate must cover at least:

- Unique placeholder generation and collision detection.
- Encrypted recovery-container creation.
- Sanitised-document export and independent verification.
- Import of an externally modified document.
- Reconciliation of exact, missing, unknown, altered and duplicated
  placeholders.
- Explicit resolution of altered or ambiguous candidates.
- Restoration of approved valid mappings only.
- Preservation of supported non-sensitive AI modifications.
- Independent reopening and verification of the restored output.
- Confirmation that the original source and imported AI-modified documents
  remain unchanged.

An incomplete restoration must never be represented as complete. If required
placeholders remain unresolved or restored-output verification fails, the
release must not describe the workflow as fully supported for that case.

## 5. Manual steps before shipping a release

1. **Code signing.** The produced installers are UNSIGNED. On Windows, sign
   the MSI/NSIS with an EV or OV certificate (`signtool sign /fd SHA256 ...`)
   or SmartScreen will warn on every install. macOS builds additionally need
   codesigning plus notarisation (`codesign`, `xcrun notarytool`); the macOS
   target is NOT configured in `tauri.conf.json` bundle targets today.
2. **Version and product metadata.** Bump `version` in `tauri.conf.json`,
   `package.json` and `src-tauri/Cargo.toml` together; Tauri requires them to
   agree, and pushing the matching `v<version>` tag makes
   `.github/workflows/release.yml` build, hash and draft the release (D-167).
   Fill in the empty `copyright` field in the `bundle` section.
3. **Updater (optional, explicit decision).** If an auto-updater is ever
   added, it needs a signing key pair (`tauri signer generate`), a public key
   in `tauri.conf.json > plugins > updater`, and an update-manifest host.
   Adding it reintroduces a network dependency and must go through the
   threat model (`docs/SECURITY_MODEL.md` §5) first.
4. **Dependency audits.** Run and record on the release checklist:
   `cargo audit` (from `src-tauri/`), `npm audit --omit=dev`, and
   `pip-audit -r requirements.txt`. Known-acceptable findings are listed in
   `docs/DEPENDENCIES.md`.
5. **Recovery-format review.** Confirm that `docs/RECOVERY_FORMAT.md` documents
   the current recovery-container version, the AI-assisted recovery mode, the
   placeholder-mapping schema and the compatibility policy for older standard
   recovery containers. An unsupported recovery version must be rejected
   safely rather than silently interpreted.
6. **Documentation and traceability.** Confirm that the PRD, TRD, architecture,
   threat model, format-support and testing documentation identify the shipped
   AI-assisted capabilities and their limitations. Do not release a capability
   that documentation represents as fully supported when its relevant content
   structures are not inspected or verified.
7. **Clean-room install check.** Install the MSI on a machine without the
   development toolchain, run a redaction-and-verify workflow, and confirm
   output and recovery files behave outside the source checkout. Repeat with
   an AI-assisted sanitise/export/import/reconcile/restore workflow.
8. **Integrity gates.** `tools/verify_all.ps1` must print
   `RESULT: PASS` and `tools/generate_fixtures.py --check` must report all
   fixtures verified before the artifacts are distributed.

## 6. AI-assisted release notes

Release documentation must state clearly that:

- AI-assisted reversible redaction creates a sanitised document containing
  unique placeholders and a separate encrypted `.rcpt` recovery file.
- The recovery file is required for restoration and must be stored securely.
- The user manually provides the sanitised document to an external AI service;
  Redactify does not perform that transfer.
- A returned document is expected to differ from the sanitised original, so its
  hash is not required to match the original sanitised-document hash.
- Reconciliation identifies exact, missing, unknown, altered, duplicated,
  ambiguous and unsupported placeholder cases before restoration.
- Altered or ambiguous placeholders require explicit user review and are never
  restored automatically.
- Restoration produces a separate output document; the original source document
  and imported AI-modified document remain unchanged.
- Placeholders reduce direct disclosure of selected values but do not guarantee
  anonymity; surrounding context, metadata, document structure or unique facts
  may still identify a person or organisation.

## 7. Known limitations and accepted findings

See `docs/SECURITY_MODEL.md` §3 and §5.5 for residual risks and `docs/FORMAT_SUPPORT.md`
for per-format limitations (including which content each format can and
cannot guarantee to sanitise, reconcile or restore). Dependency findings that
are known and accepted (dev-only npm advisories, the transitive
`proc-macro-error` / `glib` warnings) are documented in
`docs/DEPENDENCIES.md`.

Format-specific AI-assisted support must not be claimed unless that format has
passed AI-assisted redaction, import, reconciliation, restoration and
verification tests. Unsupported embedded content, low-confidence OCR matches,
malformed documents and recovery/document association failures must be reported
rather than silently ignored.
