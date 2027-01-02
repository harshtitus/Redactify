"""Tests for tools/fetch_pdfium.py. Nothing here contacts the network.

Requirement: TRD §2.2 and §37.5 (the PDFium library, loaded at run time).

Technique: equivalence partitioning (supported and unsupported platforms; matching hash, wrong hash, archive without the library)
Oracle: Independent - archives are built in the test and their SHA-256 is computed with hashlib, not by fetch_pdfium.py
"""

import hashlib
import importlib.util
import io
import tarfile
from pathlib import Path

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement(["TRD 2.2", "TRD 37.5"])]

TOOLS_DIR = Path(__file__).resolve().parents[2] / "tools"


def _load_module():
    spec = importlib.util.spec_from_file_location("fetch_pdfium", TOOLS_DIR / "fetch_pdfium.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


fetch_pdfium = _load_module()


def _archive(member: str, content: bytes) -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
        info = tarfile.TarInfo(member)
        info.size = len(content)
        tar.addfile(info, io.BytesIO(content))
    return buffer.getvalue()


@pytest.mark.parametrize(
    "system, machine, archive, library",
    [
        ("Darwin", "arm64", "pdfium-mac-univ.tgz", "libpdfium.dylib"),
        ("Darwin", "x86_64", "pdfium-mac-univ.tgz", "libpdfium.dylib"),
        ("Linux", "x86_64", "pdfium-linux-x64.tgz", "libpdfium.so"),
        ("Linux", "aarch64", "pdfium-linux-arm64.tgz", "libpdfium.so"),
    ],
)
def test_each_supported_platform_has_its_own_archive(system, machine, archive, library):
    asset = fetch_pdfium.asset_for(system, machine)
    assert (asset.archive, asset.library) == (archive, library)
    assert len(asset.sha256) == 64


def test_an_unsupported_platform_is_refused_by_name():
    with pytest.raises(SystemExit, match="riscv64"):
        fetch_pdfium.asset_for("Linux", "riscv64")


def test_the_library_is_extracted_when_the_hash_matches():
    data = _archive("lib/libpdfium.so", b"library bytes")
    digest = hashlib.sha256(data).hexdigest()
    assert fetch_pdfium.library_from_archive(data, digest, "libpdfium.so") == b"library bytes"


def test_an_archive_with_another_hash_is_refused():
    data = _archive("lib/libpdfium.so", b"tampered")
    with pytest.raises(SystemExit, match="SHA-256"):
        fetch_pdfium.library_from_archive(data, "0" * 64, "libpdfium.so")


def test_an_archive_without_the_library_is_refused():
    data = _archive("include/fpdfview.h", b"header")
    with pytest.raises(SystemExit, match="libpdfium.so"):
        fetch_pdfium.library_from_archive(data, hashlib.sha256(data).hexdigest(), "libpdfium.so")
