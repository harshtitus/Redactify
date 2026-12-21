---
title: "For organisations"
description: "What an organisation evaluating Redactify needs to know: offline operation, deployment, data handling, security controls and limits."
---

# For organisations

Redactify is a Windows desktop app that redacts documents on the user's PC.
There is no server, account, licence key or cloud service.

## Offline by design

- No HTTP client is linked into the app, and there is no updater, telemetry or
  analytics. A script, `scripts/verify-offline.ps1`, checks this, and the
  release gates run it.
- OCR models are bundled; no online OCR or AI service is used. Sending a
  redacted document to an AI tool is something the user does by hand.

## Deployment

- **MSI** for all users and Group Policy deployment (administrator); **NSIS
  setup.exe** for a per-user install. Both include the WebView2 runtime, so
  installation works offline. See [install](../get-started/install.md).
- Installers are **not code-signed**. Check them against the SHA-256 values in
  the release notes, or sign them internally before you distribute them.
- No configuration is needed to run it. Per-user settings live in
  `%APPDATA%\Redactify` ([settings and files](../reference/settings.md)).

## Data handling

- The original file is never changed; output is a new file.
- Matched values, passwords and keys are never logged or kept in the
  background.
- Recovery files are AES-256-GCM encrypted with a key derived from the user's
  password (Argon2id). They are written only where the user saves output, and
  the password is never stored.

Details: [privacy](privacy.md), [security model](security-model.md),
[recovery file format](recovery-format.md).

## Assurance and its limits

- Every job reopens its output and checks it against the rules. It cannot find
  sensitive data no rule describes, so people still need to review documents.
- The current version has [known faults](../reference/limitations.md#known-faults-in-the-current-version),
  some of which leave a matched value readable in pictures. Read them before you
  deploy it.
- Redactify applies selected controls informed by the Australian Information
  Security Manual (ISM). It is **not certified** to the ISM or any other
  scheme.
- Built and tested on Windows only. Format-specific limits are listed in
  [known limitations](../reference/limitations.md).
- Report a suspected vulnerability privately to the maintainer, not in a
  public issue, and use synthetic documents only.
