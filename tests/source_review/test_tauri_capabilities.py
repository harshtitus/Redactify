"""
Source-review tests for the Tauri capability configuration.

Covers the ASSESSMENT_ONLY requirement 107 (Tauri Capability Assessment) and
supports 103-106 (Tauri IPC security).

Requirement 107 asks the reviewer to inspect the Tauri configuration, verify
least privilege, and report on:

- Filesystem permissions
- Shell permissions
- Dialog permissions
- Network permissions
- Process permissions
- Window permissions

with the rule that unnecessary privileged permissions SHALL be reported.


Why this is a source review, not a behavioural test
---------------------------------------------------
Capability grants are declarative. Whether the application *exercises* a
permission cannot be determined by running it; it is determined by reading
``tauri.conf.json`` and the ``capabilities/`` directory. The tests below
therefore parse the real configuration files resolved via the ``source_root``
fixture.


Absence is not a pass
---------------------
If there is no Tauri configuration in the tree, these tests fail with a
``SourceUnavailable`` diagnostic stating NOT_APPLICABLE. They never report a
vacuous pass, because "we found no capability file" is indistinguishable from
"we failed to look" unless it is stated explicitly.


A high-privilege grant is not automatically a defect
----------------------------------------------------
Requirement 107 says unnecessary permissions SHALL be *reported*. A redaction
tool legitimately needs filesystem read/write for the documents the user picks,
and dialog access for the file picker. The tests below therefore distinguish:

- Deny-list grants (``shell:*``, ``process:allow-*``, ``http:*``, arbitrary
  ``fs`` scope, and updater/network grants) which fail hard, because no local
  redaction workflow needs them;
- Broad-but-plausible grants which are enumerated for manual review.

Oracle: Independent - verifies via static source analysis of Tauri configuration
Technique: requirements_based_testing
"""

import json
import re
import tomllib
from pathlib import Path
from typing import Any, Callable, Dict, List, Optional

import pytest

from tests.conftest import SourceUnavailable

# Technique: requirements_based_testing

pytestmark = [pytest.mark.source_review]



# =============================================================================
# Permission taxonomy
# =============================================================================

PERMISSION_CATEGORIES: Dict[str, tuple[str, ...]] = {
    "filesystem": ("fs:", "asset:", "path:"),
    "shell": ("shell:",),
    "dialog": ("dialog:",),
    "network": ("http:", "net:", "network:", "websocket:", "upload:", "updater:"),
    "process": ("process:",),
    "window": ("window:", "webview:", "webviewWindow:"),
    "core": ("core:",),
    "event": ("event:", "core:event:"),
    "app": ("app:", "core:app:"),
    "menu": ("menu:",),
    "tray": ("tray:",),
}

REQUIRED_PERMISSION_CATEGORIES = (
    "filesystem",
    "shell",
    "dialog",
    "network",
    "process",
    "window",
    "core",
)

# Grants that must not appear at all for a local, offline document redactor.
FORBIDDEN_PERMISSION_PATTERNS = (
    r"^shell:",
    r"^process:allow-",
    r"^http:",
    r"^websocket:",
    r"^upload:",
    r"^updater:",
)

# Filesystem grants that are potentially broader than a document redactor needs.
# These are reported for manual review rather than automatically failed, because
# a narrowly scoped read/write permission may still be appropriate.
BROAD_FILESYSTEM_PATTERNS = (
    r"^fs:default$",
    r"^fs:scope-\*\*$",
    r"^fs:allow-(?:read|write|copy|remove|rename|mkdir|exists|metadata|readdir)",
)

# Exact scope patterns that grant access to an entire filesystem or home tree.
UNBOUNDED_SCOPE_PATTERNS = (
    r"^\*\*$",
    r"^/\*\*$",
    r"^\*\*/\*$",
    r"^/$",
    r"^\$HOME/\*\*$",
    r"^\$HOME/\*\*/\*$",
    r"^C:\\\*\*$",
    r"^[A-Z]:\\\\\*\*$",  # Any Windows drive letter: C:\**, D:\**, etc.
)

# Window/webview target patterns that apply to every window or webview.
WILDCARD_TARGETS = {"*", "**"}




# =============================================================================
# Discovery helpers
# =============================================================================

def _is_excluded_path(path: Path) -> bool:
    excluded = {".git", ".worktrees", "node_modules", "target", "venv"}
    excluded_prefixes = {".venv"}
    return any(part in excluded for part in path.parts) or any(
        part.startswith(prefix) for prefix in excluded_prefixes for part in path.parts
    )


