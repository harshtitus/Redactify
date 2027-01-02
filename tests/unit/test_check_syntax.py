"""Tests for tools/check_syntax.py, the gate's Python syntax check.

Requirement: DEP (the gate must fail on a Python file that cannot be imported)
Technique: error_guessing
Oracle: Independent - the same source is refused by the interpreter itself
"""

import importlib.util
from pathlib import Path

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement("DEP")]

TOOL = Path(__file__).resolve().parents[2] / "tools" / "check_syntax.py"
SPEC = importlib.util.spec_from_file_location("check_syntax", TOOL)
check_syntax = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_syntax)


@pytest.mark.parametrize(
    ("source", "expected_exit"),
    [
        ("value = 1\n", 0),
        ("def broken(:\n", 1),
        # `ast.parse` accepts these two; only compiling refuses them.
        ("import os\nfrom __future__ import annotations\n", 1),
        ("return 1\n", 1),
    ],
)
def test_check_syntax_agrees_with_the_compiler(tmp_path, capsys, source, expected_exit):
    path = tmp_path / "sample.py"
    path.write_text(source, encoding="utf-8")

    assert check_syntax.main(["check_syntax", str(path)]) == expected_exit
    assert f"checked 1 files, {expected_exit} with syntax errors" in capsys.readouterr().out
    assert not list(tmp_path.rglob("__pycache__")), "the check must not write bytecode"
