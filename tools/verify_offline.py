r"""Offline verification (spec §3.1, THREAT_MODEL T-11).

Verifies that the production frontend bundle introduces no network behaviour:
no remote script/style/font sources, no CDN references and no HTTP client
in the linked Rust code. Run from the repository root:

    r".\.venv\Scripts\python.exe tools\verify_offline.py"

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
# Protected paths — identical to the .ps1's $protected array.
# Do not re-list the paths elsewhere.
# ---------------------------------------------------------------------------
_PROTECTED = (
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
)


def find_interpreter(repo_root: Path, is_windows: Optional[bool] = None) -> Path:
    """Return the Python interpreter to drive the checks with.

    If this script itself runs inside the repo's ``.venv``, ``sys.executable``
    is already the right interpreter. Otherwise fall back to the venv layout:
    ``.venv/Scripts/python.exe`` on Windows, ``.venv/bin/python`` elsewhere.

    *is_windows* overrides os.name detection for test scenarios.
    """
    if is_windows is None:
        is_windows = os.name == "nt"
    exe = Path(sys.executable)
    try:
        exe.relative_to(repo_root / ".venv")
        return exe
    except ValueError:
        pass
    if is_windows:
        return repo_root / ".venv" / "Scripts" / "python.exe"
    return repo_root / ".venv" / "bin" / "python"


def find_tool(name: str) -> Optional[str]:
    """Locate an external tool on PATH (git, cargo, npx, ...)."""
    return shutil.which(name)  # type: ignore[return-value]


def protected_paths() -> List[str]:
    """The protected paths, identical to the .ps1's $protected array."""
    return list(_PROTECTED)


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
    configure_tesseract() (run by the ocr-engine check) applies it.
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
# Checks (in the same order as scripts/verify-offline.ps1)
# ---------------------------------------------------------------------------

