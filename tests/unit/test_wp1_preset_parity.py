"""WP1 detection presets - TDD suite, Python side (RED phase).

Owner decisions received 2026-11-21 (docs/Reports/21112026_WP1_OWNER_QUESTIONS.md):
D-A=B, D-B=A, D-C=A, D-D=A, D-G=A, D-H=B, D-I=A, D-J=A, D-K=C, D-L=A.

Python is the authoritative engine (owner decision D-a), so these tests define
what the Python presets must contain and how the shipped ``presets/*.json``
files must align to them. Tests marked GUARD pin behaviour that must survive
the coming changes; the rest are RED until implementation. No production
source has been changed for this suite.
"""

import dataclasses
import json
import pytest
from pathlib import Path

from redactify.matcher import compile_rule
from redactify.presets import (
    _PII_RULES,
    built_in_rules,
    is_protected,
    validator_for,
)

pytestmark = pytest.mark.unit

REPO = Path(__file__).resolve().parents[2]
PRESETS_DIR = REPO / "presets"

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning


def _rule_ids(preset_id):
    return [rule.id for rule in built_in_rules(preset_id)]


# ---------------------------------------------------------------------------
# D-I option A: Python is authoritative; the Rust-only rules move INTO Python
# ---------------------------------------------------------------------------


@pytest.mark.requirement("FINANCIAL")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_financial_preset_has_amount():
    """D-I A: Rust has fin-amount (presets.rs line 250); Python must gain it.

    RED: redactify/presets.py _FINANCIAL_RULES has no fin-amount today.
    """
    assert "preset:financial:fin-amount" in _rule_ids("financial")


@pytest.mark.requirement("FINANCIAL")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_financial_preset_has_account():
    """D-I A: Rust has fin-account (presets.rs line 261); Python must gain it.

    RED: no fin-account in _FINANCIAL_RULES today.
    """
    assert "preset:financial:fin-account" in _rule_ids("financial")


@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_credential_preset_has_token_assignment():
    """D-I A: Rust has cred-token-assignment (presets.rs line 342).

    RED: absent from _CREDENTIAL_RULES today.
    """
    assert "preset:credential:cred-token-assignment" in _rule_ids("credential")


@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_credential_preset_has_connection_string():
    """D-I A: Rust has cred-connection-string (presets.rs line 353).

    RED: absent from _CREDENTIAL_RULES today.
    """
    assert "preset:credential:cred-connection-string" in _rule_ids("credential")


@pytest.mark.requirement("FINANCIAL")
@pytest.mark.technique("requirements_based_testing")
def test_financial_preset_keeps_swift_bic():
    """GUARD: fin-swift is Python-only today (presets.py line 133); parity
    must preserve it, never drop it."""
    assert "preset:financial:fin-swift" in _rule_ids("financial")


@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
def test_credential_preset_keeps_stripe_test():
    """GUARD: cred-stripe-test is Python-only today (presets.py line 142)."""
    assert "preset:credential:cred-stripe-test" in _rule_ids("credential")


@pytest.mark.requirement("PII")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_the_pii_json_postcode_matches_the_authoritative_pattern():
    """D-I A: the shipped presets/pii.json must carry the authoritative
    Python postcode pattern (bare four digits with date lookarounds,
    presets.py line 111), not the state-prefix form it ships today.

    RED: presets/pii.json has the state-prefix pattern today.
    """
    data = json.loads((PRESETS_DIR / "pii.json").read_text(encoding="utf-8"))
    shipped = next(
        rule for rule in data["rules"] if rule["id"] == "preset:pii:pii-au-postcode"
    )
    python_pattern = next(
        pattern for rule_id, _name, pattern, _validator, _category in _PII_RULES
        if rule_id == "pii-au-postcode"
    )
    assert shipped["pattern"] == python_pattern, (
        "D-I A: presets/pii.json aligns to the authoritative Python pattern"
    )


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.technique("requirements_based_testing")
def test_validators_stay_bound_to_the_au_rules():
    """GUARD: the checksum validators stay bound to their rules through the
    parity work (TFN and ABN in pii, Luhn/BSB in financial)."""
    assert validator_for("preset:pii:pii-au-tfn") == "tfn"
    assert validator_for("preset:pii:pii-au-abn") == "abn"
    assert validator_for("preset:financial:fin-credit-card") == "luhn"
    assert validator_for("preset:financial:fin-bsb") == "bsb"


