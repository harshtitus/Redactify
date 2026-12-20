"""One-command Redactify verification gate. One line per check, details only
for a failure, exit code 1 if anything failed.

Python port of ``tools/verify_all.ps1`` (Windows parity).

Options mirror the .ps1 switches:

--quick               Skip the frontend build, the offline check, cargo test,
                      pytest, the PDF output check and the UI
                      end-to-end tests; everything else still runs.
--skip-quality-gates  Skip the test quality gates (test-suite spec §20) and
                      the coverage audit.
--verbose             Show each command, its full output and the time it took,
                      and save it all to out_review/verify_all_<time>.log.

Read-only: runs checks, edits nothing. Safe to run from any directory; it
changes to the repo root first.
"""

import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import List, Optional, Sequence, TextIO, Tuple

DETAIL_INDENT = "    "
# The open log of a --verbose run; None in a normal one.
verbose_log: Optional[TextIO] = None
DETAIL_LIMIT = 15
PROTECTED_DIFF_FAIL_DETAIL_LIMIT = 5

# THE SINGLE SOURCE for the protected list, as git pathspecs. Do not re-list the
# paths in another script; import them.
_PROTECTED = (
    "AGENTS.md",
    "Archive/",
    "tests/fixtures/**",
    "Agents/tests/fixtures/**",
    "Agents/config/default-presets.json",
    "Agents/PROTECTED.sha256",
    "docs/REDACTIFY_TRD_1_4.md",
    "docs/REDACTIFY_CONOPS.md",
    # Holds the Fixer's PreToolUse guard, so a guarded agent cannot disable it.
    ".github/hooks/**",
    ".github/agents/**",
)


def protected_paths() -> List[str]:
    """The protected paths, as git pathspecs."""
    return list(_PROTECTED)


def find_tool(name: str) -> Optional[str]:
    """Locate an external tool on PATH (cargo, npx, git, ...)."""
    return shutil.which(name)


def find_interpreter(repo_root: Path, is_windows: Optional[bool] = None) -> Path:
    """Return the Python interpreter to drive the checks with.

    If this script itself runs inside the repo's ``.venv``, ``sys.executable``
    is already the right interpreter. Otherwise fall back to the venv layout:
    ``.venv/Scripts/python.exe`` on Windows, ``.venv/bin/python`` elsewhere
    (the .ps1 hardcodes the Windows form; this generalises it per OS).
    """
    if is_windows is None:
        is_windows = os.name == "nt"
    venv_dir = repo_root / ".venv"
    exe = Path(sys.executable)
    try:
        exe.relative_to(venv_dir)
        return exe
    except ValueError:
        pass
    if is_windows:
        return venv_dir / "Scripts" / "python.exe"
    return venv_dir / "bin" / "python"


def default_ocr_bin() -> Optional[str]:
    """The .ps1's default Windows Tesseract path, when it actually exists.

    Decision: the engine's ``configure_tesseract()`` only reads
    ``REDACTIFY_OCR_BIN`` and never probes an install path itself, so the gate
    must keep supplying the same default the .ps1 did -- but only when the
    variable is unset and the path exists. The env var is what
    ``configure_tesseract()`` applies to pytesseract, so the lookup is still
    done through the engine's own mechanism.
    """
    if os.name != "nt":
        return None
    candidate = Path(r"C:\Program Files\Tesseract-OCR\tesseract.exe")
    if candidate.is_file():
        return str(candidate)
    return None


def playwright_chromium_installed() -> bool:
    """Whether Playwright has downloaded Chromium into its per-OS browser folder."""
    override = os.environ.get("PLAYWRIGHT_BROWSERS_PATH")
    if override:
        browsers = Path(override)
    elif os.name == "nt":
        browsers = Path(os.environ.get("LOCALAPPDATA") or Path.home() / "AppData" / "Local") / "ms-playwright"
    elif sys.platform == "darwin":
        browsers = Path.home() / "Library" / "Caches" / "ms-playwright"
    else:
        browsers = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "ms-playwright"
    return any(path.is_dir() for path in browsers.glob("chromium*"))


def resolve_tool_cmd(cmd: Sequence[str]) -> Optional[List[str]]:
    """Replace a bare command name with its full PATH resolution.

    PowerShell resolves ``npx`` to ``npx.cmd`` when invoking a check; raw
    subprocess does not, so the resolved path must be substituted (None when
    the tool is missing, which the .ps1 reports as exit 127).
    """
    resolved = find_tool(cmd[0])
    if resolved is None:
        return None
    return [resolved, *cmd[1:]]


def format_check_line(name: str, status: str, code: int) -> str:
    """'{0,-18} {1} (exit {2})' as in the .ps1."""
    return "{:<18} {} (exit {})".format(name, status, code)