def _tauri_config_paths(source_root: Path) -> List[Path]:
    """Locate every Tauri configuration file in the source tree."""
    if not source_root.exists():
        return []

    patterns = (
        "tauri.conf.json",
        "tauri.conf.json5",
        "tauri.*.conf.json",
        "tauri.*.conf.json5",
        "Tauri.toml",
        "Tauri.*.toml",
    )

    found: set[Path] = set()
    for pattern in patterns:
        for path in source_root.rglob(pattern):
            if not _is_excluded_path(path):
                found.add(path)

    return sorted(found)


def _capability_paths(source_root: Path) -> List[Path]:
    """Locate capability JSON or TOML files, excluding generated schema files."""
    if not source_root.exists():
        return []

    found: set[Path] = set()
    for pattern in ("*.json", "*.json5", "*.toml"):
        for path in source_root.rglob(pattern):
            if _is_excluded_path(path):
                continue

            is_capability_location = "capabilities" in path.parts
            is_capability_named = "capability" in path.name.lower()
            is_schema = "schema" in path.name.lower()

            if not (is_capability_location or is_capability_named):
                continue
            if is_schema:
                continue

            found.add(path)

    return sorted(found)


def _load_structured_file(path: Path) -> Optional[Any]:
    """Load a JSON, JSON5, or TOML file.

    JSON5 is parsed as JSON when possible. A dedicated JSON5 parser can be
    substituted if the project uses JSON5-specific syntax.
    """
    try:
        suffix = path.suffix.lower()

        if suffix == ".toml":
            with path.open("rb") as file_handle:
                return tomllib.load(file_handle)

        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, tomllib.TOMLDecodeError):
        return None


def _categorise(permission: str) -> str:
    for category, prefixes in PERMISSION_CATEGORIES.items():
        if permission.startswith(prefixes):
            return category
    return "other"


def _capability_name(capability: Dict[str, Any]) -> str:
    return str(
        capability.get("identifier")
        or capability.get("name")
        or "<unnamed>"
    )


def _collect_entitlements(capability: Dict[str, Any]) -> List[str]:
    """Extract every permission identifier from a capability.

    Tauri supports both forms:

    - "fs:allow-read-file" (bare string)
    - {"identifier": "fs:allow-write-text-file", "allow": [...]} (object form)

    See: https://v2.tauri.app/reference/acl/capability/
    """
    entitlements: List[str] = []

    def walk(node: Any) -> None:
        if isinstance(node, dict):
            identifier = node.get("identifier")
            if isinstance(identifier, str):
                entitlements.append(identifier)

            for value in node.values():
                walk(value)

        elif isinstance(node, list):
            for item in node:
                if isinstance(item, str):
                    # Bare string permission (e.g., "core:default", "dialog:allow-open")
                    entitlements.append(item)
                else:
                    walk(item)

    walk(capability.get("permissions", []))
    return entitlements


def _collect_filesystem_scopes(capability: Dict[str, Any]) -> List[str]:
    """Extract scope paths only from filesystem permission entries.

    This avoids treating shell command arguments, HTTP URL scopes, or denial
    rules for unrelated permissions as filesystem scopes.
    """
    scopes: List[str] = []

    def walk(node: Any, current_permission: Optional[str] = None) -> None:
        if isinstance(node, dict):
            identifier = node.get("identifier")
            if isinstance(identifier, str):
                current_permission = identifier

            if current_permission and current_permission.startswith("fs:"):
                for key in ("scope", "allow", "deny"):
                    value = node.get(key)

                    if isinstance(value, str):
                        scopes.append(value)

                    elif isinstance(value, list):
                        for item in value:
                            if isinstance(item, dict):
                                path = item.get("path")
                                if isinstance(path, str):
                                    scopes.append(path)
                            elif isinstance(item, str):
                                scopes.append(item)

            for value in node.values():
                walk(value, current_permission)

        elif isinstance(node, list):
            for item in node:
                walk(item, current_permission)

    walk(capability.get("permissions", []))
    return scopes


def _all_entitlements(
    capabilities: List[Dict[str, Any]],
    entitlements_of: Callable[[Dict[str, Any]], List[str]],
) -> List[str]:
    entitlements: List[str] = []
    for capability in capabilities:
        entitlements.extend(entitlements_of(capability))
    return entitlements


