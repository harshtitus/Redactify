"""Tests for the pure helpers in tools/verify_all.py.

These cover the portable logic only: interpreter lookup, tool lookup, the
protected-path list, the protected-diff SKIP decision and the check-line
format. The whole gate is never run here.

Technique: equivalence partitioning (inside and outside the venv, Windows and POSIX, pass, fail and missing command)
Oracle: Independent - expected paths and the protected list are written out by hand from AGENTS.md, not taken from verify_all.py
"""

import importlib.util
import sys
from pathlib import Path

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement(["TRD 2.3"])]

TOOLS_DIR = Path(__file__).resolve().parents[2] / "tools"


def _load_module():
    spec = importlib.util.spec_from_file_location("verify_all_portable", TOOLS_DIR / "verify_all.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


verify_all = _load_module()


def test_find_interpreter_uses_sys_executable_inside_venv(tmp_path, monkeypatch):
    venv = tmp_path / ".venv"
    exe = venv / "Scripts" / "python.exe"
    exe.parent.mkdir(parents=True)
    exe.touch()
    monkeypatch.setattr(sys, "executable", str(exe))
    result = verify_all.find_interpreter(tmp_path)
    assert result == exe


def test_find_interpreter_windows_falls_back_to_scripts_python(tmp_path, monkeypatch):
    monkeypatch.setattr(sys, "executable", r"C:\Python313\python.exe")
    result = verify_all.find_interpreter(tmp_path, is_windows=True)
    assert result == tmp_path / ".venv" / "Scripts" / "python.exe"


def test_find_interpreter_posix_uses_bin_python(tmp_path, monkeypatch):
    monkeypatch.setattr(sys, "executable", "/usr/bin/python3")
    result = verify_all.find_interpreter(tmp_path, is_windows=False)
    assert result == tmp_path / ".venv" / "bin" / "python"


def test_find_interpreter_defaults_to_host_os(tmp_path, monkeypatch):
    import types

    monkeypatch.setattr(sys, "executable", r"C:\Python313\python.exe")
    monkeypatch.setattr(verify_all, "os", types.SimpleNamespace(name="nt"))
    assert verify_all.find_interpreter(tmp_path) == tmp_path / ".venv" / "Scripts" / "python.exe"
    monkeypatch.setattr(verify_all, "os", types.SimpleNamespace(name="posix"))
    assert verify_all.find_interpreter(tmp_path) == tmp_path / ".venv" / "bin" / "python"


def test_find_tool_finds_python():
    assert verify_all.find_tool("python") is not None or verify_all.find_tool("python3") is not None


def test_find_tool_returns_none_for_missing():
    assert verify_all.find_tool("definitely-not-a-real-tool-xyz") is None


def test_protected_paths_are_the_documented_list():
    """AGENTS.md lists the same paths; the gate and the file audit both read this one."""
    assert verify_all.protected_paths() == [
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


def test_the_file_audit_protects_the_same_paths_as_the_gate(monkeypatch):
    """Its own parser of the .ps1 lost two entries, and `/**` matched no file."""
    monkeypatch.syspath_prepend(str(TOOLS_DIR))
    spec = importlib.util.spec_from_file_location("file_purpose_audit", TOOLS_DIR / "file_purpose_audit.py")
    audit = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(audit)

    for path in ("AGENTS.md", "Archive/old.py", "tests/fixtures/office/basic.docx", ".github/hooks/guard.mjs"):
        assert audit.is_protected(path), path
    for path in ("README.md", "tests/fixtures_helper.py", "docs/AGENTS.md"):
        assert not audit.is_protected(path), path


def test_evaluate_protected_diff_skip_outside_repo(tmp_path):
    status, code, lines = verify_all.evaluate_protected_diff(tmp_path, "git")
    assert status == "SKIP"
    assert code is None
    assert lines == ["protected-diff SKIP (not a git repository: protected files are NOT being checked)"]


def test_evaluate_protected_diff_skip_without_git(tmp_path):
    status, code, lines = verify_all.evaluate_protected_diff(tmp_path, None)
    assert status == "SKIP"
    assert lines == ["protected-diff SKIP (git not found on PATH: protected files are NOT being checked)"]


def test_evaluate_protected_diff_skip_no_commits(tmp_path, monkeypatch):
    calls = []

    def fake_git(args):
        calls.append(args)
        # First call: is-inside-work-tree succeeds; second: --verify HEAD fails.
        return subprocess_result(returncode=0 if len(calls) == 1 else 128)

    def subprocess_result(returncode):
        import subprocess as sp

        return sp.CompletedProcess(args=[], returncode=returncode, stdout="", stderr="")

    monkeypatch.setattr(verify_all, "_useful_lines", lambda raw: list(raw))
    monkeypatch.setattr(verify_all.subprocess, "run", lambda *a, **k: fake_git(args=a[0] if a else k["args"]))
    status, code, lines = verify_all.evaluate_protected_diff(tmp_path, "git")
    assert status == "SKIP"
    assert lines == ["protected-diff SKIP (no commits yet: nothing to compare against)"]


def test_format_check_line_pads_name_to_18():
    assert verify_all.format_check_line("py-syntax", "PASS", 0) == "py-syntax          PASS (exit 0)"
    assert verify_all.format_check_line("protected-diff", "FAIL", 2) == "protected-diff     FAIL (exit 2)"


def test_run_check_pass_has_no_details():
    status, code, detail = verify_all.run_check("noop", [sys.executable, "-c", "pass"])
    assert status == "PASS"
    assert code == 0
    assert detail == []


def test_run_check_fail_returns_trimmed_detail():
    script = "import sys\nfor i in range(30): print('line', i)\nsys.exit(3)"
    status, code, detail = verify_all.run_check("boom", [sys.executable, "-c", script])
    assert status == "FAIL"
    assert code == 3
    assert len(detail) == 15
    assert detail[0] == "line 0"


def test_run_check_fail_show_tail_keeps_last_lines():
    script = "import sys\nfor i in range(30): print('line', i)\nsys.exit(3)"
    status, code, detail = verify_all.run_check("boom", [sys.executable, "-c", script], show_tail=True)
    assert status == "FAIL"
    assert detail[0] == "line 15"
    assert detail[-1] == "line 29"


def test_run_check_missing_command_returns_127():
    status, code, detail = verify_all.run_check("missing", ["definitely-not-a-real-tool-xyz"])
    assert status == "FAIL"
    assert code == 127
    assert detail


# The whole gate, in order. Removing a check here needs the owner's approval.
GATE_CHECKS = [
    "py-syntax",
    "cargo-check",
    "tsc",
    "vitest",
    # TRD §2.1 linters, added 2026-12-19 with the owner's approval.
    "clippy",
    "rustfmt",
    "eslint",
    "prettier",
    "ocr-engine",
    # qg-lang-py removed 2026-12-19 with the owner's approval: it repeated
    # quality-gates without the Rust files.
    "quality-gates",
    "audit-cov",
    # From the retired verify_release.py, 2026-12-19 with the owner's approval.
    "frontend-build",
    "offline",
    "cargo-test",
    "pytest",
    "verify-pdf",
    "ui-e2e",
]


def test_main_runs_every_gate_check_in_order(monkeypatch, capsys):
    """This script once silently lacked two of the checks."""
    ran = []

    def fake_run_check(name, cmd, show_tail=False):
        ran.append(name)
        return "PASS", 0, []

    # main() changes the directory and the environment; have pytest restore both.
    monkeypatch.chdir(TOOLS_DIR)
    monkeypatch.setenv("REDACTIFY_OUT", "")
    monkeypatch.setenv("REDACTIFY_OCR_BIN", "unused")
    monkeypatch.setattr(verify_all, "run_check", fake_run_check)
    monkeypatch.setattr(verify_all, "resolve_tool_cmd", list)
    monkeypatch.setattr(verify_all, "playwright_chromium_installed", lambda: True, raising=False)
    monkeypatch.setattr(verify_all, "evaluate_protected_diff", lambda *_: ("PASS", 0, []))

    assert verify_all.main([]) == 0
    assert ran == GATE_CHECKS

    monkeypatch.setattr(verify_all, "playwright_chromium_installed", lambda: False)
    ran.clear()
    assert verify_all.main([]) == 0
    assert ran == [name for name in GATE_CHECKS if name != "ui-e2e"]
    assert "ui-e2e             SKIP" in capsys.readouterr().out


def test_only_the_pdf_check_writes_to_the_review_folder(monkeypatch):
    """REDACTIFY_OUT must not reach the test suites, which set their own outputs."""
    seen = {}

    def fake_run_check(name, cmd, show_tail=False):
        seen[name] = verify_all.os.environ.get("REDACTIFY_OUT")
        return "PASS", 0, []

    monkeypatch.chdir(TOOLS_DIR)
    monkeypatch.setenv("REDACTIFY_OUT", "callers-own")
    monkeypatch.setenv("REDACTIFY_OCR_BIN", "unused")
    monkeypatch.setattr(verify_all, "run_check", fake_run_check)
    monkeypatch.setattr(verify_all, "resolve_tool_cmd", list)
    monkeypatch.setattr(verify_all, "playwright_chromium_installed", lambda: True)
    monkeypatch.setattr(verify_all, "evaluate_protected_diff", lambda *_: ("PASS", 0, []))

    assert verify_all.main([]) == 0
    review = str(Path("out_review") / "verify_redactify" / "test-1.pdf")
    assert seen.pop("verify-pdf").endswith(review)
    assert set(seen.values()) == {"callers-own"}


def test_verbose_shows_and_logs_the_output_of_a_passing_check(monkeypatch, tmp_path, capsys):
    """Without the option a pass prints one line and its output is lost."""
    script = "import sys; print('shown in full'); sys.exit(int(sys.argv[1]))"
    checks = [("demo", [sys.executable, "-c", script, "0"], False)]

    assert verify_all.run_checks(checks) is True
    assert "shown in full" not in capsys.readouterr().out

    with (tmp_path / "gate.log").open("w", encoding="utf-8") as log:
        monkeypatch.setattr(verify_all, "verbose_log", log)
        assert verify_all.run_checks(checks) is True
        failing = [("demo", [sys.executable, "-c", script, "3"], False)]
        assert verify_all.run_checks(failing) is False

    screen = capsys.readouterr().out
    logged = (tmp_path / "gate.log").read_text(encoding="utf-8")
    for text in (screen, logged):
        # Once for each run: a failure must not repeat what was already shown.
        assert text.count("    shown in full") == 2
        assert "demo               PASS (exit 0)" in text
        assert "demo               FAIL (exit 3)" in text
        assert "took " in text


def test_verbose_asks_the_test_runners_for_one_line_per_test():
    assert verify_all.verbose_cmd(["cargo", "test", "-q"]) == ["cargo", "test"]
    assert verify_all.verbose_cmd(["py", "-m", "pytest", "-q"]) == ["py", "-m", "pytest", "-v"]
    assert verify_all.verbose_cmd(["npx", "vitest", "run", "--reporter=basic"])[-1] == "--reporter=verbose"
    assert verify_all.verbose_cmd(["npx", "tsc"]) == ["npx", "tsc"]