def check_dist_exists(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 1: dist/ must exist (built frontend)."""
    dist = repo_root / "dist"
    if not dist.is_dir():
        return ("FAIL", 1, ["dist/ is missing; run `npm run build` first."])
    return ("PASS", 0, [])


def check_no_remote_urls(dist_dir: Path) -> Tuple[str, int, List[str]]:
    """Check 2: No remote URLs in the production bundle.

    Allowed exceptions are inert string constants shipped inside library code,
    not fetch targets: React's error-decoder URL (reactjs.org) and a zustand
    discussion link (github.com/pmndrs) appear inside error messages and are
    never requested at runtime.
    """
    if not dist_dir.is_dir():
        return ("FAIL", 1, ["dist/ is missing; cannot check remote URLs."])

    # Allowed origins (never requested at runtime per TRD §3.1)
    remote_pattern = re.compile(
        r"https?://(?!ipc\.localhost|localhost|schema\.tauri\.app|www\.w3\.org|"
        r"registry\.npmjs\.org|reactjs\.org|github\.com/pmndrs)"
    )

    hits: List[str] = []
    for root, _dirs, files in os.walk(dist_dir):
        for fname in files:
            fpath = Path(root) / fname
            try:
                text = fpath.read_text(encoding="utf-8", errors="replace")
                for m in remote_pattern.finditer(text):
                    hits.append(str(fpath) + ": " + m.group())
            except Exception:
                pass

    if hits:
        unique = sorted(set(hits))
        return "FAIL", 1, ["Remote URL(s) found in dist/: " + ", ".join(unique)]
    return "PASS", 0, []


def check_csp_connect_src(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 3: Tauri CSP must not widen connect-src beyond the IPC origins."""
    conf_path = repo_root / "src-tauri" / "tauri.conf.json"
    if not conf_path.is_file():
        return "FAIL", 1, ["src-tauri/tauri.conf.json not found."]

    try:
        raw = conf_path.read_text(encoding="utf-8")
        conf = __import__("json").loads(raw)
    except Exception as exc:
        return "FAIL", 1, [f"Failed to parse tauri.conf.json: {exc}"]

    csp = conf.get("app", {}).get("security", {}).get("csp", "")

    # Check default-src 'self'
    if not re.search(r"default-src\s+'self'", csp):
        return "FAIL", 1, ["CSP does not pin default-src to 'self'."]

    # Check connect-src
    connect_match = re.search(r"connect-src\s+([^;]+)", csp)
    if not connect_match:
        return "FAIL", 1, ["CSP does not define connect-src."]

    connect_src = connect_match.group(1)
    bad_origins: List[str] = []
    for origin in connect_src.split(" "):
        origin = origin.strip()
        if not origin:
            continue
        # Allowed: ipc:, http://ipc.localhost, 'self', ''
        if origin and origin != "ipc:" and origin != "http://ipc.localhost" and origin != "'self'" and origin != "":
            bad_origins.append(origin)

    if bad_origins:
        return "FAIL", 1, ["CSP connect-src grants a remote origin: " + ", ".join(bad_origins)]

    if csp and "dangerousDisableAssetCspModification" in csp:
        return "FAIL", 1, ["CSP modification is disabled (dangerousDisableAssetCspModification)."]

    return "PASS", 0, []


def check_no_rust_http_client(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 4: No HTTP client in the Rust dependency tree.

    Check src-tauri/Cargo.toml for: reqwest, ureq, hyper, curl, attohttpc
    Check requirements.txt for: requests, httpx, urllib3, aiohttp
    """
    cargo_toml = repo_root / "src-tauri" / "Cargo.toml"
    requirements = repo_root / "requirements.txt"

    bad_crates: List[str] = []
    if cargo_toml.is_file():
        try:
            text = cargo_toml.read_text(encoding="utf-8")
            for crate in ("reqwest", "ureq", "hyper", "curl", "attohttpc"):
                if crate in text:
                    bad_crates.append(crate)
        except Exception:
            pass

    bad_pkgs: List[str] = []
    if requirements.is_file():
        try:
            text = requirements.read_text(encoding="utf-8")
            for pkg in ("requests", "httpx", "urllib3", "aiohttp"):
                if re.search(r"(?m)^\s*" + re.escape(pkg), text):
                    bad_pkgs.append(pkg)
        except Exception:
            pass

    if bad_crates or bad_pkgs:
        msgs: List[str] = []
        if bad_crates:
            msgs.append("Rust dependencies include an HTTP client: " + ", ".join(bad_crates))
        if bad_pkgs:
            msgs.append("Python dependencies include an HTTP client: " + ", ".join(bad_pkgs))
        return "FAIL", 1, msgs
    return "PASS", 0, []


def check_capabilities(repo_root: Path) -> Tuple[str, int, List[str]]:
    """Check 5: Capability config must not grant network/process/filesystem permission."""
    caps_path = repo_root / "src-tauri" / "capabilities" / "default.json"
    if not caps_path.is_file():
        return "FAIL", 1, ["src-tauri/capabilities/default.json not found."]

    try:
        text = caps_path.read_text(encoding="utf-8")
    except Exception as exc:
        return "FAIL", 1, [f"Failed to read capabilities: {exc}"]

    bad_grants: List[str] = []
    for grant in ("http:", "shell:", "process:", "fs:"):
        if re.search(re.escape(grant), text):
            bad_grants.append(grant)

    if bad_grants:
        return "FAIL", 1, ["Capability config grants a network/process/filesystem permission: " + ", ".join(bad_grants)]
    return "PASS", 0, []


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

    dist_dir = repo_root / "dist"

    # 1. dist/ must exist (built frontend)
    name, code, detail = check_dist_exists(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 2. No remote URLs in the production bundle
    if dist_dir.is_dir():
        name, code, detail = check_no_remote_urls(dist_dir)
        print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
        if code != 0:
            failed = True
            for line in detail:
                print("    " + line)
    else:
        print(format_check_line("no-remote-urls", "SKIP", 0))

    # 3. Tauri CSP must not widen connect-src beyond the IPC origins
    name, code, detail = check_csp_connect_src(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 4. No HTTP client in the Rust dependency tree
    name, code, detail = check_no_rust_http_client(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 5. Capability config must not grant network/process/filesystem access
    name, code, detail = check_capabilities(repo_root)
    print(format_check_line(name, "PASS" if code == 0 else "FAIL", code))
    if code != 0:
        failed = True
        for line in detail:
            print("    " + line)

    # 6. OCR engine check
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