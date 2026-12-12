"""Compile-only syntax check for the repo's Python files.

Prints one `path:line: message` per error and nothing else, so an agent reads a
handful of lines instead of a compiler dump. It compiles in memory and never
writes bytecode, so unlike `python -m compileall` it cannot create
`__pycache__` folders under protected paths such as tests/fixtures.

Usage (repo root):

    .\\.venv\\Scripts\\python.exe tools\\check_syntax.py            # tools, redactify, tests
    .\\.venv\\Scripts\\python.exe tools\\check_syntax.py tools\\leak_report.py src

Exit codes: 0 no syntax errors, 1 at least one, 2 a given path does not exist.
"""

from __future__ import annotations

import sys
from pathlib import Path

DEFAULT_ROOTS = ("tools", "redactify", "tests")
SKIP_PARTS = {"fixtures", "venv", "__pycache__", "node_modules", "target", ".git"}
SKIP_PREFIXES = {".venv"}


def python_files(root: Path):
    if root.is_file():
        yield root
        return
    for path in sorted(root.rglob("*.py")):
        if SKIP_PARTS.isdisjoint(path.parts) and not any(
            part.startswith(prefix) for prefix in SKIP_PREFIXES for part in path.parts
        ):
            yield path


def main(argv: list[str]) -> int:
    if len(argv) > 1:
        roots = [Path(a) for a in argv[1:]]
    else:
        roots = [Path(r) for r in DEFAULT_ROOTS if Path(r).exists()]

    missing = [r for r in roots if not r.exists()]
    if missing:
        for r in missing:
            print(f"{r}: not found")
        return 2

    checked = errors = 0
    for root in roots:
        for path in python_files(root):
            checked += 1
            try:
                # Not `ast.parse`: it accepts a misplaced `from __future__` import.
                compile(path.read_bytes(), str(path), "exec", dont_inherit=True)
            except SyntaxError as exc:
                errors += 1
                print(f"{path}:{exc.lineno}: {exc.msg}")
            except ValueError as exc:  # e.g. source contains null bytes
                errors += 1
                print(f"{path}:0: {exc}")

    print(f"checked {checked} files, {errors} with syntax errors")
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
