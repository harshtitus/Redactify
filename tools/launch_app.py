"""Start the built Redactify app and confirm its interface loaded.

    python tools/launch_app.py            # start it and leave it running
    python tools/launch_app.py --stop     # close a running copy first
    python tools/launch_app.py --check    # start, confirm, close (used by CI)
    python tools/launch_app.py --close    # only close running copies

A window can be open and still blank, so an open window is not the test. The
app logs "frontend ready" when the interface, after its first render, asks for
the settings: the bundle loaded, React mounted and the backend answered. This
does not prove that the window looks right.

Output goes to .launch.log and .launch.err.log in the repository root. Exit code
0 when the interface loaded (or everything closed), 1 otherwise.
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WINDOWS = sys.platform == "win32"
BINARY_NAME = "redactify.exe" if WINDOWS else "redactify"
BINARY = ROOT / "src-tauri" / "target" / "release" / BINARY_NAME
READY = "frontend ready"


def is_running() -> bool:
    if WINDOWS:
        listed = subprocess.run(
            ["tasklist", "/NH", "/FI", f"IMAGENAME eq {BINARY_NAME}"], capture_output=True, text=True, errors="replace"
        )
        return BINARY_NAME in listed.stdout.lower()
    return subprocess.run(["pgrep", "-x", BINARY_NAME], capture_output=True).returncode == 0


def close_running(wait: float = 10.0) -> bool:
    """Close every running copy: ask first, then force. True when none is left."""
    if WINDOWS:
        ask, force = ["taskkill", "/IM", BINARY_NAME], ["taskkill", "/F", "/IM", BINARY_NAME]
    else:
        ask, force = ["pkill", "-x", BINARY_NAME], ["pkill", "-9", "-x", BINARY_NAME]
    for command in (ask, force):
        if not is_running():
            return True
        subprocess.run(command, capture_output=True)
        deadline = time.monotonic() + wait / 2
        while is_running() and time.monotonic() < deadline:
            time.sleep(0.25)
    return not is_running()


def launch(command: list[str], logs: Path, wait: float, debug: bool = False) -> tuple[subprocess.Popen, str]:
    """Start the app. The outcome is "ready", "exited" or "timeout"."""
    env = dict(os.environ, RUST_LOG="debug" if debug else "warn,redactify_lib=info")
    if debug:
        env["RUST_BACKTRACE"] = "1"
    stderr_log = logs / ".launch.err.log"
    # Files, not pipes: the app outlives this script and must keep a valid stderr.
    with open(logs / ".launch.log", "wb") as out, open(stderr_log, "wb") as err:
        process = subprocess.Popen(
            command, stdin=subprocess.DEVNULL, stdout=out, stderr=err, env=env, start_new_session=True
        )
    deadline = time.monotonic() + wait
    while time.monotonic() < deadline:
        exited = process.poll() is not None
        if READY in stderr_log.read_text(encoding="utf-8", errors="replace"):
            return process, "ready"
        if exited:
            return process, "exited"
        time.sleep(0.25)
    return process, "timeout"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--binary", type=Path, default=BINARY, help="the binary to start (default: the release build)")
    parser.add_argument("--wait", type=float, default=20.0, help="seconds to wait for the interface (default: 20)")
    parser.add_argument("--debug", action="store_true", help="log at debug level, with Rust backtraces")
    parser.add_argument("--stop", action="store_true", help="close running copies before starting")
    parser.add_argument("--check", action="store_true", help="close the app again once it has been checked")
    parser.add_argument("--close", action="store_true", help="close running copies and do nothing else")
    args = parser.parse_args(argv)
    sys.stdout.reconfigure(errors="replace")

    if args.close or args.stop:
        if not close_running():
            print("FAILED: Redactify is still running; close it by hand.")
            return 1
        if args.close:
            print("closed: no Redactify is running")
            return 0
    if not args.binary.is_file():
        print(f"FAILED: no binary at {args.binary}. Build it: python tools/build_app.py --quick")
        return 1
    if is_running():
        print("FAILED: Redactify is already running. Pass --stop to close it first.")
        return 1

    process, outcome = launch([str(args.binary.resolve())], ROOT, args.wait, args.debug)
    if outcome == "ready":
        print(f"ready: the interface loaded (pid {process.pid})")
    elif outcome == "exited":
        print(f"FAILED: the app exited with code {process.returncode}")
    else:
        print(f"FAILED: the interface did not load within {args.wait:g} s (pid {process.pid})")
    if outcome != "ready":
        print((ROOT / ".launch.err.log").read_text(encoding="utf-8", errors="replace").strip())
    if args.check and process.poll() is None:
        process.kill()
        process.wait()
    return 0 if outcome == "ready" else 1


if __name__ == "__main__":
    sys.exit(main())
