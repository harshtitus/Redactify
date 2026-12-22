"""Check a release's version, and write its notes and checksums.

    python tools/release_notes.py --check v1.0.1   # the tag matches the app's version
    python tools/release_notes.py                  # write release_notes.md and SHA256SUMS.txt

The second form reads the installers `npx tauri build` made, so the table in the
notes always describes the files that are uploaded. Used by
.github/workflows/release.yml. Exit code 1 if anything is wrong.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

NOTES = """\
## Redactify {version}

Offline document redaction for Windows. Redactify finds sensitive text in a document, replaces it, and verifies the output. Processing stays on your device: the app has no network access, no telemetry and no update checks.

**Supported formats:** PDF, DOCX, XLSX, PPTX, TXT, CSV, JSON, Markdown, HTML, and images (PNG, JPEG, TIFF, BMP, GIF). OCR for images and scanned PDFs is included.

**Two redaction modes:** Irreversible Sanitisation, or Reversible with an encrypted recovery file (AES-256-GCM).

### Downloads

| File | Use | Size | SHA-256 |
|---|---|---|---|
{rows}

To check a download in PowerShell:

```powershell
Get-FileHash .\\{setup} -Algorithm SHA256
```

The result should match the value in the table. `SHA256SUMS.txt` holds the same values.

### Notes

- **The installers are not code-signed.** Windows SmartScreen may warn on first run. Check the SHA-256 above before you run it.
- The installers are large because they bundle the OCR models and the PDFium library.
- Windows x64 only.
"""


def versions(root: Path) -> dict[str, str]:
    """The version each manifest states."""
    return {
        "tauri.conf.json": json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))["version"],
        "package.json": json.loads((root / "package.json").read_text(encoding="utf-8"))["version"],
        "Cargo.toml": tomllib.loads((root / "src-tauri/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"],
        # The website's structured data, so search results show the released version.
        "website-overrides/main.html": re.search(
            r'"softwareVersion": "([^"]+)"', (root / "website-overrides/main.html").read_text(encoding="utf-8")
        )[1],
    }


def version_problems(root: Path, tag: str) -> list[str]:
    wanted = tag.removeprefix("v")
    return [f"{name} says {found}, the tag says {wanted}" for name, found in versions(root).items() if found != wanted]


def write(root: Path) -> None:
    version = versions(root)["tauri.conf.json"]
    bundle = root / "src-tauri/target/release/bundle"
    setup = bundle / "nsis" / f"Redactify_{version}_x64-setup.exe"
    msi = bundle / "msi" / f"Redactify_{version}_x64_en-US.msi"
    rows, sums = [], []
    for path, use in ((setup, "Standard installer (recommended)"), (msi, "MSI installer (managed deployment)")):
        with open(path, "rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        rows.append(f"| `{path.name}` | {use} | {path.stat().st_size / 1e6:.1f} MB | `{digest.upper()}` |")
        sums.append(f"{digest}  {path.name}\n")
    notes = NOTES.format(version=version, rows="\n".join(rows), setup=setup.name)
    (root / "release_notes.md").write_text(notes, encoding="utf-8", newline="\n")
    (root / "SHA256SUMS.txt").write_text("".join(sums), encoding="utf-8", newline="\n")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", metavar="TAG", help="only check that TAG matches the version in every manifest")
    args = parser.parse_args(argv)
    if args.check is not None:
        problems = version_problems(ROOT, args.check)
        print("\n".join(problems) or f"{args.check} matches the app's version")
        return int(bool(problems))
    try:
        write(ROOT)
    except FileNotFoundError as error:
        print(f"installer not found: {error.filename}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
