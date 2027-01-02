"""Tests for tools/launch_app.py and tools/build_app.py.

Requirement: TRD §2.3 (build, continuous integration and release).

A short Python process stands in for the app, and nothing here builds, closes or
looks for a real Redactify.

Technique: state transition (ready, exited, timed out, already running) and equivalence partitioning (matching and differing versions)
Oracle: Independent - a stand-in process prints the ready line itself; version tests write their own manifests with known versions (1.2.3, 9.9.9)
"""

import importlib
import sys
from pathlib import Path

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement(["TRD 2.3"])]

ROOT = Path(__file__).resolve().parents[2]
READY = "import sys, time; print('INFO frontend ready', file=sys.stderr, flush=True); time.sleep({})"


@pytest.fixture
def tools(monkeypatch):
    """Import tools/ scripts the way `python tools/<name>.py` does."""
    monkeypatch.syspath_prepend(str(ROOT / "tools"))
    return importlib.import_module


@pytest.fixture
def launch(tools, tmp_path):
    """Launch a stand-in app, and end it after the test."""
    started = []

    def run(script, wait=10.0, **options):
        process, outcome = tools("launch_app").launch([sys.executable, "-c", script], tmp_path, wait, **options)
        started.append(process)
        return process, outcome

    yield run
    for process in started:
        process.kill()
        process.wait()


def test_the_app_is_ready_when_its_frontend_reports_in(launch):
    process, outcome = launch(READY.format(30))
    assert outcome == "ready"
    assert process.poll() is None, "the app is left running"


def test_an_app_that_exits_first_is_a_failure_and_its_stderr_is_kept(launch, tmp_path):
    process, outcome = launch("import sys; sys.exit('no display')")
    assert (outcome, process.returncode) == ("exited", 1)
    assert "no display" in (tmp_path / ".launch.err.log").read_text(encoding="utf-8")


def test_a_window_whose_frontend_never_loads_times_out(launch):
    _, outcome = launch("import time; time.sleep(30)", wait=1.0)
    assert outcome == "timeout"


@pytest.mark.parametrize("debug, level", [(False, "warn,redactify_lib=info"), (True, "debug")])
def test_the_log_level_always_includes_the_ready_line(launch, tmp_path, debug, level):
    launch("import os, time; print(os.environ['RUST_LOG'], flush=True); " + READY.format(30), debug=debug)
    assert (tmp_path / ".launch.log").read_text(encoding="utf-8").strip() == level


def test_a_running_instance_is_not_replaced_unless_asked(tools, monkeypatch, capsys):
    launch_app = tools("launch_app")
    monkeypatch.setattr(launch_app, "is_running", lambda: True)
    monkeypatch.setattr(launch_app, "launch", lambda *a, **k: pytest.fail("a second instance was started"))
    assert launch_app.main(["--binary", sys.executable]) == 1
    assert "--stop" in capsys.readouterr().out


def test_a_missing_binary_names_the_build_command(tools, tmp_path, capsys):
    assert tools("launch_app").main(["--binary", str(tmp_path / "none")]) == 1
    assert "tools/build_app.py" in capsys.readouterr().out


@pytest.mark.parametrize(
    "quick, system, bundles",
    [(False, "win32", True), (True, "win32", False), (False, "darwin", False), (False, "linux", False)],
)
def test_installers_are_built_only_on_windows(tools, quick, system, bundles):
    command = tools("build_app").tauri_command(quick, system)
    assert command[:3] == ["npx", "tauri", "build"]
    assert ("--no-bundle" not in command) == bundles


def test_build_output_is_shown_and_logged(tools, tmp_path, capsys):
    log = tmp_path / "build.log"
    script = "import sys; print('compiling', flush=True); print('bad link', file=sys.stderr); sys.exit(3)"
    assert tools("build_app").stream([sys.executable, "-c", script], log) == 3
    for text in (capsys.readouterr().out, log.read_text(encoding="utf-8")):
        assert "compiling" in text and "bad link" in text


def test_a_failed_build_never_hands_out_the_previous_binary(tools, tmp_path, monkeypatch):
    build_app = tools("build_app")
    release = tmp_path / "src-tauri" / "target" / "release"
    release.mkdir(parents=True)
    (release / "redactify.exe").write_bytes(b"previous build")
    monkeypatch.setattr(build_app, "ROOT", tmp_path)
    monkeypatch.setattr(build_app, "preflight_problem", lambda: None)
    monkeypatch.setattr(build_app, "close_running", lambda: True)
    monkeypatch.setattr(build_app, "stream", lambda *_: 1)
    assert build_app.main(["--quick"]) == 1
    assert not (tmp_path / "Redactify.exe").exists()


def _write_versions(root, package="1.2.3", tauri="1.2.3", cargo="1.2.3"):
    (root / "src-tauri").mkdir()
    (root / "package.json").write_text(f'{{"version": "{package}"}}', encoding="utf-8")
    (root / "src-tauri" / "tauri.conf.json").write_text(f'{{"version": "{tauri}"}}', encoding="utf-8")
    # A dependency's own version must not be read as the app's.
    (root / "src-tauri" / "Cargo.toml").write_text(
        f'[package]\nname = "redactify"\nversion = "{cargo}"\n[dependencies.rten]\nversion = "0.26"\n', encoding="utf-8"
    )


def test_matching_versions_are_accepted(tools, tmp_path):
    _write_versions(tmp_path)
    assert tools("build_app").version_problem(tmp_path) is None


@pytest.mark.parametrize("odd_one_out", ["package", "tauri", "cargo"])
def test_a_version_that_differs_is_named_with_its_file(tools, tmp_path, odd_one_out):
    _write_versions(tmp_path, **{odd_one_out: "9.9.9"})
    problem = tools("build_app").version_problem(tmp_path)
    file = {"package": "package.json", "tauri": "tauri.conf.json", "cargo": "Cargo.toml"}[odd_one_out]
    assert f"{file} 9.9.9" in problem and "1.2.3" in problem


def test_this_repository_has_one_version(tools):
    assert tools("build_app").version_problem(ROOT) is None


def test_a_version_mismatch_stops_the_build(tools, tmp_path, monkeypatch, capsys):
    """Also without node_modules, which the Python CI job does not install."""
    build_app = tools("build_app")
    _write_versions(tmp_path, cargo="9.9.9")
    monkeypatch.setattr(build_app, "ROOT", tmp_path)
    monkeypatch.setattr(build_app, "close_running", lambda: pytest.fail("the build went on"))
    assert build_app.main(["--quick"]) == 1
    assert "the app version differs" in capsys.readouterr().out
