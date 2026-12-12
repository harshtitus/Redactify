"""Build the Redactify app, then test it.

    python tools/build_app.py            # app, installers (Windows), cargo test, pytest
    python tools/build_app.py --quick    # app only
    python tools/build_app.py --clean    # delete the previous release build first
    python tools/build_app.py --force    # recompile the app crate even if unchanged

Wraps `npx tauri build`, because a plain `cargo build` binary needs the Vite dev
server to show anything. The build's output is also kept in .build.log. Exit
code 1 if the build or a test suite failed.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
import tomllib
from pathlib import Path

from launch_app import BINARY_NAME, WINDOWS, close_running
from verify_all import ensure_ocr_env, find_interpreter, resolve_tool_cmd, run_checks

ROOT = Path(__file__).resolve().parent.parent


def version_problem(root: Path) -> str | None:
    """Say where the app's version differs between the three files that state it."""
    tauri = root / "src-tauri"
    versions = {
        "package.json": json.loads((root / "package.json").read_text(encoding="utf-8"))["version"],
        "tauri.conf.json": json.loads((tauri / "tauri.conf.json").read_text(encoding="utf-8"))["version"],
        "Cargo.toml": tomllib.loads((tauri / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"],
    }
    if len(set(versions.values())) == 1:
        return None
    return "the app version differs: " + ", ".join(f"{file} {version}" for file, version in versions.items())


def preflight_problem() -> str | None:
    """What would make the build fail, or release the wrong version."""
    problem = version_problem(ROOT)
    if problem:
        return problem
    # Without the local CLI, npx would try to download one.
    if not (ROOT / "node_modules" / "@tauri-apps" / "cli").is_dir():
        return "the Tauri CLI is not installed. Run: npm ci"
    # Without it the app builds and runs, but PDF preview and rehydration fail.
    if not WINDOWS and not any((ROOT / "src-tauri" / "pdfium").glob("libpdfium.*")):
        return "the PDFium library is missing. Run: python tools/fetch_pdfium.py"
    return None


def tauri_command(quick: bool, system: str) -> list[str]:
    """Only Windows installers are configured, so other systems build the app alone."""
    return ["npx", "tauri", "build"] + (["--no-bundle"] if quick or system != "win32" else [])


def stream(command: list[str], log: Path) -> int:
    """Run the command, showing its output as it arrives and keeping a copy."""
    with open(log, "w", encoding="utf-8") as copy, subprocess.Popen(
        command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace"
    ) as process:
        for line in process.stdout:
            print(line, end="", flush=True)
            copy.write(line)
    return process.returncode


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--quick", action="store_true", help="build the app only: no installers, no tests")
    parser.add_argument("--clean", action="store_true", help="delete src-tauri/target/release first")
    parser.add_argument("--force", action="store_true", help="recompile the app crate even if it looks unchanged")
    args = parser.parse_args(argv)
    sys.stdout.reconfigure(errors="replace")

    problem = preflight_problem()
    # A running copy locks the output file, which the linker reports as "access denied".
    if problem is None and not close_running():
        problem = "Redactify is still running; close it by hand."
    if problem:
        print(f"FAILED: {problem}")
        return 1

    release = ROOT / "src-tauri" / "target" / "release"
    if args.clean and release.exists():
        shutil.rmtree(release)
    if args.force:
        os.utime(ROOT / "src-tauri" / "src" / "lib.rs")

    command = tauri_command(args.quick, sys.platform)
    if "--no-bundle" not in command:
        print(
            "NOTE: building the installers may download WebView2 (about 300 MB) with no progress shown. If that times "
            'out the build fails with "timeout: global": run it again, or use --quick to skip the installers.'
        )
    started = time.time()
    code = stream(resolve_tool_cmd(command) or command, ROOT / ".build.log")
    binary = release / BINARY_NAME
    if code != 0 or not binary.is_file():
        print(f"FAILED: the build ended with exit code {code}; see .build.log")
        return 1

    if not args.quick:
        os.chdir(ROOT)
        ensure_ocr_env()
        if not run_checks([
            ("cargo-test", ["cargo", "test", "--manifest-path", "src-tauri/Cargo.toml"], True),
            ("pytest", [str(find_interpreter(ROOT)), "-m", "pytest", "-q"], True),
        ]):
            print("FAILED: the app was built, but a test suite failed")
            return 1

    if WINDOWS:
        shutil.copy2(binary, ROOT / "Redactify.exe")
    print(f"built:     {binary} ({binary.stat().st_size / 1e6:.1f} MB)")
    for installer in sorted((release / "bundle").glob("*/Redactify_*")):
        # The folder also keeps the installers of earlier versions.
        if installer.stat().st_mtime >= started:
            print(f"installer: {installer}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