# =============================================================================
# Fixtures
# =============================================================================

@pytest.fixture(scope="module")
def tauri_configs(source_root) -> List[Path]:
    """Return every Tauri configuration path, or fail if the tree has none."""
    paths = _tauri_config_paths(source_root)

    if not paths:
        raise SourceUnavailable(
            f"NOT_APPLICABLE / BLOCKED: no Tauri configuration file found under "
            f"{source_root}. Requirement 107 cannot be assessed against the "
            f"current tree; this is not a pass. Point --source-root at the "
            f"application source."
        )

    return paths


@pytest.fixture(scope="module")
def capability_files(source_root) -> List[Path]:
    """Return every capability file path, or fail if the tree has none."""
    paths = _capability_paths(source_root)

    if not paths:
        raise SourceUnavailable(
            f"NOT_APPLICABLE / BLOCKED: no capability file found under "
            f"{source_root}. Without a capability definition the permission "
            f"grant is undefined, which is itself a finding. This is not a "
            f"pass."
        )

    return paths


@pytest.fixture(scope="module")
def capabilities(capability_files) -> List[Dict[str, Any]]:
    """Parse every capability file into a dictionary."""
    parsed: List[Dict[str, Any]] = []

    for path in capability_files:
        data = _load_structured_file(path)

        if isinstance(data, dict):
            parsed.append(data)

        elif isinstance(data, list):
            parsed.extend(item for item in data if isinstance(item, dict))

    if not parsed:
        raise SourceUnavailable(
            "Capability files were located but none contained parseable JSON "
            "or TOML objects. The permission grant cannot be assessed."
        )

    return parsed


@pytest.fixture(scope="module")
def entitlements_of() -> Callable[[Dict[str, Any]], List[str]]:
    """Return a callable that extracts permission identifiers from a capability."""

    def extract(capability: Dict[str, Any]) -> List[str]:
        return _collect_entitlements(capability)

    return extract


@pytest.fixture(scope="module")
def entitlements(
    capabilities: List[Dict[str, Any]],
    entitlements_of: Callable[[Dict[str, Any]], List[str]],
) -> List[str]:
    """Return every entitlement identifier granted across all capabilities."""
    return _all_entitlements(capabilities, entitlements_of)


@pytest.fixture(scope="module")
def scopes(capabilities: List[Dict[str, Any]]) -> List[str]:
    """Return every filesystem scope string declared across all capabilities."""
    filesystem_scopes: List[str] = []

    for capability in capabilities:
        filesystem_scopes.extend(_collect_filesystem_scopes(capability))

    return filesystem_scopes


# =============================================================================
# 107 - Configuration presence and integrity
# =============================================================================

