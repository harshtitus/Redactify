"""Residual-risk warnings (TRD 1.4 s59.7) - TDD suite, Python reference engine.

Mirrors the Rust implementation in ``src-tauri/src/engine/residual.rs``:
W1 person names and reference-list values, W2 dates near redactions. W3
(low-confidence OCR) is documented as an engine difference: the Python
engine has no OCR.

RED phase: ``redactify/residual.py`` does not exist yet, so every import in
this file fails until the module is implemented.
"""

from __future__ import annotations

from pathlib import Path

import pytest

from redactify.engine import parse_job_spec, redact
from redactify.models import RedactionRule
from redactify.residual import (
    ResidualRiskOptions,
    ResidualWarning,
    ResidualWarningKind,
    SegmentInput,
    assess,
)

pytestmark = pytest.mark.unit

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning


def _rule(pattern, name="r1", match_type="literal", enabled=True, **kwargs):
    """Build a RedactionRule the way the suite's job specs do."""
    data = {
        "id": kwargs.pop("id", name),
        "name": name,
        "pattern": pattern,
        "match_type": match_type,
        "case_sensitive": False,
        "whole_word": False,
        "enabled": enabled,
        "replacement": None,
        "category": "custom",
        "priority": 0,
        "confidence": None,
    }
    data.update(kwargs)
    return RedactionRule.from_dict(data)


def _seg(text, location="page 1", segment_id="s1"):
    return SegmentInput(segment_id=segment_id, location=location, replaced_text=text)


