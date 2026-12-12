"""Put the PDFium library for this machine into src-tauri/pdfium/.

The repository carries the Windows library. macOS and Linux developers run this
once after cloning; the app itself never downloads anything.

    python tools/fetch_pdfium.py

The archives and hashes are recorded in src-tauri/pdfium/SOURCE.md. An archive
whose SHA-256 differs is refused before it is opened.
"""

from __future__ import annotations

import hashlib
import io
import platform
import sys
import tarfile
import urllib.request
from pathlib import Path, PurePosixPath
from typing import NamedTuple

PDFIUM_DIR = Path(__file__).resolve().parent.parent / "src-tauri" / "pdfium"
# The release pdfium.dll came from. Every platform must use the same one.
RELEASE = "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8193/"


class Asset(NamedTuple):
    archive: str
    sha256: str
    library: str


# One universal library serves both Mac architectures.
MAC = Asset(
    "pdfium-mac-univ.tgz",
    "e40e96682bb8bd022dcde0847a7dda10520ad10c69cf9c664c0db16377d95b61",
    "libpdfium.dylib",
)
ASSETS = {
    ("Darwin", "arm64"): MAC,
    ("Darwin", "x86_64"): MAC,
    ("Linux", "x86_64"): Asset(
        "pdfium-linux-x64.tgz",
        "36c4e0662cd8189e43a67632dc39ed895ff80d68d51213058f17cc2d186845d3",
        "libpdfium.so",
    ),
    ("Linux", "aarch64"): Asset(
        "pdfium-linux-arm64.tgz",
        "b1277515589da87eff56325f56cbd2cf1c7e5a0cf9ab5ef82af46f3690d36792",
        "libpdfium.so",
    ),
}


def asset_for(system: str, machine: str) -> Asset:
    """The archive for a platform, as `platform.system()`/`machine()` name it."""
    asset = ASSETS.get((system, machine))
    if asset is None:
        raise SystemExit(f"fetch_pdfium: no PDFium library is pinned for {system} {machine}")
    return asset


def library_from_archive(data: bytes, sha256: str, library: str) -> bytes:
    """The library's bytes, after the archive's hash has been checked."""
    actual = hashlib.sha256(data).hexdigest()
    if actual != sha256:
        raise SystemExit(f"fetch_pdfium: wrong SHA-256, refusing the archive ({actual}, expected {sha256})")
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        for member in tar:
            if member.isfile() and PurePosixPath(member.name).name == library:
                return tar.extractfile(member).read()
    raise SystemExit(f"fetch_pdfium: the archive does not contain {library}")


def main() -> int:
    if platform.system() == "Windows":
        print("fetch_pdfium: pdfium.dll is already in the repository, nothing to do")
        return 0
    asset = asset_for(platform.system(), platform.machine())
    with urllib.request.urlopen(RELEASE + asset.archive, timeout=120) as response:
        data = response.read()
    target = PDFIUM_DIR / asset.library
    target.write_bytes(library_from_archive(data, asset.sha256, asset.library))
    print(f"fetch_pdfium: wrote {target}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
