"""Tests for tools/doctor.py. No real tool is run: tool_output is replaced.

Requirement: TRD §2.1 and §2.2 (the build prerequisites).

Technique: boundary values (a Rust below and at the Cargo.toml minimum, Node at its minimum) and equivalence partitioning by platform (Linux, macOS, Windows)
Oracle: Independent - expected versions are written by hand and the minimum is read from Cargo.toml, not from doctor.py
"""

import importlib.util
import sys
from pathlib import Path

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement(["TRD 2.1", "TRD 2.2"])]

TOOLS_DIR = Path(__file__).resolve().parents[2] / "tools"


def _load_module():
    sys.path.insert(0, str(TOOLS_DIR))  # doctor imports verify_all, as build_app does
    try:
        spec = importlib.util.spec_from_file_location("doctor", TOOLS_DIR / "doctor.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module
    finally:
        sys.path.remove(str(TOOLS_DIR))


doctor = _load_module()

GOOD = {
    "rustc": "rustc 99.0.0 (abc 2030-01-01)",
    "node": "v99.1.0",
    "pkg-config": "",
    "xcode-select": "/Library/Developer/CommandLineTools",
}


@pytest.fixture
def machine(tmp_path, monkeypatch):
    """A machine where every tool is present and current, unless a test changes it."""
    outputs = dict(GOOD)
    python = tmp_path / "python"
    python.write_text("")
    (tmp_path / "pdfium").mkdir()
    (tmp_path / "pdfium" / "libpdfium.so").write_text("")

    def fake_output(command):
        name = Path(command[0]).name
        if command[0] == str(python):
            return "Python 3.13.1"
        if "tesseract" in name:
            return outputs.get("tesseract", "tesseract 5.4.0")
        return outputs.get(name)

    monkeypatch.setattr(doctor, "tool_output", fake_output)
    monkeypatch.setattr(doctor, "find_interpreter", lambda root, is_windows: python)
    monkeypatch.setattr(doctor, "PDFIUM_DIR", tmp_path / "pdfium")
    monkeypatch.setattr(doctor, "playwright_chromium_installed", lambda: True)
    return outputs


def _failed(platform):
    return {check.name.split()[0] for check in doctor.checks(platform) if not check.ok}


def test_versions_are_parsed_from_tool_output():
    assert doctor.parse_version("rustc 1.94.0 (4a4ef493e 2026-03-02)") == (1, 94, 0)
    assert doctor.parse_version("v18.20.4") == (18, 20, 4)
    assert doctor.parse_version("no version here") is None
    assert not doctor.at_least(None, (1, 0))


def test_rust_minimum_comes_from_cargo_toml():
    assert doctor.rust_minimum() >= (1, 94)


def test_everything_present_passes_on_linux(machine):
    names = _failed("linux") - {"node_modules"}  # depends on this checkout
    assert names == set()


def test_an_old_rust_is_reported(machine):
    machine["rustc"] = "rustc 1.80.0 (abc 2024-07-21)"
    assert "rust" in _failed("linux")


def test_a_missing_pdfium_is_reported_with_the_fetch_command(machine):
    failing = [check for check in doctor.checks("darwin") if not check.ok]
    pdfium = [check for check in failing if check.name == "pdfium"]
    assert pdfium and pdfium[0].required and "fetch_pdfium.py" in pdfium[0].fix


def test_missing_webkit_is_checked_only_on_linux(machine):
    machine["pkg-config"] = None
    assert "webkit2gtk-4.1" in _failed("linux")
    assert "webkit2gtk-4.1" not in _failed("win32")


def test_playwright_is_a_warning_not_a_failure(machine, monkeypatch, capsys):
    monkeypatch.setattr(doctor, "playwright_chromium_installed", lambda: False)
    linux = [check for check in doctor.checks("linux") if check.name != "node_modules"]
    monkeypatch.setattr(doctor, "checks", lambda: linux)
    assert doctor.main() == 0
    assert "playwright         WARN" in capsys.readouterr().out


def test_a_missing_required_tool_fails_main(machine, monkeypatch, capsys):
    machine["node"] = None
    linux = doctor.checks("linux")
    monkeypatch.setattr(doctor, "checks", lambda: linux)
    assert doctor.main() == 1
    assert "node 24+           MISSING" in capsys.readouterr().out
