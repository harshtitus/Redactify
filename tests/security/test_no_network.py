"""No-network guarantee (TRD 1.4 section 54.6, requirement: "no network call; a test asserts it").

Requirement: NETWORK_ISOLATION / TRD 1.4 section 54.6 / PRD SEC-030
Technique: fault injection (socket guard), static dependency analysis, source review
Oracle: Independent - the socket guard records every attempt at the OS-API boundary;
        the dependency graph comes from ``cargo metadata`` (Cargo's own resolver);
        the source scan reads files directly. None of them uses Redactify's code to
        judge Redactify.
Synthetic data: SYNTHETIC_SECRET_ALPHA, synthetic@example.invalid

Three layers, because no single one covers both engines:

1. The Python reference engine, at runtime: every socket entry point is replaced
   by a guard that records the attempt and raises. Real redactions must SUCCEED
   with zero recorded attempts. Nothing is swallowed: an exception fails the test.
2. The shipped Rust app, statically: the dependency graph Cargo resolves for the
   Windows target must reach no network-client crate (HTTP, WebSocket, TLS, or a
   Tauri network plugin), and the app's own Rust source must open no socket.
3. The frontend: the shipped content-security policy allows no remote
   connection, and the frontend source makes no network call.

Limit, stated rather than hidden: Tauri's async runtime (tokio, mio, socket2) is
in the Rust graph and CAN open sockets; it is used for the app's own event loop.
Layer 2 therefore proves there is no network CLIENT and no socket use in
Redactify's code, not that the runtime is incapable of one. A runtime capture on
a clean machine (not done yet, see docs/BUILD_HASHES.md) is the complementary
check for the built app.
"""

from __future__ import annotations

import json
import re
import shutil
import socket
import subprocess
from pathlib import Path
from typing import Callable, List

import pytest

pytestmark = pytest.mark.security

REPO_ROOT = Path(__file__).resolve().parents[2]
SYNTHETIC_SECRET = "SYNTHETIC_SECRET_ALPHA"
SYNTHETIC_EMAIL = "synthetic@example.invalid"

# Crates that implement a network CLIENT or a Tauri network capability. Any of
# them reachable in the shipped graph means the app could talk to a network.
NETWORK_CLIENT_CRATES = frozenset({
    "reqwest", "hyper", "hyper-util", "ureq", "curl", "curl-sys", "isahc", "surf",
    "attohttpc", "h2", "h3", "quinn", "tungstenite", "tokio-tungstenite",
    "async-tungstenite", "native-tls", "rustls", "websocket",
    "tauri-plugin-http", "tauri-plugin-updater", "tauri-plugin-websocket",
    "tauri-plugin-upload",
})


class SocketGuard:
    """Replaces every socket entry point; records and refuses each attempt."""

    def __init__(self, monkeypatch: pytest.MonkeyPatch) -> None:
        self.attempts: List[str] = []

        def refuse(name: str) -> Callable[..., object]:
            def _refused(*args: object, **kwargs: object) -> object:
                self.attempts.append(f"{name}{args!r}")
                raise OSError(f"network access is forbidden in this test ({name})")
            return _refused

        monkeypatch.setattr(socket.socket, "connect", refuse("socket.connect"))
        monkeypatch.setattr(socket.socket, "connect_ex", refuse("socket.connect_ex"))
        monkeypatch.setattr(socket.socket, "sendto", refuse("socket.sendto"))
        monkeypatch.setattr(socket, "create_connection", refuse("create_connection"))
        monkeypatch.setattr(socket, "getaddrinfo", refuse("getaddrinfo"))
        monkeypatch.setattr(socket, "gethostbyname", refuse("gethostbyname"))


