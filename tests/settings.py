"""Typed, validated access to the test-suite configuration file.

The suite's tunables — timeouts, resource limits, sample counts, source-review
scoping — used to be hard-coded literals scattered across the test modules.
That made "run a tighter sweep" a multi-file editing exercise and left no
single place where a reviewer could see what the suite actually asserts.

This module defines the schema once. ``tests/test_settings.yaml`` is the
single configuration surface: a user (or an LLM) edits that file to tighten or
loosen scenarios, and every consumer reads the same validated object.

Design rules, enforced by the code below:

1. **Schema-first.** Every key is declared in :class:`TestSettings` with a
   type, a range check and a documented effect. Unknown keys in the YAML are
   an ERROR, not a warning — a typo such as ``redos_timtout`` would otherwise
   silently leave the real default in force, which is exactly the class of
   "the test was loosened without anyone noticing" defect the spec forbids.
2. **Fail closed.** A malformed or missing file raises ``SettingsError``.
   Silence is never a fallback: a suite that cannot read its configuration
   must not guess at defaults, because the guessed defaults are the ones a
   tightened value was supposed to override.
3. **Tightening is monotone-checked, not enforced.** The loader cannot know
   whether a value is "tighter"; it validates ranges only. The profiles
   (``strict``/``balanced``/``quick``) give reviewers a vocabulary, and the
   validation test pins the profiles' relative ordering so a profile cannot
   silently drift looser than its name promises.
4. **OOP access.** Consumers receive a frozen :class:`TestSettings` object and
   read attributes; nothing reaches into raw dicts. A missing section uses the
   dataclass default, so a minimal YAML is legal.

Oracle: Independent - verifies configuration schema and validation logic
Technique: requirements_based_testing
Synthetic data: TEST_SETTINGS, FAKE_CONFIG, synthetic@example
"""

# Requirement: SETTINGS-001
# Technique: requirements_based_testing
# Oracle: Independent - verifies configuration schema and validation logic

from __future__ import annotations

import copy
import os
from dataclasses import dataclass, field, fields, asdict
from pathlib import Path
from typing import Any, Dict, Optional

import yaml


class SettingsError(AssertionError):
    """Raised when the test configuration is missing, malformed or invalid.

    Subclasses ``AssertionError`` so pytest surfaces it as a failure, not a
    collection warning — per the spec, configuration problems must be visible,
    never silently absorbed.
    """


# The default configuration, expressed as the single source of truth for both
# the schema defaults and the ``default`` profile. ``TestSettings.from_mapping``
# reads its per-field defaults from these values, so the YAML template, the
# loader and the documentation cannot drift apart.
DEFAULTS: Dict[str, Dict[str, Any]] = {
    "engine": {
        "backend": "library",
        "module": "redactify",
        "timeout_seconds": 60.0,
    },
    "performance": {
        "redos_max_seconds": 2.0,
        "zip_bomb_max_seconds": 30.0,
        "cli_timeout_seconds": 60.0,
        "thread_join_seconds": 5.0,
    },
    "resource_limits": {
        "zip_bomb_expansion_mb": 100,
        "large_document_mb": 2,
        "limit_probe_kb": 1024,
        "limit_probe_overrun_kb": 50,
    },
    "sample_sizes": {
        "nonce_uniqueness_runs": 10,
        "salt_uniqueness_runs": 10,
        "concurrent_workers": 20,
        "concurrent_documents": 20,
        "isolation_instances": 10,
        "cancellation_samples": 5,
        "determinism_runs": 3,
    },
    "crypto": {
        "pbkdf2_iterations": 100_000,
        "min_salt_bytes": 16,
        "aes_key_bytes": 32,
        "gcm_nonce_bytes": 12,
        "gcm_tag_bytes": 16,
    },
    "source_review": {
            "exclude_dirs": [".git", ".worktrees", "venv", "env", "__pycache__"],
            "exclude_prefixes": [".venv"],
        "treat_cfg_test_as_test_code": True,
        "ignore_comment_matches": True,
        "max_source_file_mb": 4,
        "secret_keep_prefix": 4,
    },
    "fixtures": {
        "long_pattern_chars": 10_000,
        "huge_input_chars": 100_000,
        "secret_log_file_mb": 100,
    },
}

