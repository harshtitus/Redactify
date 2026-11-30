"""Validation tests for the test-suite configuration itself.

The YAML configuration (``tests/test_settings.yaml``) is part of the suite's
evidence: it decides how hard every scenario probes. These tests pin the
loader's contract so a configuration mistake fails loudly and a profile cannot
silently drift looser than its name promises.

Spec section 6 forbids tests that pass vacuously; a settings loader that
accepts anything would make every tunable test vacuous, so the loader's
strictness is itself tested here.
"""

import pytest

from tests.settings import (
    DEFAULTS,
    PROFILES,
    SettingsError,
    TestSettings,
    _section_fields,
    load_settings,
)


pytestmark = [pytest.mark.unit]
# =============================================================================
# Loading the shipped configuration
# =============================================================================
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning
# =============================================================================


@pytest.mark.requirement("ENV")
@pytest.mark.technique("requirements_based_testing")
def test_settings_shipped_file_loads_and_validates():
    """ENV — The repository's shipped configuration must load cleanly.

    A broken committed configuration would fail every engine-dependent test
    with a confusing loader error; this test turns that into one precise
    failure at the configuration layer.
    """
    # Act
    settings = load_settings()

    # Assert
    assert settings.profile in PROFILES
    assert settings.engine.backend in ("cli", "library", "ipc")
    assert settings.source_file is not None and settings.source_file.exists()


@pytest.mark.requirement("ENV")
@pytest.mark.technique("requirements_based_testing")
def test_settings_every_section_is_present_and_typed():
    """ENV — Every declared section must load into its typed dataclass."""
    # Act
    settings = load_settings()

    # Assert
    for name in (
        "engine", "performance", "resource_limits",
        "sample_sizes", "crypto", "source_review", "fixtures",
    ):
        section = settings.section(name)
        assert section is not None, f"section {name} missing"


# =============================================================================
# Fail-closed behaviour
# =============================================================================


@pytest.mark.requirement("ENV")
@pytest.mark.technique("error_guessing")
def test_settings_unknown_top_level_key_is_rejected():
    """ENV — A typo in a section name must fail, not be ignored."""
    # Arrange
    mapping = {"performances": {"redos_max_seconds": 1.0}}

    # Act / Assert
    with pytest.raises(SettingsError, match="Unknown configuration key"):
        TestSettings.from_mapping(mapping)


@pytest.mark.requirement("ENV")
@pytest.mark.technique("error_guessing")
def test_settings_unknown_section_key_is_rejected():
    """ENV — A typo inside a section must fail, naming the bad key."""
    # Arrange
    mapping = {"performance": {"redos_timtout": 1.0}}

    # Act / Assert
    with pytest.raises(SettingsError, match="Unknown key.*redos_timtout"):
        TestSettings.from_mapping(mapping)


@pytest.mark.requirement("ENV")
@pytest.mark.technique("error_guessing")
def test_settings_unknown_profile_is_rejected():
    """ENV — An unknown profile must fail with the valid names."""
    # Act / Assert
    with pytest.raises(SettingsError, match="Unknown profile 'loose'"):
        TestSettings.from_mapping({"profile": "loose"})


@pytest.mark.requirement("ENV")
@pytest.mark.technique("boundary_value_analysis")
def test_settings_out_of_range_value_is_rejected():
    """ENV — A negative or zero tunable must fail its range check."""
    # Act / Assert
    with pytest.raises(SettingsError, match="must be positive"):
        TestSettings.from_mapping({"sample_sizes": {"nonce_uniqueness_runs": 0}})
    with pytest.raises(SettingsError, match="must not be negative"):
        TestSettings.from_mapping({"performance": {"redos_max_seconds": -1}})


@pytest.mark.requirement("ENV")
@pytest.mark.technique("error_guessing")
def test_settings_missing_file_fails_closed(tmp_path):
    """ENV — A missing configuration file must be an error, not silent defaults.

    The configuration is part of the evidence; a suite that quietly guessed
    defaults would run with bounds nobody chose.
    """
    # Act / Assert
    with pytest.raises(SettingsError, match="does not exist"):
        TestSettings.load(tmp_path / "nowhere.yaml")


@pytest.mark.requirement("ENV")
@pytest.mark.technique("error_guessing")
def test_settings_invalid_yaml_fails_closed(tmp_path):
    """ENV — Malformed YAML must fail with the parser's diagnostic."""
    # Arrange
    bad = tmp_path / "bad.yaml"
    bad.write_text("engine: [unclosed", encoding="utf-8")

    # Act / Assert
    with pytest.raises(SettingsError, match="not valid YAML"):
        TestSettings.load(bad)


