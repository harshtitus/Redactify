"""Tests for tools/release_notes.py: the release's version check, table and checksums.

Requirement: TRD 1.4 section 2.3 (the release workflow publishes SHA256SUMS.txt).
Technique: equivalence_partitioning
Oracle: Independent - SHA-256 values computed by hand for known bytes
Synthetic data: FAKE- installer contents only
"""

import importlib.util
from pathlib import Path

import pytest

TOOLS_DIR = Path(__file__).resolve().parents[2] / "tools"
spec = importlib.util.spec_from_file_location("release_notes", TOOLS_DIR / "release_notes.py")
release_notes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_notes)

pytestmark = [pytest.mark.unit, pytest.mark.requirement(["TRD 2.3"])]

# SHA-256 of b"abc" and of b"" (FIPS 180-4 example values).
ABC = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
EMPTY = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"


@pytest.fixture
def repo(tmp_path):
    for folder in ("src-tauri/target/release/bundle/nsis", "src-tauri/target/release/bundle/msi"):
        (tmp_path / folder).mkdir(parents=True)
    (tmp_path / "package.json").write_text('{"version": "1.2.3"}')
    (tmp_path / "src-tauri/tauri.conf.json").write_text('{"version": "1.2.3"}')
    (tmp_path / "src-tauri/Cargo.toml").write_text('[package]\nversion = "1.2.3"\n')
    (tmp_path / "website-overrides").mkdir()
    (tmp_path / "website-overrides/main.html").write_text('{"softwareVersion": "1.2.3"}')
    bundle = tmp_path / "src-tauri/target/release/bundle"
    (bundle / "nsis/Redactify_1.2.3_x64-setup.exe").write_bytes(b"abc")
    (bundle / "msi/Redactify_1.2.3_x64_en-US.msi").write_bytes(b"")
    # Left over from an earlier version: must not be listed.
    (bundle / "msi/Redactify_1.0.0_x64_en-US.msi").write_bytes(b"FAKE-old")
    return tmp_path


@pytest.mark.parametrize("tag", ["v1.2.3", "1.2.3"])
def test_a_tag_that_matches_every_manifest_is_accepted(repo, tag):
    assert release_notes.version_problems(repo, tag) == []


def test_a_manifest_with_another_version_is_named(repo):
    (repo / "package.json").write_text('{"version": "1.2.2"}')
    assert release_notes.version_problems(repo, "v1.2.3") == ["package.json says 1.2.2, the tag says 1.2.3"]


def test_a_stale_website_version_is_named(repo):
    (repo / "website-overrides/main.html").write_text('{"softwareVersion": "1.2.2"}')
    assert release_notes.version_problems(repo, "v1.2.3") == [
        "website-overrides/main.html says 1.2.2, the tag says 1.2.3"
    ]


def test_the_notes_and_checksums_describe_the_built_installers(repo):
    release_notes.write(repo)

    assert (repo / "SHA256SUMS.txt").read_bytes().decode() == (
        f"{ABC}  Redactify_1.2.3_x64-setup.exe\n{EMPTY}  Redactify_1.2.3_x64_en-US.msi\n"
    )
    notes = (repo / "release_notes.md").read_text(encoding="utf-8")
    assert notes.startswith("## Redactify 1.2.3\n")
    assert f"| `Redactify_1.2.3_x64-setup.exe` | Standard installer (recommended) | 0.0 MB | `{ABC.upper()}` |" in notes
    assert f"`{EMPTY.upper()}` |" in notes
    assert "1.0.0" not in notes


def test_a_missing_installer_is_an_error(repo):
    (repo / "src-tauri/target/release/bundle/nsis/Redactify_1.2.3_x64-setup.exe").unlink()
    with pytest.raises(FileNotFoundError):
        release_notes.write(repo)