def _library_engine(redaction_engine):
    """The in-process engine. The CLI backend runs in a subprocess, which an
    in-process guard cannot see, so it is refused rather than silently passed."""
    if redaction_engine.backend != "library":
        pytest.fail(
            "test_no_network needs the in-process library backend; the CLI backend "
            f"({redaction_engine.backend!r}) runs in a subprocess the socket guard "
            "cannot observe."
        )
    return redaction_engine


@pytest.mark.requirement("NETWORK_ISOLATION")
def test_the_socket_guard_detects_an_attempt(monkeypatch):
    """REQ: NETWORK_ISOLATION. Technique: fault injection (meaningful failure).
    Oracle: the guard's own record.

    Proves the guard is not vacuous: a deliberate connection is recorded and
    refused, so a clean run below means no attempt happened.
    """
    guard = SocketGuard(monkeypatch)
    with pytest.raises(OSError):
        socket.create_connection(("192.0.2.1", 80), timeout=0.01)
    assert len(guard.attempts) == 1
    assert guard.attempts[0].startswith("create_connection")


@pytest.mark.requirement("NETWORK_ISOLATION")
def test_python_engine_redacts_with_no_network_attempt(redaction_engine, tmp_path, monkeypatch):
    """REQ: NETWORK_ISOLATION / TRD 1.4 section 54.6. Technique: fault injection.
    Oracle: Independent - socket guard at the OS-API boundary.

    A text job and a DOCX job (with recovery, so the crypto path runs too) both
    complete successfully while every socket entry point refuses.
    """
    engine = _library_engine(redaction_engine)
    engine.add_rule({"id": "nn-1", "pattern": SYNTHETIC_SECRET, "match_type": "literal"})
    engine.add_rule({"id": "nn-2", "pattern": SYNTHETIC_EMAIL, "match_type": "literal"})

    text_in = tmp_path / "in.txt"
    text_in.write_text(f"Value {SYNTHETIC_SECRET} and contact {SYNTHETIC_EMAIL}.", encoding="utf-8")
    docx_fixture = REPO_ROOT / "tests" / "fixtures" / "office" / "basic.docx"
    assert docx_fixture.is_file(), f"fixture missing: {docx_fixture}"
    docx_in = tmp_path / "basic.docx"
    shutil.copyfile(docx_fixture, docx_in)

    guard = SocketGuard(monkeypatch)
    text_result = engine.redact(text_in, tmp_path / "out.txt")
    docx_result = engine.redact(
        docx_in, tmp_path / "out.docx", create_recovery=True, password="correct-horse-battery"
    )

    assert text_result.success, f"text job failed: {getattr(text_result, 'error', None)}"
    assert docx_result.success, f"docx job failed: {getattr(docx_result, 'error', None)}"
    out_text = (tmp_path / "out.txt").read_text(encoding="utf-8")
    assert SYNTHETIC_SECRET not in out_text, "the job did not actually redact"
    assert guard.attempts == [], f"network attempt(s) during redaction: {guard.attempts}"


def _cargo_metadata() -> dict:
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is required to resolve the shipped dependency graph")
    proc = subprocess.run(
        [cargo, "metadata", "--manifest-path", str(REPO_ROOT / "src-tauri" / "Cargo.toml"),
         "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc", "--offline"],
        capture_output=True,
        timeout=300,
    )
    assert proc.returncode == 0, proc.stderr.decode("utf-8", "replace")[-800:]
    return json.loads(proc.stdout.decode("utf-8"))


@pytest.mark.requirement("NETWORK_ISOLATION")
def test_shipped_rust_graph_has_no_network_client():
    """REQ: NETWORK_ISOLATION / TRD 1.4 section 54.6. Technique: static dependency analysis.
    Oracle: Independent - Cargo's own resolver (``cargo metadata``) for the
    Windows target, walking normal (non-dev, non-build) edges from the app crate.
    """
    meta = _cargo_metadata()
    names = {pkg["id"]: pkg["name"] for pkg in meta["packages"]}
    nodes = {node["id"]: node for node in meta["resolve"]["nodes"]}
    reachable, stack = set(), [meta["resolve"]["root"]]
    while stack:
        node_id = stack.pop()
        if node_id in reachable:
            continue
        reachable.add(node_id)
        for dep in nodes[node_id]["deps"]:
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    crates = {names[node_id] for node_id in reachable}
    assert len(crates) > 50, f"implausibly small graph ({len(crates)} crates): resolution failed"
    found = sorted(crates & NETWORK_CLIENT_CRATES)
    assert not found, f"network-client crate(s) in the shipped Windows build: {found}"


