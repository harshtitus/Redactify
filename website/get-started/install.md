---
title: "Install Redactify on Windows"
description: "Download and install Redactify, the offline document redaction tool, on Windows 10 or 11. MSI and per-user installers, checksums and the SmartScreen warning explained."
---

# Install on Windows

Redactify runs on **Windows 10 and 11 (64-bit)**.

## 1. Download

Get the latest installer from [GitHub Releases](https://github.com/harshtitus/Redactify/releases). If no release is
listed yet, you can [build it from source](../developers/build.md).

| Installer | Use it when |
|---|---|
| `Redactify_<version>_x64-setup.exe` | You want a per-user install. No administrator rights needed. Installs to `%LOCALAPPDATA%\Redactify`. |
| `Redactify_<version>_x64_en-US.msi` | You install for every user, or deploy through Group Policy. Needs an administrator. |

## 2. Check the download (recommended)

Each release has a `SHA256SUMS.txt`. In PowerShell:

```powershell
Get-FileHash -Algorithm SHA256 .\Redactify_1.0.0_x64-setup.exe
```

The value must match the line for that file in `SHA256SUMS.txt`.

## 3. Install

The installers are not code-signed, so Windows SmartScreen shows
**"Windows protected your PC"**. Choose **More info**, then **Run anyway**.

The installer includes the Microsoft Edge WebView2 runtime the app needs, so
installing works without an internet connection.

## Uninstall

Use **Settings > Apps** (or *Add or remove programs*). Your settings folder,
`%APPDATA%\Redactify`, is kept; delete it by hand if you want it gone.

Next: [your first redaction](first-redaction.md).