def say(line: str) -> None:
    """Print a line, and log it in a --verbose run."""
    # Flushed: a check can take minutes, and a piped gate would look hung.
    print(line, flush=True)
    if verbose_log:
        verbose_log.write(line + "\n")
        verbose_log.flush()


def verbose_cmd(cmd: Sequence[str]) -> List[str]:
    """The command with its quiet options replaced, so each test gets a line."""
    loud = [arg.replace("--reporter=basic", "--reporter=verbose") for arg in cmd if arg != "-q"]
    return loud + ["-v"] if "pytest" in cmd else loud


def _useful_lines(raw: Sequence[str]) -> List[str]:
    return [line for line in raw if line.strip()]


def run_check(name: str, cmd: Sequence[str], show_tail: bool = False) -> Tuple[str, int, List[str]]:
    """Run one check. Returns (status, exit_code, detail lines).

    Detail lines are the filtered, non-blank output, truncated to the first
    15 lines (or the last 15 for test runners whose summary comes last). The
    caller applies the 4-space indent when printing. A --verbose run shows every
    line as it arrives instead, so it has no detail left to return.
    """
    started = time.monotonic()
    if verbose_log:
        cmd = verbose_cmd(cmd)
        say("")
        say("{}: {}".format(name, subprocess.list2cmdline(cmd)))
    lines: List[str] = []
    try:
        with subprocess.Popen(
            list(cmd),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
        ) as proc:
            for line in proc.stdout:
                lines.append(line.rstrip("\n"))
                if verbose_log:
                    say(DETAIL_INDENT + lines[-1])
        code = proc.returncode
        lines = _useful_lines(lines)
    except OSError as exc:
        code = 127
        lines = [str(exc)]

    status = "PASS" if code == 0 else "FAIL"
    if verbose_log and code != 127:
        say("{}took {:.1f}s".format(DETAIL_INDENT, time.monotonic() - started))
        return status, code, []
    if code != 0:
        shown = lines[-DETAIL_LIMIT:] if show_tail else lines[:DETAIL_LIMIT]
        return status, code, shown
    return status, code, []