# Socket and network APIs that Redactify's own Rust code must never use.
RUST_NETWORK_USE = re.compile(
    r"\bstd::net::|\bTcpStream\b|\bTcpListener\b|\bUdpSocket\b|\btokio::net\b|\bsocket2::|\breqwest::|\bhyper::"
)


@pytest.mark.requirement("NETWORK_ISOLATION")
def test_app_rust_source_opens_no_socket():
    """REQ: NETWORK_ISOLATION. Technique: source review.
    Oracle: Independent - direct regex scan of src-tauri/src, comments excluded.
    """
    hits: List[str] = []
    files = sorted((REPO_ROOT / "src-tauri" / "src").rglob("*.rs"))
    assert files, "no Rust source found"
    for path in files:
        for number, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            code = line.split("//", 1)[0]
            if RUST_NETWORK_USE.search(code):
                hits.append(f"{path.relative_to(REPO_ROOT).as_posix()}:{number}: {line.strip()[:120]}")
    assert not hits, "socket or network API used in app source:\n" + "\n".join(hits)


# Network calls a browser frontend could make.
FRONTEND_NETWORK_USE = re.compile(
    r"\bfetch\s*\(|\bXMLHttpRequest\b|\bnew\s+WebSocket\b|\bEventSource\b|\bsendBeacon\b|\bimportScripts\s*\("
)


@pytest.mark.requirement("NETWORK_ISOLATION")
def test_frontend_makes_no_network_call():
    """REQ: NETWORK_ISOLATION. Technique: source review.
    Oracle: Independent - direct regex scan of src/, test files excluded.
    """
    hits: List[str] = []
    files = [
        path for path in sorted((REPO_ROOT / "src").rglob("*"))
        if path.suffix in {".ts", ".tsx", ".js", ".jsx"}
        and ".test." not in path.name
        and "tests" not in path.relative_to(REPO_ROOT / "src").parts
    ]
    assert files, "no frontend source found"
    for path in files:
        for number, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            code = line.split("//", 1)[0]
            if FRONTEND_NETWORK_USE.search(code):
                hits.append(f"{path.relative_to(REPO_ROOT).as_posix()}:{number}: {line.strip()[:120]}")
    assert not hits, "network call in frontend source:\n" + "\n".join(hits)


@pytest.mark.requirement("NETWORK_ISOLATION")
def test_shipped_csp_allows_no_remote_connection():
    """REQ: NETWORK_ISOLATION. Technique: static configuration review.
    Oracle: Independent - parses the shipped tauri.conf.json directly.

    ``connect-src`` may name only the app itself and Tauri's IPC endpoints; no
    other host, scheme or wildcard.
    """
    config = json.loads((REPO_ROOT / "src-tauri" / "tauri.conf.json").read_text(encoding="utf-8"))
    csp = config["app"]["security"]["csp"]
    directives = {
        part.strip().split()[0]: part.strip().split()[1:]
        for part in csp.split(";") if part.strip()
    }
    assert "connect-src" in directives, f"no connect-src in the shipped CSP: {csp}"
    allowed = {"'self'", "ipc:", "http://ipc.localhost"}
    extra = [source for source in directives["connect-src"] if source not in allowed]
    assert not extra, f"connect-src allows remote sources: {extra}"
    assert directives.get("default-src") == ["'self'"], f"default-src is not 'self': {csp}"