# Named profiles. A profile is a shallow overlay on DEFAULTS: only the keys it
# names change. Profile semantics are pinned by the validation test:
#   strict  - tightens every bound (stricter than default, never looser)
#   quick   - loosens what is safe to loosen (counts/limits, NEVER assertions)
PROFILES: Dict[str, Dict[str, Any]] = {
    "default": {},
    "strict": {
        "performance": {"redos_max_seconds": 1.0, "zip_bomb_max_seconds": 10.0},
        "sample_sizes": {
            "nonce_uniqueness_runs": 50,
            "salt_uniqueness_runs": 50,
            "concurrent_workers": 50,
            "concurrent_documents": 50,
            "isolation_instances": 25,
            "cancellation_samples": 10,
            "determinism_runs": 5,
        },
        "source_review": {"treat_cfg_test_as_test_code": True},
    },
    "quick": {
        "performance": {"redos_max_seconds": 5.0, "zip_bomb_max_seconds": 60.0},
        "sample_sizes": {
            "nonce_uniqueness_runs": 3,
            "salt_uniqueness_runs": 3,
            "concurrent_workers": 5,
            "concurrent_documents": 5,
            "isolation_instances": 3,
            "cancellation_samples": 2,
            "determinism_runs": 2,
        },
    },
}


@dataclass(frozen=True)
class EngineSection:
    """How the suite reaches the application under test."""
    backend: str = "library"
    module: str = "redactify"
    timeout_seconds: float = 60.0

    def __post_init__(self) -> None:
        if self.backend not in ("cli", "library", "ipc"):
            raise SettingsError(
                f"engine.backend must be one of cli/library/ipc, got {self.backend!r}"
            )
        if not self.module or not self.module.strip():
            raise SettingsError("engine.module must be a non-empty module name")
        _require_positive(self.timeout_seconds, "engine.timeout_seconds")


@dataclass(frozen=True)
class PerformanceSection:
    """Wall-clock ceilings. A value of 0 disables a ceiling test."""
    redos_max_seconds: float = 2.0
    zip_bomb_max_seconds: float = 30.0
    cli_timeout_seconds: float = 60.0
    thread_join_seconds: float = 5.0

    def __post_init__(self) -> None:
        for name in (
            "redos_max_seconds", "zip_bomb_max_seconds",
            "cli_timeout_seconds", "thread_join_seconds",
        ):
            _require_non_negative(getattr(self, name), f"performance.{name}")


@dataclass(frozen=True)
class ResourceLimitsSection:
    """Document sizes the resource-limit tests generate."""
    zip_bomb_expansion_mb: int = 100
    large_document_mb: int = 2
    limit_probe_kb: int = 1024
    limit_probe_overrun_kb: int = 50

    def __post_init__(self) -> None:
        for name in (
            "zip_bomb_expansion_mb", "large_document_mb",
            "limit_probe_kb", "limit_probe_overrun_kb",
        ):
            _require_positive(getattr(self, name), f"resource_limits.{name}")


@dataclass(frozen=True)
class SampleSizesSection:
    """Repetition counts. Raising a count tightens statistical confidence."""
    nonce_uniqueness_runs: int = 10
    salt_uniqueness_runs: int = 10
    concurrent_workers: int = 20
    concurrent_documents: int = 20
    isolation_instances: int = 10
    cancellation_samples: int = 5
    determinism_runs: int = 3

    def __post_init__(self) -> None:
        for name in (
            "nonce_uniqueness_runs", "salt_uniqueness_runs",
            "concurrent_workers", "concurrent_documents",
            "isolation_instances", "cancellation_samples", "determinism_runs",
        ):
            _require_positive(getattr(self, name), f"sample_sizes.{name}")


@dataclass(frozen=True)
class CryptoSection:
    """Parameters the crypto known-answer and property tests pin.

    These mirror what the application must satisfy (TRD 38.x). They are also
    used to VALIDATE the recovery package structure, so loosening one of these
    below the TRD's own requirement is possible but would be caught by the
    structure tests asserting against the package data itself.
    """
    pbkdf2_iterations: int = 100_000
    min_salt_bytes: int = 16
    aes_key_bytes: int = 32
    gcm_nonce_bytes: int = 12
    gcm_tag_bytes: int = 16

    def __post_init__(self) -> None:
        _require_positive(self.pbkdf2_iterations, "crypto.pbkdf2_iterations")
        for name in ("min_salt_bytes", "aes_key_bytes", "gcm_nonce_bytes", "gcm_tag_bytes"):
            _require_positive(getattr(self, name), f"crypto.{name}")