def evaluate_protected_diff(repo_root: Path, git_exe: str) -> Tuple[str, Optional[int], List[str]]:
    """Protected-paths diff. Returns (status, exit code, output lines).

    Status is 'SKIP' (not a repo / no commits), 'FAIL' (git error or protected
    files touched) or 'PASS' (clean). The returned lines
    are already formatted and printed as-is, matching the .ps1's plain
    'protected-diff ...' lines.
    """

    def git(args: Sequence[str]) -> subprocess.CompletedProcess:
        return subprocess.run(
            [git_exe, *args],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
            cwd=str(repo_root),
        )

    if git_exe is None:
        return (
            "SKIP",
            None,
            ["protected-diff SKIP (git not found on PATH: protected files are NOT being checked)"],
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
    lines = _useful_lines(proc.stdout.splitlines())
    if proc.returncode != 0:
        detail = [DETAIL_INDENT + line for line in lines[:PROTECTED_DIFF_FAIL_DETAIL_LIMIT]]
        return "FAIL", proc.returncode, ["protected-diff FAIL (git exit {})".format(proc.returncode)] + detail
    if lines:
        return "FAIL", proc.returncode, ["protected-diff CHANGED"] + [DETAIL_INDENT + line for line in lines]
    return "PASS", 0, ["protected-diff clean"]


# (name, command, whether the useful output comes last)
Check = Tuple[str, List[str], bool]


def run_checks(checks: Sequence[Check]) -> bool:
    """Run the checks in order, print one line each, and say whether all passed."""
    passed = True
    for name, cmd, show_tail in checks:
        resolved = resolve_tool_cmd(cmd)
        if resolved is None:
            status, code, detail = "FAIL", 127, ["'{}' not found on PATH".format(cmd[0])]
        else:
            status, code, detail = run_check(name, resolved, show_tail=show_tail)
        say(format_check_line(name, status, code))
        for line in detail:
            say(DETAIL_INDENT + line)
        passed = passed and code == 0
    return passed


def ensure_ocr_env() -> None:
    """Set REDACTIFY_OCR_BIN if unset and the default install path exists.

    Mirrors the .ps1: the variable wins, the default is only a fallback, and
    it is set for this process so the pytest run inherits the same binary.
    configure_tesseract() (run by the ocr-engine check) applies it.
    """
    if not os.environ.get("REDACTIFY_OCR_BIN"):
        default = default_ocr_bin()
        if default:
            os.environ["REDACTIFY_OCR_BIN"] = default


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--quick", action="store_true", help="skip the test suites")
    parser.add_argument(
        "--skip-quality-gates", action="store_true", help="skip the test quality gates (test-suite spec §20) and the coverage audit"
    )
    parser.add_argument("--verbose", action="store_true", help="show and log the full output of every check")
    args = parser.parse_args(argv)

    repo_root = Path(__file__).resolve().parent.parent
    os.chdir(repo_root)
    if not args.verbose:
        return run_gate(args, repo_root)

    global verbose_log
    log_path = repo_root / "out_review" / time.strftime("verify_all_%Y%m%d_%H%M%S.log")
    log_path.parent.mkdir(exist_ok=True)
    with log_path.open("w", encoding="utf-8") as verbose_log:
        try:
            code = run_gate(args, repo_root)
            say("Full output: {}".format(log_path))
        finally:
            verbose_log = None
    return code


def run_gate(args: argparse.Namespace, repo_root: Path) -> int:
    """Run every check the options ask for. Returns the exit code."""

    py = str(find_interpreter(repo_root))
    manifest = "src-tauri/Cargo.toml"
    warned = False

    # Checker output can hold characters a Windows console code page cannot print.
    sys.stdout.reconfigure(errors="replace")

    passed = run_checks([
        ("py-syntax", [py, "tools/check_syntax.py"], False),
        ("cargo-check", ["cargo", "check", "--manifest-path", manifest, "--message-format=short", "-q"], False),
        ("tsc", ["npx", "tsc", "--noEmit", "--pretty", "false"], False),
        # The frontend suite was previously invisible to this gate: tsc
        # type-checks src/ but runs no tests, so 35 failing vitest cases still
        # printed RESULT: PASS.
        ("vitest", ["npx", "vitest", "run", "--reporter=basic"], True),
        # Static analysis and formatting (TRD §2.1: Clippy, ESLint, Rustfmt +
        # Prettier). Nothing ran these before, so drift accumulated unseen.
        # Clippy treats a warning as a failure; the format checks never rewrite.
        ("clippy", ["cargo", "clippy", "--manifest-path", manifest, "-q", "--", "-D", "warnings"], False),
        ("rustfmt", ["cargo", "fmt", "--manifest-path", manifest, "--check"], False),
        ("eslint", ["npx", "eslint", "."], False),
        ("prettier", ["npx", "prettier", "--check", "."], False),
    ])

    # OCR is required: a missing Tesseract FAILS
    # the gate instead of letting pytest skip the OCR tests. Probed through
    # the engine's own configuration.
    ensure_ocr_env()
    ocr_probe = (
        "import pytesseract; from redactify.formats.image_format import configure_tesseract; "
        "configure_tesseract(); print(pytesseract.get_tesseract_version())"
    )
    passed &= run_checks([("ocr-engine", [py, "-c", ocr_probe], False)])

    # Test quality gates (test-suite spec §20): Gates 1 (traceability) and 7 (no
    # weakening) fail the check; the others are reported (owner decision 2026-12-19).
    if not args.skip_quality_gates:
        passed &= run_checks([
            ("quality-gates", [py, "tools/verify_quality_gates.py"], True),
            ("audit-cov", [py, "tools/audit_test_coverage.py"], True),
        ])

    if not args.quick:
        passed &= run_checks([
            # Build first so the offline check reads the current bundle (D-162).
            ("frontend-build", ["npm", "run", "build"], True),
            ("offline", [py, "tools/verify_offline.py"], False),
            ("cargo-test", ["cargo", "test", "--manifest-path", manifest, "-q"], True),
            ("pytest", [py, "-m", "pytest", "-q"], True),
        ])
        # Redirected for this check only, so it never replaces a test-1.pdf in
        # the root and the suites above keep the caller's own value.
        review_dir = repo_root / "out_review" / "verify_redactify"
        review_dir.mkdir(parents=True, exist_ok=True)
        previous_out = os.environ.get("REDACTIFY_OUT")
        os.environ["REDACTIFY_OUT"] = str(review_dir / "test-1.pdf")
        passed &= run_checks([("verify-pdf", [py, "tools/verify_redactify.py"], True)])
        if previous_out is None:
            del os.environ["REDACTIFY_OUT"]
        else:
            os.environ["REDACTIFY_OUT"] = previous_out
        # UI end-to-end tests need a browser that is downloaded separately.
        if playwright_chromium_installed():
            passed &= run_checks([("ui-e2e", ["npx", "playwright", "test"], True)])
        else:
            say(
                "{:<18} SKIP (Playwright Chromium not installed; run: npx playwright install chromium)".format("ui-e2e")
            )

    # Protected paths must be untouched. CHANGED is expected only if YOU
    # edited one. Needs a git repository with at least one commit; without one
    # it cannot check, and says so instead of failing.
    git_exe = find_tool("git")
    status, code, lines = evaluate_protected_diff(repo_root, git_exe)
    for line in lines:
        say(line)
    if status == "FAIL":
        passed = False
    elif status == "SKIP":
        warned = True

    if not passed:
        say("RESULT: FAIL")
        return 1
    if warned:
        say("RESULT: PASS (with warnings)")
        return 0
    say("RESULT: PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
