"""Release verification: builds, tests, lint, formatting and the offline review.

    python tools/verify_release.py

One line per check, details only for a failure, exit code 1 if anything failed.
Run it with tools/verify_all.py before a release; that gate covers the Python
suite and the protected files, which are not repeated here.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path

from verify_all import Check, find_interpreter, run_checks

MANIFEST = ["--manifest-path", "src-tauri/Cargo.toml"]


def checks(python: str) -> list[Check]:
    return [
        ("frontend-build", ["npm", "run", "build"], True),
        ("frontend-tests", ["npm", "test"], True),
        ("frontend-lint", ["npm", "run", "lint"], True),
        ("frontend-format", ["npm", "run", "format:check"], True),
        ("rust-tests", ["cargo", "test", *MANIFEST], True),
        ("rust-clippy", ["cargo", "clippy", *MANIFEST, "--all-targets", "--", "-D", "warnings"], True),
        ("rust-format", ["cargo", "fmt", *MANIFEST, "--", "--check"], False),
        ("rust-e2e-probes", ["cargo", "test", *MANIFEST, "--", "--ignored"], True),
        ("offline-review", [python, "tools/verify_offline.py"], False),
    ]


def main() -> int:
    repo = Path(__file__).resolve().parent.parent
    os.chdir(repo)
    sys.stdout.reconfigure(errors="replace")
    passed = run_checks(checks(str(find_interpreter(repo))))
    print("RESULT: PASS" if passed else "RESULT: FAIL")
    return int(not passed)


if __name__ == "__main__":
    sys.exit(main())