@dataclass(frozen=True)
class SourceReviewSection:
    """Scoping rules for the static source review."""
    exclude_dirs: list = field(default_factory=lambda: list(DEFAULTS["source_review"]["exclude_dirs"]))
    exclude_prefixes: list = field(default_factory=lambda: list(DEFAULTS["source_review"]["exclude_prefixes"]))
    treat_cfg_test_as_test_code: bool = True
    ignore_comment_matches: bool = True
    max_source_file_mb: int = 4
    secret_keep_prefix: int = 4

    def __post_init__(self) -> None:
        if not isinstance(self.exclude_dirs, list) or not all(
            isinstance(item, str) for item in self.exclude_dirs
        ):
            raise SettingsError(
                "source_review.exclude_dirs must be a list of directory names"
            )
        if not isinstance(self.exclude_prefixes, list) or not all(
            isinstance(item, str) for item in self.exclude_prefixes
        ):
            raise SettingsError(
                "source_review.exclude_prefixes must be a list of directory name prefixes"
            )
        _require_positive(self.max_source_file_mb, "source_review.max_source_file_mb")
        if not 0 <= self.secret_keep_prefix <= 16:
            raise SettingsError(
                "source_review.secret_keep_prefix must be between 0 and 16"
            )


@dataclass(frozen=True)
class FixturesSection:
    """Sizes of generated adversarial inputs."""
    long_pattern_chars: int = 10_000
    huge_input_chars: int = 100_000
    secret_log_file_mb: int = 100

    def __post_init__(self) -> None:
        for name in ("long_pattern_chars", "huge_input_chars", "secret_log_file_mb"):
            _require_positive(getattr(self, name), f"fixtures.{name}")


@dataclass(frozen=True)
class TestSettings:
    """The validated test-suite configuration.

    Frozen: a test must not be able to loosen a bound mid-run. Consumers read
    attributes; :meth:`section` gives typed access by section name.
    """
    # pytest would otherwise try to collect this dataclass as a test class
    # (its name starts with "Test") and emit a collection warning.
    __test__ = False

    engine: EngineSection = field(default_factory=EngineSection)
    performance: PerformanceSection = field(default_factory=PerformanceSection)
    resource_limits: ResourceLimitsSection = field(default_factory=ResourceLimitsSection)
    sample_sizes: SampleSizesSection = field(default_factory=SampleSizesSection)
    crypto: CryptoSection = field(default_factory=CryptoSection)
    source_review: SourceReviewSection = field(default_factory=SourceReviewSection)
    fixtures: FixturesSection = field(default_factory=FixturesSection)
    profile: str = "default"
    source_file: Optional[Path] = None

    def section(self, name: str) -> Any:
        """Return a section by name, for parametrised consumers."""
        sections = {
            "engine": self.engine, "performance": self.performance,
            "resource_limits": self.resource_limits, "sample_sizes": self.sample_sizes,
            "crypto": self.crypto, "source_review": self.source_review,
            "fixtures": self.fixtures,
        }
        if name not in sections:
            raise SettingsError(f"Unknown settings section {name!r}")
        return sections[name]

    def as_dict(self) -> Dict[str, Any]:
        """Return the effective configuration as plain data (for reports)."""
        payload = {
            name: asdict(getattr(self, name))
            for name, _ in _section_fields()
        }
        payload["profile"] = self.profile
        return payload

    @classmethod
    def from_mapping(cls, mapping: Dict[str, Any], source: Optional[Path] = None) -> "TestSettings":
        """Build settings from a validated mapping, applying the profile overlay.

        Unknown keys are rejected here: the loader fails closed on anything the
        schema does not declare.
        """
        profile_name = str(mapping.get("profile", "default"))
        if profile_name not in PROFILES:
            raise SettingsError(
                f"Unknown profile {profile_name!r}; valid profiles: "
                f"{', '.join(sorted(PROFILES))}"
            )

        effective = copy.deepcopy(DEFAULTS)
        overlay = copy.deepcopy(PROFILES[profile_name])
        _deep_merge(effective, overlay)
        _deep_merge(effective, {k: v for k, v in mapping.items() if k != "profile"})

        section_types = dict(_section_fields())
        unknown_top = set(effective) - set(section_types) - {"profile"}
        if unknown_top:
            raise SettingsError(
                f"Unknown configuration key(s) in the test settings: "
                f"{', '.join(sorted(unknown_top))}. Valid sections: "
                f"{', '.join(sorted(section_types))}, profile"
            )

        sections = {}
        for name, section_type in section_types.items():
            declared = {f.name for f in fields(section_type)}
            provided = effective.get(name) or {}
            unknown_keys = set(provided) - declared
            if unknown_keys:
                raise SettingsError(
                    f"Unknown key(s) in section '{name}': "
                    f"{', '.join(sorted(unknown_keys))}. Valid keys: "
                    f"{', '.join(sorted(declared))}"
                )
            sections[name] = section_type(**provided)

        return cls(**sections, profile=profile_name, source_file=source)

    @classmethod
    def load(cls, path: Optional[Path] = None) -> "TestSettings":
        """Load and validate ``tests/test_settings.yaml`` (or an explicit path).

        Resolution order: the argument, ``$REDACTIFY_TEST_SETTINGS``, then the
        repository's ``tests/test_settings.yaml``. A missing file is an error,
        not a silent default: the configuration is part of the evidence.
        """
        resolved = resolve_settings_path(path)
        try:
            text = resolved.read_text(encoding="utf-8")
        except OSError as exc:
            raise SettingsError(
                f"Cannot read the test settings file {resolved}: {exc}"
            ) from exc
        try:
            mapping = yaml.safe_load(text) or {}
        except yaml.YAMLError as exc:
            raise SettingsError(
                f"The test settings file {resolved} is not valid YAML: {exc}"
            ) from exc
        if not isinstance(mapping, dict):
            raise SettingsError(
                f"The test settings file {resolved} must contain a YAML mapping "
                f"of sections, got {type(mapping).__name__}"
            )
        return cls.from_mapping(mapping, source=resolved)


