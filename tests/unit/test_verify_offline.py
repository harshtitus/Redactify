"""Tests for the pure helpers in tools/verify_offline.py and tools/verify_release.py.

These cover the portable logic only: interpreter lookup, tool lookup, the
protected-path list, the protected-diff SKIP decision and the check-line
format. The whole gate is never run here.
"""

import importlib.util
import subprocess
import sys
import types
from pathlib import Path

import pytest

TOOLS_DIR = Path(__file__).resolve().parents[2] / "tools"


def _load_module(name: str):
    """Load a tools module by name so its functions are callable."""
    spec = importlib.util.spec_from_file_location(
        name, TOOLS_DIR / f"{name}.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


verify_offline = _load_module("verify_offline")
verify_release = _load_module("verify_release")


def test_find_interpreter_uses_sys_executable_inside_venv(tmp_path, monkeypatch):
    venv = tmp_path / ".venv"
    exe = venv / "Scripts" / "python.exe"
    exe.parent.mkdir(parents=True)
    exe.touch()
    monkeypatch.setattr(sys, "executable", str(exe))
    result = verify_offline.find_interpreter(tmp_path)
    assert result == exe


def test_find_interpreter_windows_falls_back_to_scripts_python(tmp_path, monkeypatch):
    monkeypatch.setattr(sys, "executable", r"C:\Python313\python.exe")
    result = verify_offline.find_interpreter(tmp_path, is_windows=True)
    assert result == tmp_path / ".venv" / "Scripts" / "python.exe"


def test_find_interpreter_posix_uses_bin_python(tmp_path, monkeypatch):
    monkeypatch.setattr(sys, "executable", "/usr/bin/python3")
    result = verify_offline.find_interpreter(tmp_path, is_windows=False)
    assert result == tmp_path / ".venv" / "bin" / "python"


def test_find_interpreter_defaults_to_host_os(tmp_path, monkeypatch):
    """When sys.executable is outside .venv, fallback depends on OS."""
    monkeypatch.setattr(sys, "executable", r"C:\Python313\python.exe")
    assert verify_offline.find_interpreter(tmp_path) == tmp_path / ".venv" / "Scripts" / "python.exe"
    monkeypatch.setattr(verify_offline, "os", types.SimpleNamespace(name="posix"))
    assert verify_offline.find_interpreter(tmp_path) == tmp_path / ".venv" / "bin" / "python"


def test_find_tool_finds_python():
    result = verify_offline.find_tool("python")
    assert result is not None or verify_offline.find_tool("python3") is not None


def test_find_tool_returns_none_for_missing():
    assert verify_offline.find_tool("definitely-not-a-real-tool-xyz") is None


def test_protected_paths_matches_ps1_list():
    assert verify_offline.protected_paths() == [
        "AGENTS.md",
        "Archive/",
        "tests/fixtures/**",
        "Agents/tests/fixtures/**",
        "Agents/config/default-presets.json",
        "Agents/PROTECTED.sha256",
        "docs/REDACTIFY_TRD_1_4.md",
        "docs/REDACTIFY_CONOPS.md",
        ".github/hooks/**",
        ".github/agents/**",
    ]


def test_evaluate_protected_diff_skip_outside_repo(tmp_path):
    status, code, lines = verify_offline.evaluate_protected_diff(tmp_path, "git")
    assert status == "SKIP"
    assert code is None
    assert lines == ["protected-diff SKIP (not a git repository: protected files are NOT being checked)"]


def test_evaluate_protected_diff_skip_without_git(tmp_path):
    status, code, lines = verify_offline.evaluate_protected_diff(tmp_path, None)
    assert status == "SKIP"
    assert lines == ["protected-diff SKIP (git not found on PATH: protected files are NOT being checked)"]


def test_evaluate_protected_diff_skip_no_commits(tmp_path, monkeypatch):
    calls = []

    def fake_git(args):
        calls.append(args)
        return subprocess.CompletedProcess(
            args=args, returncode=0 if len(calls) == 1 else 128, stdout="", stderr=""
        )

    def subprocess_result(returncode):
        import subprocess as sp

        return sp.CompletedProcess(args=[], returncode=returncode, stdout="", stderr="")

    monkeypatch.setattr(verify_offline, "_useful_lines", lambda raw: list(raw))
    monkeypatch.setattr(verify_offline.subprocess, "run", lambda *a, **k: fake_git(args=a[0] if a else k["args"]))
    status, code, lines = verify_offline.evaluate_protected_diff(tmp_path, "git")
    assert status == "SKIP"
    assert lines == ["protected-diff SKIP (no commits yet: nothing to compare against)"]


def test_format_check_line_pads_name_to_18():
    assert verify_offline.format_check_line("py-syntax", "PASS", 0) == "py-syntax          PASS (exit 0)"
    assert verify_offline.format_check_line("protected-diff", "FAIL", 2) == "protected-diff     FAIL (exit 2)"


def test_run_check_pass_has_no_details():
    status, code, detail = verify_offline.run_check("noop", [sys.executable, "-c", "pass"])
    assert status == "PASS"
    assert code == 0
    assert detail == []


def test_run_check_fail_returns_trimmed_detail():
    script = "import sys\nfor i in range(30): print('line', i)\nsys.exit(3)"
    status, code, detail = verify_offline.run_check("boom", [sys.executable, "-c", script])
    assert status == "FAIL"
    assert code == 3
    assert len(detail) == 15
    assert detail[0] == "line 0"


def test_run_check_fail_show_tail_keeps_last_lines():
    script = "import sys\nfor i in range(30): print('line', i)\nsys.exit(3)"
    status, code, detail = verify_offline.run_check("boom", [sys.executable, "-c", script], show_tail=True)
    assert status == "FAIL"
    assert detail[0] == "line 15"
    assert detail[-1] == "line 29"


def test_run_check_missing_command_returns_127():
    status, code, detail = verify_offline.run_check("missing", ["definitely-not-a-real-tool-xyz"])
    assert status == "FAIL"
    assert code == 127
    assert detail