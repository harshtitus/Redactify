---
title: "Releases"
description: "How a Redactify release is built, checked and shipped."
---

# Releases

`npx tauri build` produces the release: an MSI (WiX), an NSIS `setup.exe` and
`redactify.exe`. The frontend is bundled without source maps. The release
profile uses LTO, stripped symbols and `panic = "abort"`.

A release ships only when these pass:

- `tools\verify_all.ps1` prints `RESULT: PASS`, including the offline check
  that no HTTP client is linked.
- `cargo audit`, `npm audit --omit=dev` and `pip-audit` run, with accepted
  findings recorded in `docs/DEPENDENCIES.md`.
- A clean-machine install of the MSI completes a redact-and-verify job and an
  AI-assisted restore.
- Recovery tests pass: older `.rcpt` files open; a wrong password, tampered
  file or unsupported version is refused.

Before shipping, bump the version in `tauri.conf.json`, `package.json` and
`src-tauri/Cargo.toml` together, and sign the installers if a certificate is
available. Published releases include SHA-256 checksums.

Full checklist and the release-notes wording for AI-assisted restore:
[`docs/DEPLOYMENT.md`](https://github.com/harshtitus/Redactify/blob/main/docs/DEPLOYMENT.md).
