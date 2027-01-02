"""Tests for tools/verify_quality_gates.py, the test quality gate.

Requirement: test-suite spec §20 (Gates 1 and 7 enforced, owner decision
2026-12-19); AGENTS.md hard rule 2.
Technique: equivalence partitioning over marker kinds, one synthetic project
per case.
Oracle: Independent. Each expectation comes from the spec's gate wording, not
from the checker's own output.
"""

import sys
from pathlib import Path

import pytest

TOOLS_DIR = Path(__file__).resolve().parents[2] / "tools"
sys.path.insert(0, str(TOOLS_DIR))
import verify_quality_gates as vqg  # noqa: E402

pytestmark = [pytest.mark.unit, pytest.mark.requirement(["TRD 2.3", "TRD 62.1"])]

TRACED = '"""Requirement: TRD §5. TEST_ synthetic."""\n'


def project(tmp_path: Path, files: dict) -> Path:
    for rel, text in files.items():
        path = tmp_path / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    (tmp_path / "src").mkdir(exist_ok=True)
    (tmp_path / "src-tauri" / "tests").mkdir(parents=True, exist_ok=True)
    return tmp_path


def run(monkeypatch, root: Path) -> dict:
    monkeypatch.setattr(vqg, "PROJECT_ROOT", root)
    return vqg.run(root=root)


def test_clean_project_passes(monkeypatch, tmp_path):
    root = project(tmp_path, {"tests/test_a.py": TRACED + "def test_a():\n    assert 1\n"})
    assert run(monkeypatch, root)["passed"] is True


def test_untraced_file_fails_gate_1(monkeypatch, tmp_path):
    root = project(tmp_path, {"tests/test_a.py": "def test_a():\n    assert 1\n"})
    report = run(monkeypatch, root)
    assert report["passed"] is False
    assert report["untraced"] == ["tests/test_a.py"]


@pytest.mark.parametrize(
    "decorator",
    [
        "@pytest.mark.skip\n",
        "@pytest.mark.skip(reason='x')\n",
        "@pytest.mark.skipif(True, reason='x')\n",
        "@pytest.mark.xfail\n",
        "@pytest.mark.xfail(reason='DEF-7')\n",
        "@pytest.mark.xfail(strict=True, reason='not done')\n",
    ],
)
def test_python_weakening_fails_gate_7(monkeypatch, tmp_path, decorator):
    body = TRACED + "import pytest\n" + decorator + "def test_a():\n    assert 1\n"
    root = project(tmp_path, {"tests/test_a.py": body})
    report = run(monkeypatch, root)
    assert report["passed"] is False
    assert list(report["weakened"]) == ["tests/test_a.py"]


def test_strict_xfail_citing_a_def_item_is_allowed(monkeypatch, tmp_path):
    body = (
        TRACED
        + "import pytest\n"
        + "@pytest.mark.xfail(strict=True, reason='DEF-7 (TRD 72.1): not built')\n"
        + "def test_a():\n    assert 0\n"
    )
    root = project(tmp_path, {"tests/test_a.py": body})
    assert run(monkeypatch, root)["passed"] is True


def test_runtime_skip_is_a_warning_not_a_failure(monkeypatch, tmp_path):
    body = TRACED + "import pytest\ndef test_a():\n    pytest.skip('no OCR')\n"
    root = project(tmp_path, {"tests/test_a.py": body})
    report = run(monkeypatch, root)
    assert report["passed"] is True
    assert list(report["warnings"]) == ["tests/test_a.py"]


def test_byte_order_mark_does_not_stop_the_check(monkeypatch, tmp_path):
    root = project(tmp_path, {})
    (root / "tests").mkdir(exist_ok=True)
    (root / "tests" / "test_a.py").write_bytes(
        b"\xef\xbb\xbf" + (TRACED + "import pytest\n@pytest.mark.skip\ndef test_a():\n    pass\n").encode()
    )
    assert list(run(monkeypatch, root)["weakened"]) == ["tests/test_a.py"]


@pytest.mark.parametrize("call", ["it.skip(", "test.only(", "describe.skip(", "xit(", "it.todo("])
def test_typescript_weakening_fails_gate_7(monkeypatch, tmp_path, call):
    text = "// Requirement: TRD §5\n" + call + "'a', () => {});\n"
    root = project(tmp_path, {"src/a.test.ts": text})
    assert list(run(monkeypatch, root)["weakened"]) == ["src/a.test.ts"]


def test_rust_ignore_fails_gate_7(monkeypatch, tmp_path):
    text = "// TRD §5\n#[test]\n#[ignore]\nfn a() { assert!(true); }\n"
    root = project(tmp_path, {"src-tauri/tests/a.rs": text})
    assert list(run(monkeypatch, root)["weakened"]) == ["src-tauri/tests/a.rs"]


def test_skip_rust_leaves_rust_out(monkeypatch, tmp_path):
    root = project(tmp_path, {"src-tauri/tests/a.rs": "#[test]\n#[ignore]\nfn a() {}\n"})
    monkeypatch.setattr(vqg, "PROJECT_ROOT", root)
    assert vqg.run(skip_rust=True, root=root)["passed"] is True


def test_main_exit_code_follows_the_enforced_gates(monkeypatch, tmp_path, capsys):
    root = project(tmp_path, {"tests/test_a.py": "def test_a():\n    assert 1\n"})
    monkeypatch.setattr(vqg, "PROJECT_ROOT", root)
    assert vqg.main([]) == 1
    assert "RESULT: FAIL" in capsys.readouterr().out

    (root / "tests" / "test_a.py").write_text(TRACED + "def test_a():\n    assert 1\n", encoding="utf-8")
    assert vqg.main([]) == 0
    assert "RESULT: PASS" in capsys.readouterr().out
