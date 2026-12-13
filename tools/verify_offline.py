"""Check that the built app contains no network behaviour (TRD section 3.1, D-17).

    python tools/verify_offline.py

Looks for remote URLs in dist/, a widened Content Security Policy, HTTP clients
among the direct dependencies, and network, process or filesystem permissions.
Exit code 1 if anything is found. Read-only.
"""

from __future__ import annotations

import json
import re
import sys
import tomllib
from pathlib import Path

from verify_all import format_check_line

# Inert string constants inside library code, never requested at run time: the
# React error-decoder URL and a zustand discussion link (D-17); the names of
# Word's XML formats, the Word viewer's internal `http://docx/` base and the
# licence and help links in docx-preview, jszip and pako comments (D-151).
REMOTE_URL = re.compile(
    r"https?://(?!ipc\.localhost|localhost|schema\.tauri\.app|www\.w3\.org|"
    r"registry\.npmjs\.org|reactjs\.org|github\.com/pmndrs|"
    r"schemas\.openxmlformats\.org/|schemas\.microsoft\.com/office/|docx/|"
    r"stuartk\.com/jszip|stuk\.github\.io/jszip/|raw\.github\.com/Stuk/jszip/|"
    r"github\.com/VolodymyrBaydalka/docxjs|github\.com/nodeca/pako/)"
)
IPC_SOURCES = {"'self'", "ipc:", "http://ipc.localhost"}
RUST_HTTP_CLIENTS = {"reqwest", "ureq", "hyper", "curl", "attohttpc"}
PYTHON_HTTP_CLIENT = re.compile(r"(?mi)^\s*(requests|httpx|urllib3|aiohttp)")
FORBIDDEN_GRANTS = ("http:", "shell:", "process:", "fs:")


def bundle_problems(repo: Path) -> list[str]:
    return [] if (repo / "dist").is_dir() else ["dist/ is missing; run `npm run build` first"]


def remote_url_problems(repo: Path) -> list[str]:
    return [
        f"{path.relative_to(repo).as_posix()} contains a remote URL"
        for path in sorted((repo / "dist").rglob("*"))
        if path.is_file() and REMOTE_URL.search(path.read_text(encoding="utf-8", errors="replace"))
    ]


def csp_problems(repo: Path) -> list[str]:
    conf = json.loads((repo / "src-tauri" / "tauri.conf.json").read_text(encoding="utf-8"))
    security = conf["app"]["security"]
    directives = {}
    for directive in security.get("csp", "").split(";"):
        name, *sources = directive.split() or [""]
        directives[name] = sources
    problems = []
    if directives.get("default-src") != ["'self'"]:
        problems.append("the CSP does not pin default-src to 'self'")
    if "connect-src" not in directives:
        problems.append("the CSP has no connect-src")
    for source in directives.get("connect-src", []):
        if source not in IPC_SOURCES:
            problems.append(f"CSP connect-src grants a remote origin: {source}")
    if security.get("dangerousDisableAssetCspModification"):
        problems.append("CSP modification is disabled (dangerousDisableAssetCspModification)")
    return problems


def dependency_problems(repo: Path) -> list[str]:
    manifest = tomllib.loads((repo / "src-tauri" / "Cargo.toml").read_text(encoding="utf-8"))
    crates = set()
    for table in (manifest, *manifest.get("target", {}).values()):
        for kind in ("dependencies", "dev-dependencies", "build-dependencies"):
            for name, spec in table.get(kind, {}).items():
                crates.add(spec.get("package", name) if isinstance(spec, dict) else name)
    requirements = (repo / "requirements.txt").read_text(encoding="utf-8")
    return [f"Rust dependency is an HTTP client: {name}" for name in sorted(crates & RUST_HTTP_CLIENTS)] + [
        f"Python dependency is an HTTP client: {name}" for name in PYTHON_HTTP_CLIENT.findall(requirements)
    ]


def capability_problems(repo: Path) -> list[str]:
    files = sorted((repo / "src-tauri" / "capabilities").glob("*.json"))
    if not files:
        return ["src-tauri/capabilities holds no capability file"]
    return [
        f"{path.name} grants a network, process or filesystem permission: {grant}"
        for path in files
        for grant in FORBIDDEN_GRANTS
        if grant in path.read_text(encoding="utf-8")
    ]


def run(repo: Path) -> dict[str, list[str]]:
    """Every check's problems by check name; an empty list is a pass."""
    return {
        "dist-built": bundle_problems(repo),
        "no-remote-urls": remote_url_problems(repo),
        "csp": csp_problems(repo),
        "no-http-client": dependency_problems(repo),
        "capabilities": capability_problems(repo),
    }


def main() -> int:
    results = run(Path(__file__).resolve().parent.parent)
    for name, problems in results.items():
        print(format_check_line(name, "FAIL" if problems else "PASS", int(bool(problems))))
        for problem in problems:
            print("    " + problem)
    failed = any(results.values())
    print("RESULT: FAIL" if failed else "RESULT: PASS")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