# ---------------------------------------------------------------------------
# W1: surviving person names
# ---------------------------------------------------------------------------


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("equivalence_partitioning")
def test_repeated_surviving_name_is_flagged():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: equivalence partitioning."""
    # A name-like value the rules missed, appearing >= threshold (2) times,
    # must produce a W1 person-name warning.
    text = "Name: Fake Account. Then Fake Account left again."
    warnings = assess([_seg(text)], [], [], [], ResidualRiskOptions())
    hits = [w for w in warnings if w.kind is ResidualWarningKind.PERSON_NAME]
    assert hits, "expected a person-name warning for a repeated surviving name; got %r" % (
        [w.kind for w in warnings],
    )
    assert "Fake Account" not in hits[0].message, (
        "the warning must never quote the flagged value: %r" % hits[0].message
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("boundary_value_analysis")
def test_single_occurrence_below_threshold_is_not_flagged():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: boundary value analysis."""
    # A bare capitalised pair seen once is below the default threshold of 2.
    warnings = assess(
        [_seg("FAKE-ACCOUNT-0001 called once.")], [], [], [], ResidualRiskOptions()
    )
    assert not any(w.kind is ResidualWarningKind.PERSON_NAME for w in warnings), (
        "a single occurrence must stay below the default person threshold"
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("equivalence_partitioning")
def test_label_context_candidate_counts_without_repetition():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: equivalence partitioning."""
    # Owner decision: a candidate found via a "Name: " style label counts even
    # when it occurs once; only bare capitalised pairs need the threshold.
    warnings = assess(
        [_seg("Name: Fake Account signed once.")], [], [], [], ResidualRiskOptions()
    )
    assert any(w.kind is ResidualWarningKind.PERSON_NAME for w in warnings), (
        "a label-context name candidate must be flagged without repetition"
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("negative_testing")
def test_name_covered_by_enabled_rule_is_excluded():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: negative testing."""
    # The warning exists for what the rules MISSED: a value any enabled rule
    # covers is excluded, even when it repeats.
    rules = [_rule("FAKE-ACCOUNT-0001", name="name rule")]
    text = "Name: FAKE-ACCOUNT-0001. Then FAKE-ACCOUNT-0001 left again."
    warnings = assess([_seg(text)], [], rules, [], ResidualRiskOptions())
    assert not any(w.kind is ResidualWarningKind.PERSON_NAME for w in warnings), (
        "a value covered by an enabled rule must not be flagged"
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("negative_testing")
def test_disabled_rule_does_not_cover():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: negative testing."""
    # Only ENABLED rules exclude a value; a disabled rule leaves the value to
    # the warning. Use a pattern the person-name heuristic recognises.
    rules = [_rule("Fake Account", name="name rule", enabled=False)]
    text = "Name: Fake Account. Then Fake Account left again."
    warnings = assess([_seg(text)], [], rules, [], ResidualRiskOptions())
    assert any(w.kind is ResidualWarningKind.PERSON_NAME for w in warnings), (
        "a disabled rule must not exclude the value from the warning"
    )


# ---------------------------------------------------------------------------
# W1: reference-list values
# ---------------------------------------------------------------------------


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("equivalence_partitioning")
def test_reference_list_value_that_survives_is_flagged():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: equivalence partitioning."""
    text = "Contact synthetic@example.invalid or synthetic@example.invalid."
    warnings = assess(
        [_seg(text)],
        [],
        [],
        ["synthetic@example.invalid"],
        ResidualRiskOptions(),
    )
    hits = [w for w in warnings if w.kind is ResidualWarningKind.REFERENCE_LIST_VALUE]
    assert hits, "a surviving repeated reference-list value must be flagged"
    assert "synthetic@example.invalid" not in hits[0].message, (
        "the warning must never quote the flagged value: %r" % hits[0].message
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("negative_testing")
def test_reference_list_value_covered_by_rule_is_excluded():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: negative testing."""
    rules = [_rule("synthetic@example.invalid", name="email rule")]
    text = "Contact synthetic@example.invalid or synthetic@example.invalid."
    warnings = assess([_seg(text)], [], rules, ["synthetic@example.invalid"], ResidualRiskOptions())
    assert not any(w.kind is ResidualWarningKind.REFERENCE_LIST_VALUE for w in warnings), (
        "a reference value covered by an enabled rule must not be flagged"
    )


# ---------------------------------------------------------------------------
# W2: dates near redactions
# ---------------------------------------------------------------------------


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("equivalence_partitioning")
def test_date_in_same_sentence_as_tag_is_flagged():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: equivalence partitioning."""
    rules = [_rule(r"\b\d{2}/\d{2}/\d{4}\b", name="Invoice date", match_type="regex")]
    text = "On 12/03/2024 the [RDT-SSN-0001] was filed."
    warnings = assess(
        [_seg(text)], ["[RDT-SSN-0001]"], rules, [], ResidualRiskOptions()
    )
    assert any(w.kind is ResidualWarningKind.DATE_NEAR_REDACTION for w in warnings), (
        "an unredacted date sharing a sentence with a written tag must be flagged"
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("negative_testing")
def test_no_date_rule_produces_no_date_warning():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: negative testing."""
    # With no enabled date-classified rule, W2 never fires at all.
    text = "On 12/03/2024 the [RDT-SSN-0001] was filed."
    warnings = assess([_seg(text)], ["[RDT-SSN-0001]"], [], [], ResidualRiskOptions())
    assert not any(w.kind is ResidualWarningKind.DATE_NEAR_REDACTION for w in warnings), (
        "no date rule means no W2 warning, whatever the text holds"
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("boundary_value_analysis")
def test_date_far_from_any_tag_is_not_flagged():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: boundary value analysis."""
    # Two sentences: the date sits in the sentence AFTER the tagged one.
    rules = [_rule(r"\b\d{2}/\d{2}/\d{4}\b", name="Invoice date", match_type="regex")]
    text = "The [RDT-SSN-0001] was filed. It happened on 12/03/2024."
    warnings = assess(
        [_seg(text)], ["[RDT-SSN-0001]"], rules, [], ResidualRiskOptions()
    )
    assert not any(w.kind is ResidualWarningKind.DATE_NEAR_REDACTION for w in warnings), (
        "a date outside every tagged sentence must not be flagged"
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("equivalence_partitioning")
def test_date_rule_classified_by_label_not_name():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: equivalence partitioning."""
    # A rule whose name does not say "date" is not date-classified, so it
    # cannot trigger W2.
    rules = [_rule(r"\b\d{2}/\d{2}/\d{4}\b", name="Invoice metadata", match_type="regex")]
    text = "On 12/03/2024 the [RDT-SSN-0001] was filed."
    warnings = assess(
        [_seg(text)], ["[RDT-SSN-0001]"], rules, [], ResidualRiskOptions()
    )
    assert not any(w.kind is ResidualWarningKind.DATE_NEAR_REDACTION for w in warnings), (
        "only a rule named as a date rule counts for W2"
    )


# ---------------------------------------------------------------------------
# W3: low-confidence OCR - a documented engine difference
# ---------------------------------------------------------------------------


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("documented_engine_difference")
def test_w3_low_confidence_ocr_is_not_implemented_in_python():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: documented engine difference."""
    # The Python engine has no OCR, so W3 must never be emitted here. The
    # module docstring documents the difference from the Rust engine (fixed
    # floor 0.80).
    import redactify.residual as residual_module

    doc = residual_module.__doc__ or ""
    assert "OCR" in doc, "the module docstring must document the OCR difference"
    assert "0.80" in doc, "the docstring must record the Rust confidence floor of 0.80"
    assert "not implemented" in doc.lower(), (
        "the docstring must state that W3 is not implemented in Python"
    )
    warnings = assess([_seg("plain text")], [], [], [], ResidualRiskOptions())
    assert not any(
        w.kind is ResidualWarningKind.LOW_CONFIDENCE_OCR for w in warnings
    ), "the Python engine must never emit a low-confidence OCR warning"


# ---------------------------------------------------------------------------
# Toggle, message discipline and ordering
# ---------------------------------------------------------------------------


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("negative_testing")
def test_toggle_silences_every_warning():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: negative testing."""
    opts = ResidualRiskOptions(enabled=False)
    warnings = assess(
        [_seg("Name: FAKE-ACCOUNT-0001. Then FAKE-ACCOUNT-0001 left again.")],
        ["[RDT-SSN-0001]"],
        [_rule(r"\b\d{2}/\d{2}/\d{4}\b", name="Invoice date", match_type="regex")],
        ["FAKE-ACCOUNT-0001"],
        opts,
    )
    assert warnings == [], "the settings toggle must silence the whole pass"


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("security_review")
def test_a_warning_never_quotes_the_value():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: security review."""
    # Messages are persisted, so they name the kind, the location and a count
    # only - never the value that was flagged.
    text = "Name: FAKE-ACCOUNT-0001. Then FAKE-ACCOUNT-0001 left again."
    warnings = assess([_seg(text)], [], [], ["FAKE-ACCOUNT-0001"], ResidualRiskOptions())
    assert warnings, "the scenario must produce warnings to inspect"
    for warning in warnings:
        assert "FAKE-ACCOUNT-0001" not in warning.message, (
            "a warning must not quote the value: %r" % warning.message
        )
        assert warning.location, "every warning carries its location"


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("determinism_check")
def test_ordering_is_deterministic_w1_before_w2():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: determinism check."""
    rules = [_rule(r"\b\d{2}/\d{2}/\d{4}\b", name="Invoice date", match_type="regex")]
    segments = [
            _seg("Name: Fake Account. Then Fake Account left again.", location="page 1"),
        _seg("On 12/03/2024 the [RDT-SSN-0001] was filed.", location="page 2"),
    ]
    first = assess(segments, ["[RDT-SSN-0001]"], rules, [], ResidualRiskOptions())
    second = assess(segments, ["[RDT-SSN-0001]"], rules, [], ResidualRiskOptions())
    assert first == second, "the same document must always produce the same list"
    kinds = [w.kind for w in first]
    w1_index = kinds.index(ResidualWarningKind.PERSON_NAME)
    w2_index = kinds.index(ResidualWarningKind.DATE_NEAR_REDACTION)
    assert w1_index < w2_index, "W1 warnings come before W2 warnings"


# ---------------------------------------------------------------------------
# Engine wiring
# ---------------------------------------------------------------------------


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("integration_test")
def test_engine_appends_residual_warnings_to_result(tmp_path: Path):
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: integration test."""
    source = tmp_path / "doc.txt"
    source.write_text("Name: Fake Account. Then Fake Account left again.", encoding="utf-8")
    output = tmp_path / "out.txt"
    result = redact(str(source), str(output), {"rules": [], "replacement_mode": "fixed"})
    assert result["success"] is True, result.get("error")
    assert any("name-like value" in w for w in result["warnings"]), (
        "the redact result must carry the residual warnings; got %r" % (result["warnings"],)
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("integration_test")
def test_engine_job_spec_toggle_disables_residual_warnings(tmp_path: Path):
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: integration test."""
    source = tmp_path / "doc.txt"
    source.write_text("Name: Fake Account. Then Fake Account left again.", encoding="utf-8")
    output = tmp_path / "out.txt"
    result = redact(
        str(source),
        str(output),
        {"rules": [], "replacement_mode": "fixed", "residual_warnings_enabled": False},
    )
    assert result["success"] is True, result.get("error")
    assert not any("name-like value" in w for w in result["warnings"]), (
        "the settings toggle must silence the pass through the engine too"
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("integration_test")
def test_engine_w2_fires_through_the_command_path(tmp_path: Path):
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: integration test."""
    # The date rule redacts only the word after the date (value_group 2), so
    # the date itself survives in the same sentence as the written tag.
    source = tmp_path / "doc.txt"
    source.write_text("The 12/03/2024 appointment was confirmed.", encoding="utf-8")
    output = tmp_path / "out.txt"
    job = {
        "rules": [
            {
                "id": "r-date",
                "name": "Invoice date",
                "pattern": r"(\d{2}/\d{2}/\d{4}) appointment",
                "match_type": "regex",
                "case_sensitive": False,
                "enabled": True,
                "category": "custom",
                "priority": 0,
                "value_group": 2,
            }
        ],
        "replacement_mode": "fixed",
        "verify": False,
    }
    result = redact(str(source), str(output), job)
    assert result["success"] is True, result.get("error")
    assert any("shares a sentence with a redaction" in w for w in result["warnings"]), (
        "W2 must fire through the engine when a date survives next to a tag; "
        "got %r" % (result["warnings"],)
    )


@pytest.mark.requirement("OUTPUT_VALIDATION")
@pytest.mark.technique("boundary_value_analysis")
def test_job_spec_residual_keys_tolerant_and_clamped():
    """REQ: TRD 1.4 s59.7. Level: unit. Technique: boundary value analysis."""
    spec = parse_job_spec({})
    assert spec.residual_warnings_enabled is True, "the pass defaults to on"
    assert spec.residual_name_threshold == 2, "the default person threshold is 2"

    spec = parse_job_spec(
        {"residual_warnings_enabled": False, "residual_name_threshold": 5}
    )
    assert spec.residual_warnings_enabled is False
    assert spec.residual_name_threshold == 5

    # A threshold below 1 is clamped to 1, mirroring the Rust request parsing.
    spec = parse_job_spec({"residual_name_threshold": 0})
    assert spec.residual_name_threshold == 1

    # An unusable value is tolerated and leaves the default in place.
    spec = parse_job_spec({"residual_name_threshold": "not-a-number"})
    assert spec.residual_name_threshold == 2