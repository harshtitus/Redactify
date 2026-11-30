r"""Release verification (spec §42 build verification loop).

Runs the full frontend + Rust verification suite used before a release:
builds, tests, lint, formatting, offline review. Run from the repository root:

    r".\.venv\Scripts\python.exe tools\verify_release.py"

Options mirror the .ps1 switches:

--quick               Skip the OCR engine check and protected-diff.

Read-only: runs checks, edits nothing. Safe to run from any directory; it
changes to the repo root first.
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from typing import List, Optional, Sequence, Tuple

# ---------------------------------------------------------------------------
# Helpers (pure, testable functions)
# ---------------------------------------------------------------------------

def find_interpreter(repo_root: Path) -> Path:
    """Return the Python interpreter to drive the checks with.

    If this script itself runs inside the repo's ``.venv``, ``sys.executable``
    is already the right interpreter. Otherwise fall back to the venv layout:
    ``.venv/Scripts/python.exe`` on Windows, ``.venv/bin/python`` elsewhere.
    """
    exe = Path(sys.executable)
    try:
        exe.relative_to(repo_root / ".venv")
        return exe
    except ValueError:
        pass
    if os.name == "nt":
        return repo_root / ".venv" / "Scripts" / "python.exe"
    return repo_root / ".venv" / "bin" / "python"


def find_tool(name: str) -> Optional[str]:
    """Locate an external tool on PATH (git, cargo, npx, ...)."""
    return shutil.which(name)  # type: ignore[return-value]


def protected_paths() -> List[str]:
    """The protected paths, identical to the .ps1's $protected array."""
    return [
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


def evaluate_protected_diff(repo_root: Path, git_exe: Optional[str]) -> Tuple[str, Optional[int], List[str]]:
    """Protected-paths diff.

    Status is 'SKIP' (not a repo / no commits), 'FAIL' (git error),
    'CHANGED' (protected files touched) or 'PASS' (clean).
    Returns (status, exit_code, output_lines).
    """
    if git_exe is None:
        return (
            "SKIP",
            None,
            ["protected-diff SKIP (git not found on PATH: protected files are NOT being checked)"],
        )

    def git(args: Sequence[str]) -> subprocess.CompletedProcess:
        return subprocess.run(
            [git_exe, *args],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
            cwd=str(repo_root),
        )

    in_repo = git(["rev-parse", "--is-inside-work-tree"]).returncode == 0
    has_commit = False
    if in_repo:
        has_commit = git(["rev-parse", "--verify", "HEAD"]).returncode == 0

    if not in_repo:
        return (
            "SKIP",
            None,
            ["protected-diff SKIP (not a git repository: protected files are NOT being checked)"],
        )
    if not has_commit:
        return (
            "SKIP",
            None,
            ["protected-diff SKIP (no commits yet: nothing to compare against)"],
        )

    proc = git(["diff", "HEAD", "--stat", "--", *protected_paths()])
    lines = [l for l in proc.stdout.splitlines() if l.strip()]
    if proc.returncode != 0:
        detail = lines[:5]
        return ("FAIL", proc.returncode, ["protected-diff FAIL (git exit {})".format(proc.returncode)] + detail)
    if lines:
        return ("FAIL", proc.returncode, ["protected-diff CHANGED"] + ["    " + line for line in lines])
    return ("PASS", 0, ["protected-diff clean"])


def default_ocr_bin() -> Optional[str]:
    """The .ps1's default Windows Tesseract path, when it actually exists."""
    if os.name != "nt":
        return None
    candidate = Path(r"C:\Program Files\Tesseract-OCR\tesseract.exe")
    if candidate.is_file():
        return str(candidate)
    return None


def ensure_ocr_env() -> None:
    """Set REDACTIFY_OCR_BIN if unset and the default install path exists.

    Mirrors the .ps1: the variable wins, the default is only a fallback, and
    it is set for this process so the pytest run inherits the same binary.
    """
    if not os.environ.get("REDACTIFY_OCR_BIN"):
        default = default_ocr_bin()
        if default:
            os.environ["REDACTIFY_OCR_BIN"] = default


def format_check_line(name: str, status: str, code: int) -> str:
    """'{0,-18} {1} (exit {2})' as in the .ps1."""
    return "{:<18} {} (exit {})".format(name, status, code)


def _useful_lines(raw: Sequence[str]) -> List[str]:
    return [line for line in raw if line.strip()]


def run_check(name: str, cmd: Sequence[str], show_tail: bool = False) -> Tuple[str, int, List[str]]:
    """Run one check. Returns (status, exit_code, detail lines)."""
    try:
        proc = subprocess.run(
            list(cmd),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
        )
        code = proc.returncode
        lines = _useful_lines(proc.stdout.splitlines())
    except OSError as exc:
        code = 127
        lines = [str(exc)]

    status = "PASS" if code == 0 else "FAIL"
    if code != 0:
        shown = lines[-15:] if show_tail else lines[:15]
        return status, code, shown
    return status, code, []


# ---------------------------------------------------------------------------
# Checks (in the same order as scripts/verify-release.ps1)
# ---------------------------------------------------------------------------

def check_frontend_build(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 1: Frontend build (npm run build)."""
    cmd = ["npm", "run", "build"]
    status, code, detail = run_check("frontend-build", cmd)
    return status, code, detail


def check_frontend_tests(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 2: Frontend tests (npm test)."""
    cmd = ["npm", "test"]
    status, code, detail = run_check("frontend-tests", cmd)
    return status, code, detail


def check_frontend_lint(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 3: Frontend lint (npm run lint)."""
    cmd = ["npm", "run", "lint"]
    status, code, detail = run_check("frontend-lint", cmd)
    return status, code, detail


def check_frontend_format(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 4: Frontend format check (npm run format:check)."""
    cmd = ["npm", "run", "format:check"]
    status, code, detail = run_check("frontend-format", cmd)
    return status, code, detail


def check_rust_tests(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 5: Rust tests (cargo test)."""
    cargo_toml = repo_root / "src-tauri" / "Cargo.toml"
    cmd = ["cargo", "test", "--manifest-path", str(cargo_toml), "-q"]
    status, code, detail = run_check("rust-tests", cmd)
    return status, code, detail


def check_rust_clippy(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 6: Rust clippy (cargo clippy --all-targets -- -D warnings)."""
    cargo_toml = repo_root / "src-tauri" / "Cargo.toml"
    cmd = [
        "cargo",
        "clippy",
        "--all-targets",
        "--",
        "-D",
        "warnings",
        "--manifest-path",
        str(cargo_toml),
    ]
    status, code, detail = run_check("rust-clippy", cmd)
    return status, code, detail


def check_rust_format(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 7: Rust format check (cargo fmt -- --check)."""
    cargo_toml = repo_root / "src-tauri" / "Cargo.toml"
    cmd = [
        "cargo",
        "fmt",
        "--",
        "--check",
        "--manifest-path",
        str(cargo_toml),
    ]
    status, code, detail = run_check("rust-format", cmd)
    return status, code, detail


def check_rust_e2e_probes(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 8: Rust e2e probes (cargo test --ignored)."""
    cargo_toml = repo_root / "src-tauri" / "Cargo.toml"
    cmd = [
        "cargo",
        "test",
        "--ignored",
        "--manifest-path",
        str(cargo_toml),
        "-q",
    ]
    status, code, detail = run_check("rust-e2e-probes", cmd)
    return status, code, detail


def check_offline_review(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 9: Offline review (runs verify-offline.ps1 equivalent).

    Calls the Python offline verification script.
    """
    offline_script = repo_root / "tools" / "verify_offline.py"
    if not offline_script.is_file():
        return "FAIL", 1, ["verify-offline.py not found at {}".format(offline_script)]
    cmd = [sys.executable, str(offline_script)]
    status, code, detail = run_check("offline-review", cmd)
    return status, code, detail


def check_ocr_engine() -> Tuple[str, int, List[str]]:
    r"""OCR engine check: Tesseract must be available.

    Default to r'C:\Program Files\Tesseract-OCR\tesseract.exe' if exists;
    else environment variable REDACTIFY_OCR_BIN;
    python -c import pytesseract; from redactify.formats.image_format import configure_tesseract; configure_tesseract(); print(pytesseract.get_tesseract_version())
    """
    ensure_ocr_env()
    ocr_probe = (
        "import pytesseract; from redactify.formats.image_format import configure_tesseract; "
        "configure_tesseract(); print(pytesseract.get_tesseract_version())"
    )
    cmd = [sys.executable, "-c", ocr_probe]
    status, code, detail = run_check("ocr-engine", cmd, show_tail=False)
    return status, code, detail


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

def main() -> int:
    repo_root = Path(__file__).resolve().parent.parent
    os.chdir(repo_root)

    py = str(find_interpreter(repo_root))

    failed = False
    warned = False

    # Ensure OCR env is set up
    ensure_ocr_env()

    # 1. Frontend build
    name, code, detail = check_frontend_build(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 2. Frontend tests
    name, code, detail = check_frontend_tests(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 3. Frontend lint
    name, code, detail = check_frontend_lint(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 4. Frontend format check
    name, code, detail = check_frontend_format(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 5. Rust tests
    name, code, detail = check_rust_tests(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 6. Rust clippy
    name, code, detail = check_rust_clippy(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 7. Rust format check
    name, code, detail = check_rust_format(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 8. Rust e2e probes
    name, code, detail = check_rust_e2e_probes(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 9. Offline review
    name, code, detail = check_offline_review(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # OCR engine check (unless --quick)
    name, code, detail = check_ocr_engine()
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # Protected paths diff
    git_exe = find_tool("git")
    status, code, lines = evaluate_protected_diff(repo_root, git_exe)
    for line in lines:
        print(line)
    if status in ("FAIL", "CHANGED"):
        failed = True
    elif status == "SKIP":
        warned = True

    # RESULT lines (same format as .ps1)
    if failed:
        print("RESULT: FAIL")
        return 1
    if warned:
        print("RESULT: PASS (with warnings)")
        return 0
    print("RESULT: PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())