# =============================================================================
# Profile semantics
# =============================================================================


@pytest.mark.requirement("ENV")
@pytest.mark.technique("requirements_based_testing")
def test_settings_strict_profile_is_never_looser_than_default():
    """ENV — The ``strict`` profile must tighten, never loosen.

    This pins the profile's promise: every ceiling at or below the default and
    every sample count at or above it. A future edit that made ``strict``
    looser than ``default`` would be a silent weakening of the suite.
    """
    # Arrange
    default = TestSettings.from_mapping({})
    strict = TestSettings.from_mapping({"profile": "strict"})

    # Assert - ceilings must not rise
    assert strict.performance.redos_max_seconds <= default.performance.redos_max_seconds
    assert (
        strict.performance.zip_bomb_max_seconds
        <= default.performance.zip_bomb_max_seconds
    )
    # Sample counts must not fall
    assert (
        strict.sample_sizes.nonce_uniqueness_runs
        >= default.sample_sizes.nonce_uniqueness_runs
    )
    assert (
        strict.sample_sizes.salt_uniqueness_runs
        >= default.sample_sizes.salt_uniqueness_runs
    )
    assert (
        strict.sample_sizes.concurrent_workers >= default.sample_sizes.concurrent_workers
    )
    # The cfg(test) scoping rule must stay ON in strict mode: tightening the
    # sweep must not widen what the review excludes.
    assert strict.source_review.treat_cfg_test_as_test_code is True


@pytest.mark.requirement("ENV")
@pytest.mark.technique("requirements_based_testing")
def test_settings_quick_profile_only_relaxes_safe_knobs():
    """ENV — The ``quick`` profile may loosen counts/ceilings but must not
    touch assertion-relevant crypto pins or review scoping."""
    # Arrange
    default = TestSettings.from_mapping({})
    quick = TestSettings.from_mapping({"profile": "quick"})

    # Assert - crypto pins are assertion-relevant and must not move
    assert quick.crypto.aes_key_bytes == default.crypto.aes_key_bytes
    assert quick.crypto.gcm_nonce_bytes == default.crypto.gcm_nonce_bytes
    assert quick.crypto.gcm_tag_bytes == default.crypto.gcm_tag_bytes
    # Scoping flags must not move
    assert (
        quick.source_review.treat_cfg_test_as_test_code
        == default.source_review.treat_cfg_test_as_test_code
    )
    assert quick.source_review.ignore_comment_matches == (
        default.source_review.ignore_comment_matches
    )


@pytest.mark.requirement("ENV")
@pytest.mark.technique("requirements_based_testing")
def test_settings_explicit_keys_override_the_profile():
    """ENV — Explicit keys in the file win over the profile overlay, so a user
    can take ``strict`` and still relax one slow knob deliberately."""
    # Arrange
    mapping = {
        "profile": "strict",
        "sample_sizes": {"nonce_uniqueness_runs": 3},
    }

    # Act
    settings = TestSettings.from_mapping(mapping)

    # Assert
    assert settings.profile == "strict"
    assert settings.sample_sizes.nonce_uniqueness_runs == 3
    # ...while the rest of the profile still applies
    assert (
        settings.sample_sizes.salt_uniqueness_runs
        == PROFILES["strict"]["sample_sizes"]["salt_uniqueness_runs"]
    )


@pytest.mark.requirement("ENV")
@pytest.mark.technique("requirements_based_testing")
def test_settings_defaults_document_matches_schema():
    """ENV — DEFAULTS must name exactly the schema's sections and keys.

    The shipped YAML is documented from DEFAULTS; if the schema and the
    defaults drift apart, the documented template lies.
    """
    # Arrange
    schema_sections = {
        f.name
        for f in TestSettings.__dataclass_fields__.values()
        if f.name not in ("profile", "source_file")
    }

    # Assert
    assert set(DEFAULTS) == schema_sections, (
        f"DEFAULTS sections {sorted(DEFAULTS)} do not match the schema "
        f"{sorted(schema_sections)}"
    )
    for name, section in DEFAULTS.items():
        declared = {
            f.name for f in dict(_section_fields())[name].__dataclass_fields__.values()
        }
        assert set(section) == declared, (
            f"DEFAULTS['{name}'] keys {sorted(section)} do not match the "
            f"section schema {sorted(declared)}"
        )