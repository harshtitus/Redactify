"""Check that this machine has what building and testing Redactify needs.

    python tools/doctor.py

Prints one line per prerequisite, with the command that fixes a missing one.
Exit code 1 if a required one is missing. Changes nothing and contacts no
network. Versions follow docs/DEPENDENCIES.md and src-tauri/Cargo.toml.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path
from typing import NamedTuple, Optional

from verify_all import default_ocr_bin, find_interpreter, find_tool, playwright_chromium_installed

ROOT = Path(__file__).resolve().parent.parent
PDFIUM_DIR = ROOT / "src-tauri" / "pdfium"
# README "Requirements" (D-173).
NODE_MIN = (24, 0)
PYTHON_MIN = (3, 13)


class Check(NamedTuple):
    name: str
    ok: bool
    required: bool
    fix: str


def parse_version(text: Optional[str]) -> Optional[tuple[int, ...]]:
    """The first dotted version in a tool's output, e.g. 'rustc 1.94.0 (...)' -> (1, 94, 0)."""
    match = re.search(r"(\d+)\.(\d+)(?:\.(\d+))?", text or "")
    return tuple(int(part) for part in match.groups() if part is not None) if match else None


def at_least(text: Optional[str], minimum: tuple[int, ...]) -> bool:
    found = parse_version(text)
    return found is not None and found >= minimum


def tool_output(command: list[str]) -> Optional[str]:
    """A command's output, or None if it is missing or fails."""
    path = find_tool(command[0]) if not os.path.isabs(command[0]) else command[0]
    if path is None:
        return None
    try:
        done = subprocess.run([path, *command[1:]], capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return (done.stdout or done.stderr) if done.returncode == 0 else None


def rust_minimum() -> tuple[int, ...]:
    package = tomllib.loads((ROOT / "src-tauri" / "Cargo.toml").read_text(encoding="utf-8"))["package"]
    return parse_version(package["rust-version"]) or (0,)


def pdfium_library(platform: str) -> str:
    if platform == "win32":
        return "pdfium.dll"
    return "libpdfium.dylib" if platform == "darwin" else "libpdfium.so"


def checks(platform: str = sys.platform) -> list[Check]:
    rust_min = rust_minimum()
    python = find_interpreter(ROOT, platform == "win32")
    tesseract = os.environ.get("REDACTIFY_OCR_BIN") or default_ocr_bin() or "tesseract"
    result = [
        Check(f"rust {'.'.join(map(str, rust_min))}+", at_least(tool_output(["rustc", "--version"]), rust_min), True,
              "install Rust from https://rustup.rs, or run: rustup update"),
        Check(f"node {NODE_MIN[0]}+", at_least(tool_output(["node", "--version"]), NODE_MIN), True,
              "install Node.js LTS from https://nodejs.org"),
        Check("node_modules", (ROOT / "node_modules" / ".bin").is_dir(), True, "run: npm ci"),
        Check("python 3.13 venv", python.is_file() and at_least(tool_output([str(python), "--version"]), PYTHON_MIN),
              True, "create .venv with Python 3.13 (docs/DEPENDENCIES.md, Python section)"),
        Check("tesseract", tool_output([tesseract, "--version"]) is not None, True,
              "install Tesseract (docs/DEPENDENCIES.md), or set REDACTIFY_OCR_BIN"),
        Check("pdfium", (PDFIUM_DIR / pdfium_library(platform)).is_file(), True, "run: python tools/fetch_pdfium.py"),
    ]
    if platform == "linux":
        result.append(Check("webkit2gtk-4.1", tool_output(["pkg-config", "--exists", "webkit2gtk-4.1"]) is not None,
                            True, "install the Tauri packages listed in .github/workflows/ci.yml"))
    if platform == "darwin":
        result.append(Check("xcode tools", tool_output(["xcode-select", "-p"]) is not None, True,
                            "run: xcode-select --install"))
    result.append(Check("playwright", playwright_chromium_installed(), False,
                        "optional, for ui-e2e: npx playwright install chromium"))
    return result


def main() -> int:
    missing = 0
    for check in checks():
        status = "OK" if check.ok else ("MISSING" if check.required else "WARN")
        print(f"{check.name:<18} {status}" + ("" if check.ok else f"  -> {check.fix}"))
        missing += not check.ok and check.required
    print("RESULT: " + ("PASS" if missing == 0 else f"FAIL ({missing} missing)"))
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