def load_settings(path: Optional[Path] = None) -> "TestSettings":
    """Module-level convenience wrapper around :meth:`TestSettings.load`."""
    return TestSettings.load(path)


def resolve_settings_path(path: Optional[Path] = None) -> Path:
    """Resolve the settings file location (explicit, env, then the default)."""
    if path is not None:
        candidate = Path(path)
    else:
        configured = os.environ.get("REDACTIFY_TEST_SETTINGS")
        candidate = Path(configured) if configured else (
            Path(__file__).resolve().parents[1] / "tests" / "test_settings.yaml"
        )
    if not candidate.exists():
        raise SettingsError(
            f"The test settings file {candidate} does not exist. The suite "
            f"requires an explicit configuration; create it (see "
            f"tests/test_settings.yaml in the repository) or point "
            f"$REDACTIFY_TEST_SETTINGS at one."
        )
    return candidate


def _section_fields():
    """Yield (section_name, section_type) pairs from TestSettings."""
    return [
        (f.name, f.type if isinstance(f.type, type) else _resolve_type(f.type))
        for f in fields(TestSettings)
        if f.name not in ("profile", "source_file")
    ]


def _resolve_type(annotation: Any) -> Any:
    """Resolve a string annotation (from __future__ annotations) to a type."""
    if isinstance(annotation, str):
        return globals()[annotation]
    return annotation


def _deep_merge(base: Dict[str, Any], overlay: Dict[str, Any]) -> None:
    """Merge ``overlay`` into ``base`` in place; section dicts merge one level."""
    for key, value in overlay.items():
        if isinstance(value, dict) and isinstance(base.get(key), dict):
            _deep_merge(base[key], value)
        else:
            base[key] = value


def _require_positive(value: Any, name: str) -> None:
    if not isinstance(value, (int, float)) or isinstance(value, bool):
        raise SettingsError(f"{name} must be a number, got {value!r}")
    if value <= 0:
        raise SettingsError(f"{name} must be positive, got {value}")


def _require_non_negative(value: Any, name: str) -> None:
    if not isinstance(value, (int, float)) or isinstance(value, bool):
        raise SettingsError(f"{name} must be a number, got {value!r}")
    if value < 0:
        raise SettingsError(f"{name} must not be negative, got {value}")