# ---------------------------------------------------------------------------
# D-J option A: additive optional fields only; schema_version stays 1
# ---------------------------------------------------------------------------


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
def test_schema_version_stays_one_for_existing_presets():
    """GUARD: D-J A keeps schema_version at 1 for additive changes."""
    for name in ("pii", "financial", "credential"):
        data = json.loads((PRESETS_DIR / f"{name}.json").read_text(encoding="utf-8"))
        assert data["schema_version"] == 1, name


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
def test_a_rule_tolerates_an_additive_field():
    """D-J A: an additive optional field (the proposed high-risk flag, the
    proposed context-rule fields) must not break RedactionRule construction.

    RED: the dataclass rejects unknown kwargs today.
    """
    from redactify.models import RedactionRule  # the model grows later

    base = built_in_rules("pii")[0]
    kwargs = dataclasses.asdict(base)
    kwargs["high_risk"] = True
    rule = RedactionRule(**kwargs)
    assert rule.high_risk is True


# ---------------------------------------------------------------------------
# D-K option C: the high-risk flag is user-marked only
# ---------------------------------------------------------------------------


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
def test_preset_rules_never_self_mark_high_risk():
    """GUARD: D-K C means presets never set the flag; a user marks it at
    review period. No built-in rule may carry a truthy high-risk marker."""
    for preset_id in ("pii", "financial", "credential"):
        for rule in built_in_rules(preset_id):
            assert not getattr(rule, "high_risk", False), rule.id


# ---------------------------------------------------------------------------
# D-B option A: reference lists are job-scoped, never persisted
# ---------------------------------------------------------------------------


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_reference_lists_live_in_memory_for_one_job():
    """D-B A: the PROPOSED reference-list interface (WP1 report section 03)
    loads a list for one job and never writes it to disk.

    RED: the interface does not exist yet; the import fails until it does.
    The import is deliberately inside the test so the rest of the suite is
    unaffected while the interface is pending.
    """
    from redactify.reference_lists import (  # noqa: F401
        load_reference_list,
        reference_list_matches,
    )

    # D-B A: the list exists only as long as the caller holds it, and
    # building match rules from it never touches the filesystem.
    reference = load_reference_list("employees", ["FAKE-ACCOUNT-0001", "John Smith"])
    assert reference.name == "employees"
    assert "FAKE-ACCOUNT-0001" in reference.values
    rules = reference_list_matches([reference], "FAKE-ACCOUNT-0001 met John Smith")
    assert rules, "values present in the text become literal match rules"


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
def test_no_reference_list_file_is_persisted():
    """GUARD: D-B A forbids persistence; nothing in the storage layer may
    read or write a reference-list artefact."""
    storage = REPO / "src-tauri" / "src" / "storage"
    for path in storage.rglob("*.rs"):
        assert "reference_list" not in path.read_text(encoding="utf-8"), (
            f"{path.name} must not touch reference lists (D-B A)"
        )


# ---------------------------------------------------------------------------
# D-C option A: unsigned import with limits; D-D option A: no model, offline
# ---------------------------------------------------------------------------


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
def test_built_in_presets_stay_protected():
    """GUARD: D-C A defers signing; the existing protection stays."""
    assert is_protected("pii")
    assert is_protected("financial")
    assert is_protected("credential")


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_a_catastrophic_regex_is_detected_for_bounded_scanning():
    """GUARD: D-C A relies on the existing regex-complexity machinery
    (redactify/matcher.py _looks_catastrophic, line 76).

    Test expectation corrected per the shipped contract (RED-REGEX-003):
    a catastrophic pattern is COMPILED and flagged so match time is bounded
    (PATHOLOGICAL_INPUT_LIMIT), not refused. Old (my red-phase spec, wrong):
    compile_rule returns None. New: compile_rule returns a pattern and
    _looks_catastrophic flags it. Reason: refusing would break RED-REGEX-003,
    which requires bounded execution, and the guard exists to route the
    bounded path, not to reject.
    """
    from redactify.matcher import _looks_catastrophic

    base = built_in_rules("pii")[0]
    catastrophic = dataclasses.replace(base, id="r-catastrophic", pattern="(a+)+$")
    compiled = compile_rule(catastrophic)
    assert compiled is not None, "the engine bounds execution rather than refusing"
    assert _looks_catastrophic("(a+)+$"), "the bounded-scan path must engage"


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("requirements_based_testing")
def test_the_detection_engine_makes_no_network_imports():
    """GUARD: D-D A keeps any model out of the first release and the offline
    rule forbids network access anywhere in the engine."""
    forbidden = ("import requests", "import urllib", "import http.client")
    engine_dir = REPO / "redactify"
    for path in engine_dir.rglob("*.py"):
        source = path.read_text(encoding="utf-8")
        for needle in forbidden:
            assert needle not in source, f"{path.name} imports {needle}"