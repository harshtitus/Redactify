"""Tests for tools/verify_offline.py and tools/verify_release.py.

Each offline check runs on a small fake repository that passes, then on the same
repository with one thing wrong. The release test inspects the commands; it
never runs the suites.
"""

import importlib
import json
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture
def tools(monkeypatch):
    """Import tools/ scripts the way `python tools/<name>.py` does."""
    monkeypatch.syspath_prepend(str(ROOT / "tools"))
    return importlib.import_module


@pytest.fixture
def repo(tmp_path):
    (tmp_path / "dist").mkdir()
    (tmp_path / "dist" / "index.js").write_text('"https://reactjs.org/docs/error-decoder.html"', encoding="utf-8")
    tauri = tmp_path / "src-tauri"
    (tauri / "capabilities").mkdir(parents=True)
    (tauri / "capabilities" / "default.json").write_text('{"permissions": ["core:default"]}', encoding="utf-8")
    (tauri / "Cargo.toml").write_text('# no reqwest here\n[dependencies]\nserde = "1"\n', encoding="utf-8")
    (tmp_path / "requirements.txt").write_text("pypdf>=4.0.0\n", encoding="utf-8")
    _write_security(tmp_path, csp="default-src 'self'; connect-src 'self' ipc: http://ipc.localhost")
    return tmp_path


def _write_security(repo, **security):
    conf = {"app": {"security": security}}
    (repo / "src-tauri" / "tauri.conf.json").write_text(json.dumps(conf), encoding="utf-8")


def _problems(tools, repo):
    results = tools("verify_offline").run(repo)
    assert len(results) == 5, "every check reports, pass or fail"
    return {name: problems for name, problems in results.items() if problems}


def test_a_clean_repository_passes_every_check(tools, repo):
    assert _problems(tools, repo) == {}


def test_this_repository_passes_every_source_check(tools):
    problems = _problems(tools, ROOT)
    # dist/ is a build output, so a fresh clone has none.
    assert set(problems) <= {"dist-built"}


def test_a_missing_bundle_is_reported(tools, repo):
    (repo / "dist" / "index.js").unlink()
    (repo / "dist").rmdir()
    assert set(_problems(tools, repo)) == {"dist-built"}


def test_a_remote_url_in_the_bundle_is_reported_with_its_file(tools, repo):
    (repo / "dist" / "extra.css").write_text("@import url(https://cdn.example.com/x.css)", encoding="utf-8")
    problems = _problems(tools, repo)
    assert set(problems) == {"no-remote-urls"}
    assert "extra.css" in problems["no-remote-urls"][0]


def test_the_word_viewer_constants_pass_and_their_hosts_stay_narrow(tools, repo):
    # D-151: names of Word's XML formats and library comment links in
    # docx-preview and jszip, never requested.
    (repo / "dist" / "word.js").write_text(
        '"http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
        ' "http://schemas.microsoft.com/office/2007/relationships/stylesWithEffects"'
        ' "http://docx/" "http://stuartk.com/jszip"'
        ' "https://github.com/VolodymyrBaydalka/docxjs" "https://github.com/nodeca/pako/blob/main/LICENSE"'
        ' "https://raw.github.com/Stuk/jszip/main/LICENSE.markdown"'
        ' "https://stuk.github.io/jszip/documentation/howto/read_zip.html"',
        encoding="utf-8",
    )
    assert _problems(tools, repo) == {}
    # The same hosts with any other path are still reported.
    for other in ["https://github.com/someone/else", "http://schemas.microsoft.com.evil.example/x"]:
        (repo / "dist" / "word.js").write_text(f'"{other}"', encoding="utf-8")
        assert set(_problems(tools, repo)) == {"no-remote-urls"}, other


@pytest.mark.parametrize(
    "security",
    [
        {"csp": "default-src 'self'; connect-src 'self' https://api.example.com"},
        {"csp": "default-src *; connect-src 'self'"},
        {"csp": "default-src 'self'"},
        {"csp": "default-src 'self'; connect-src 'self'", "dangerousDisableAssetCspModification": True},
    ],
    ids=["remote-origin", "open-default", "no-connect-src", "csp-modification-disabled"],
)
def test_a_weakened_csp_is_reported(tools, repo, security):
    _write_security(repo, **security)
    assert set(_problems(tools, repo)) == {"csp"}


@pytest.mark.parametrize(
    "manifest",
    [
        '[dependencies]\nreqwest = "0.12"\n',
        '[dependencies]\nweb = { package = "ureq", version = "3" }\n',
        '[target."cfg(unix)".dependencies]\ncurl = "0.4"\n',
        '[dependencies.hyper]\nversion = "1"\n',
    ],
    ids=["direct", "renamed", "per-platform", "own-table"],
)
def test_a_rust_http_client_is_reported(tools, repo, manifest):
    (repo / "src-tauri" / "Cargo.toml").write_text(manifest, encoding="utf-8")
    assert set(_problems(tools, repo)) == {"no-http-client"}


def test_a_python_http_client_is_reported(tools, repo):
    (repo / "requirements.txt").write_text("pypdf\nrequests>=2\n", encoding="utf-8")
    assert set(_problems(tools, repo)) == {"no-http-client"}


def test_a_network_permission_is_reported(tools, repo):
    (repo / "src-tauri" / "capabilities" / "extra.json").write_text('{"permissions": ["http:default"]}', encoding="utf-8")
    assert set(_problems(tools, repo)) == {"capabilities"}


def test_release_commands_give_cargo_the_manifest_before_the_separator(tools):
    """After `--`, cargo hands the manifest path to rustc or rustfmt and fails."""
    commands = {name: cmd for name, cmd, _ in tools("verify_release").checks("python")}
    cargo = [cmd for cmd in commands.values() if cmd[0] == "cargo"]
    assert len(cargo) == 4
    for cmd in cargo:
        before = cmd[: cmd.index("--")] if "--" in cmd else cmd
        assert "--manifest-path" in before, cmd
    assert commands["rust-e2e-probes"][-2:] == ["--", "--ignored"]
    assert commands["offline-review"] == ["python", "tools/verify_offline.py"]
