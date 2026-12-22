---
title: "Download and install Redactify on Windows"
description: "Download, check and install Redactify on Windows 10 or 11, with the per-user or the all-users installer."
---

# Install on Windows

Redactify runs on **Windows 10 and 11 (64-bit)**. Installing needs no internet
connection: the installer includes the WebView2 runtime the app uses.

## 1. Download

Get the latest installer from
[GitHub Releases](https://github.com/harshtitus/Redactify/releases), which also
has each release's notes. Changes between releases are in the
[commit history](https://github.com/harshtitus/Redactify/commits/main).

| Installer | Use it when |
|---|---|
| `Redactify_<version>_x64-setup.exe` | Per-user install, no administrator rights. Installs to `%LOCALAPPDATA%\Redactify`. |
| `Redactify_<version>_x64_en-US.msi` | All users, or Group Policy deployment. Needs an administrator. |

## 2. Check the download

Compare the file's SHA-256 with the value in the release notes:

```powershell
Get-FileHash -Algorithm SHA256 .\Redactify_1.0.0_x64-setup.exe
```

If they differ, don't run it; download it again.

## 3. Install

The installers are not code-signed, so Windows SmartScreen shows **"Windows
protected your PC"**. Choose **More info**, then **Run anyway**.

## Uninstall

Use **Settings > Apps**. Your settings folder, `%APPDATA%\Redactify`, is kept;
delete it by hand if you want it gone.

Next: the [step-by-step guide](walkthrough.md).