@pytest.mark.requirement("TAURI_CAPABILITY")
@pytest.mark.critical
def test_tauri_capability_config_is_parseable(
    tauri_configs: List[Path],
    capability_files: List[Path],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - The configuration must be inspectable.

    A malformed capability file means the effective permission grant is
    unknown, which is worse than a known-broad grant.
    """
    broken = [
        path
        for path in [*tauri_configs, *capability_files]
        if _load_structured_file(path) is None
    ]

    assert not broken, (
        "Configuration file(s) could not be parsed as JSON, JSON5, or TOML, "
        "so the effective permission grant is undefined:\n"
        + "\n".join(f"  {path.as_posix()}" for path in broken)
    )


@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_every_capability_declares_a_permission_set(
    capabilities: List[Dict[str, Any]],
    capability_files: List[Path],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Each capability must declare its permissions
    explicitly.

    An omitted ``permissions`` key leaves the grant implicit and unreviewable.
    """
    undeclared = [
        _capability_name(capability)
        for capability in capabilities
        if "permissions" not in capability
    ]

    assert not undeclared, (
        f"Capability file(s) declare no 'permissions' key, so their grant "
        f"cannot be reviewed: {undeclared}"
    )


@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_default_capability_is_not_over_broad(
    capabilities: List[Dict[str, Any]],
    entitlements: List[str],
    capability_files: List[Path],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Verify least privilege.

    Each capability must be scoped to specific windows or webviews. A wildcard
    target such as ``*`` or ``**`` is explicitly broad and must be reported.
    """
    unscoped: List[str] = []
    wildcard_scoped: List[str] = []

    for capability in capabilities:
        name = _capability_name(capability)

        windows = capability.get("windows") or []
        webviews = capability.get("webviews") or []

        if not isinstance(windows, list):
            windows = []
        if not isinstance(webviews, list):
            webviews = []

        targets = [str(target) for target in [*windows, *webviews]]

        if not targets:
            unscoped.append(name)

        if any(target.strip() in WILDCARD_TARGETS for target in targets):
            wildcard_scoped.append(name)

    assert not unscoped, (
        "Capability file(s) do not restrict their grant to named windows or "
        "webviews, so they may apply application-wide:\n"
        + "\n".join(f"  {name}" for name in unscoped)
    )

    assert not wildcard_scoped, (
        "Capability file(s) use wildcard window/webview targets, which grants "
        "the capability to every matching target:\n"
        + "\n".join(f"  {name}" for name in wildcard_scoped)
    )


# =============================================================================
# 107 - Forbidden privileged grants
# =============================================================================

@pytest.mark.requirement("TAURI_CAPABILITY")
@pytest.mark.critical
def test_tauri_capability_no_shell_or_process_execution(
    entitlements: List[str],
    capability_files: List[Path],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Shell and process execution permissions SHALL
    be reported, and here they fail.

    A local, offline document redactor has no workflow that requires spawning
    processes or executing shell commands.
    """
    offending = [
        entitlement
        for entitlement in entitlements
        if any(
            re.match(pattern, entitlement)
            for pattern in FORBIDDEN_PERMISSION_PATTERNS
        )
    ]

    assert not offending, (
        f"Unnecessary privileged permission(s) granted: "
        f"{sorted(set(offending))}. A local redaction tool does not need "
        f"shell, process-spawn, updater, or outbound-network capability. "
        f"Remove them from the capability files."
    )


@pytest.mark.requirement("TAURI_CAPABILITY")
@pytest.mark.critical
def test_tauri_capability_no_network_permissions(
    entitlements: List[str],
    capability_files: List[Path],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Network permissions must not be granted.

    Requirement 100 (Network Isolation) states the application must work
    offline. Granting HTTP, websocket, upload, or updater capability
    contradicts that requirement.
    """
    network = sorted(
        {
            entitlement
            for entitlement in entitlements
            if _categorise(entitlement) == "network"
        }
    )

    assert not network, (
        f"Network permission(s) granted: {network}. This contradicts the "
        f"network-isolation requirement; a redaction tool must operate "
        f"entirely offline."
    )


@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_no_unbounded_filesystem_scope(
    scopes: List[str],
    capability_files: List[Path],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Filesystem scope must not cover the whole disk.

    An unbounded ``fs`` scope lets the application read or write files far
    beyond the documents explicitly selected by the user.
    """
    unbounded = [
        scope
        for scope in scopes
        if any(
            re.fullmatch(pattern, scope)
            for pattern in UNBOUNDED_SCOPE_PATTERNS
        )
    ]

    assert not unbounded, (
        f"Unbounded filesystem scope(s) declared: {sorted(set(unbounded))}. "
        f"Scope should be limited to the paths the user explicitly selects."
    )


# =============================================================================
# 107 - Reported permission surface
# =============================================================================

@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_filesystem_grants_are_enumerated(
    entitlements: List[str],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Report Filesystem permissions.

    Broad filesystem grants are plausible for this application, so they are
    enumerated for review rather than silently skipped.
    """
    filesystem_grants = sorted(
        {
            entitlement
            for entitlement in entitlements
            if _categorise(entitlement) == "filesystem"
        }
    )

    broad = [
        entitlement
        for entitlement in filesystem_grants
        if any(
            re.match(pattern, entitlement)
            for pattern in BROAD_FILESYSTEM_PATTERNS
        )
    ]

    assert isinstance(filesystem_grants, list)

    if broad:
        pytest.fail(
            f"ASSESSMENT_ONLY: {len(broad)} broad filesystem grant(s) require "
            f"manual review to confirm the scope is minimal:\n"
            + "\n".join(f"  {grant}" for grant in broad)
        )


@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_dialog_and_window_grants_are_reported(
    entitlements: List[str],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Report Dialog and Window permissions.

    Dialog access is expected for the file picker. It is reported so the
    assessment can confirm the grant is limited to opening and saving files.
    """
    dialog = sorted(
        {
            entitlement
            for entitlement in entitlements
            if _categorise(entitlement) == "dialog"
        }
    )

    window = sorted(
        {
            entitlement
            for entitlement in entitlements
            if _categorise(entitlement) == "window"
        }
    )

    assert isinstance(dialog, list)
    assert isinstance(window, list)

    if not dialog:
        pytest.fail(
            "ASSESSMENT_ONLY: no dialog permission is granted. A desktop "
            "redaction tool normally needs one for the file picker; confirm "
            "the file-selection path works without it."
        )


@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_permission_surface_summary(
    entitlements: List[str],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Produce the per-category permission summary.

    Requirement 107 asks for a report across all six named categories. This
    test always emits that summary so it lands in the assessment output.
    """
    by_category: Dict[str, List[str]] = {}

    for entitlement in entitlements:
        by_category.setdefault(_categorise(entitlement), []).append(entitlement)

    summary = "\n".join(
        f"  {category}: {len(set(by_category.get(category, [])))} grant(s)"
        for category in REQUIRED_PERMISSION_CATEGORIES
    )

    uncategorised = by_category.get("other", [])

    assert entitlements, "No entitlements were collected; the review is vacuous."

    if uncategorised:
        pytest.fail(
            f"ASSESSMENT_ONLY: permission surface requires review; "
            f"{len(set(uncategorised))} grant(s) did not match a known "
            f"category and must be classified manually:\n"
            f"{summary}\n"
            f"Uncategorised grants: {sorted(set(uncategorised))}"
        )


# =============================================================================
# 103-106 - IPC hardening
# =============================================================================

@pytest.mark.requirement("TAURI_IPC")
@pytest.mark.critical
def test_tauri_ipc_config_does_not_disable_csp(
    tauri_configs: List[Path],
) -> None:
    """
    TAURI_IPC (reqs 103-106) - Content Security Policy must not be nullified.

    ``"csp": null`` disables CSP entirely, which removes the main defence
    against injected content reaching privileged IPC commands.
    """
    disabled: List[Path] = []

    for path in tauri_configs:
        config = _load_structured_file(path)

        if not isinstance(config, dict):
            continue

        app = config.get("app", {})
        security = app.get("security", {}) if isinstance(app, dict) else {}

        if isinstance(security, dict) and security.get("csp") is None:
            disabled.append(path)

    assert not disabled, (
        f"CSP is explicitly disabled (null) in: "
        f"{[path.as_posix() for path in disabled]}. Without a CSP, injected "
        f"content can invoke privileged IPC commands."
    )


@pytest.mark.requirement("TAURI_IPC")
def test_tauri_ipc_dangerous_config_flags_are_disabled(
    tauri_configs: List[Path],
) -> None:
    """
    TAURI_IPC (reqs 103-106) - Dangerous Tauri config flags must be off.

    ``dangerousDisableAssetCspModification`` and
    ``dangerousRemoteDomainIpcAccess`` weaken the IPC boundary and must not
    be enabled.
    """
    enabled: List[str] = []

    for path in tauri_configs:
        config = _load_structured_file(path)

        if not isinstance(config, dict):
            continue

        app = config.get("app", {})
        security = app.get("security", {}) if isinstance(app, dict) else {}

        if not isinstance(security, dict):
            continue

        csp_modification = security.get("dangerousDisableAssetCspModification")

        if csp_modification is True or (
            isinstance(csp_modification, list) and csp_modification
        ):
            enabled.append(
                f"{path.as_posix()}: dangerousDisableAssetCspModification"
            )

        remote_ipc = security.get("dangerousRemoteDomainIpcAccess")

        if remote_ipc not in (None, False, {}, []):
            enabled.append(
                f"{path.as_posix()}: dangerousRemoteDomainIpcAccess"
            )

    assert not enabled, (
        "Dangerous Tauri configuration flag(s) are enabled:\n"
        + "\n".join(f"  {item}" for item in enabled)
    )


@pytest.mark.requirement("TAURI_IPC")
def test_tauri_ipc_devtools_disabled_in_release_config(
    tauri_configs: List[Path],
) -> None:
    """
    TAURI_IPC (reqs 103-106, CRY-017) - Devtools must not be enabled
    unconditionally.

    Leaving devtools on in a shipped build exposes document content and IPC
    payloads to inspection.
    """
    findings: List[str] = []

    for path in tauri_configs:
        config = _load_structured_file(path)

        if not isinstance(config, dict):
            continue

        app = config.get("app", {})
        windows = app.get("windows", []) if isinstance(app, dict) else []

        if not isinstance(windows, list):
            continue

        for window in windows:
            if (
                isinstance(window, dict)
                and window.get("devtools") is True
            ):
                label = window.get("label", "<unnamed>")
                findings.append(f"{path.as_posix()}: window {label}")

    assert not findings, (
        "Devtools are enabled unconditionally in:\n"
        + "\n".join(f"  {finding}" for finding in findings)
    )


# =============================================================================
# Self-checks on the review itself
# =============================================================================

@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_entitlement_extraction_handles_both_forms(
    entitlements_of: Callable[[Dict[str, Any]], List[str]],
) -> None:
    """
    TAURI_CAPABILITY (req 107) - Self-check: both Tauri permission entry forms
    must be parsed.

    Tauri allows a bare identifier and an object containing an identifier and
    optional scope extensions.
    """
    capability = {
        "identifier": "self-check",
        "permissions": [
            "core:default",
            {
                "identifier": "fs:allow-read-file",
                "allow": [{"path": "$HOME/Documents/redaction-workspace/**"}],
            },
            {
                "identifier": "shell:allow-execute",
                "args": True,
            },
        ],
    }

    extracted = entitlements_of(capability)

    assert "core:default" in extracted, (
        "Bare-string permission form was not parsed"
    )
    assert "fs:allow-read-file" in extracted, (
        "Object permission form was not parsed"
    )
    assert "shell:allow-execute" in extracted, (
        "Scoped object permission form was not parsed; the shell grant would "
        "be invisible to the forbidden-permission check"
    )


@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_forbidden_detector_can_actually_fire() -> None:
    """
    TAURI_CAPABILITY (req 107) - Self-check: the deny-list must match real
    entitlements.

    Guards against a regex typo that would let every grant through.
    """
    samples = [
        "shell:allow-execute",
        "shell:default",
        "process:allow-exit",
        "process:allow-relaunch",
        "http:default",
        "websocket:connect",
        "updater:default",
    ]

    matched = [
        entitlement
        for entitlement in samples
        if any(
            re.match(pattern, entitlement)
            for pattern in FORBIDDEN_PERMISSION_PATTERNS
        )
    ]

    assert len(matched) == len(samples), (
        f"Deny-list failed to match "
        f"{sorted(set(samples) - set(matched))}; those grants would pass the "
        f"forbidden-permission check unnoticed"
    )


@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_broad_filesystem_detector_can_actually_fire() -> None:
    """
    TAURI_CAPABILITY (req 107) - Self-check: broad filesystem grants are
    detected.
    """
    samples = [
        "fs:allow-read",
        "fs:allow-read-file",
        "fs:allow-write-text-file",
        "fs:default",
        "fs:scope-**",
    ]

    matched = [
        entitlement
        for entitlement in samples
        if any(
            re.match(pattern, entitlement)
            for pattern in BROAD_FILESYSTEM_PATTERNS
        )
    ]

    assert len(matched) == len(samples), (
        f"Broad-filesystem detector missed "
        f"{sorted(set(samples) - set(matched))}"
    )


@pytest.mark.requirement("TAURI_CAPABILITY")
def test_tauri_capability_unbounded_scope_detector_can_actually_fire() -> None:
    """
    TAURI_CAPABILITY (req 107) - Self-check: whole-disk scopes are detected,
    while narrow recursive scopes are not falsely flagged.
    """
    unbounded_samples = [
        "/**",
        "$HOME/**",
        "**",
        "C:\\**",
    ]

    narrow_samples = [
        "$HOME/Documents/redaction-workspace/**",
        "$DOCUMENT/redacted-files/**",
    ]

    matched_unbounded = [
        scope
        for scope in unbounded_samples
        if any(
            re.fullmatch(pattern, scope)
            for pattern in UNBOUNDED_SCOPE_PATTERNS
        )
    ]

    matched_narrow = [
        scope
        for scope in narrow_samples
        if any(
            re.fullmatch(pattern, scope)
            for pattern in UNBOUNDED_SCOPE_PATTERNS
        )
    ]

    assert len(matched_unbounded) == len(unbounded_samples), (
        f"Unbounded-scope detector missed "
        f"{sorted(set(unbounded_samples) - set(matched_unbounded))}"
    )

    assert not matched_narrow, (
        f"Unbounded-scope detector falsely flagged narrow scopes: "
        f"{matched_narrow}"
    )