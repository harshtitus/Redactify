"""Preset portability between the two engines (PRD FR-015, decision D-a).

The desktop application stores custom presets in Rust and can export one as a
JSON file. This suite pins the file schema against the Python engine: a preset
the Rust side exported must parse into the Python rule model with its matching
behaviour intact, so an exported preset is portable, not desktop-only.
"""

import json

import pytest

from redactify.models import MatchType, RedactionRule

pytestmark = [pytest.mark.unit]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

# The exact payload `export_custom_preset` writes: serde's field names, the
# schema marker and the kind tag.
EXPORT_PAYLOAD = {
    "schema": 1,
    "kind": "redactify-preset",
    "name": "Travelling",
    "rules": [
        {
            "id": "r1",
            "name": "total",
            "pattern": "total",
            "match_type": "literal",
            "case_sensitive": False,
            "whole_word": False,
            "enabled": True,
            "replacement": None,
            "category": "custom",
            "priority": 0,
            "confidence": None,
            "label": "DOC",
        },
        {
            "id": "r2",
            "name": "ssn",
            "pattern": r"FAKE_SSN_123-45-6789",
            "match_type": "regex",
            "case_sensitive": True,
            "whole_word": True,
            "enabled": True,
            "replacement": None,
            "category": "pii",
            "priority": 0,
            "confidence": None,
            "label": None,
        },
    ],
}


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
def test_an_exported_preset_parses_into_python_rules():
    payload = json.loads(json.dumps(EXPORT_PAYLOAD))
    assert payload["kind"] == "redactify-preset"
    assert payload["schema"] == 1

    rules = [RedactionRule.from_dict(rule) for rule in payload["rules"]]

    assert [rule.id for rule in rules] == ["r1", "r2"]
    assert [rule.pattern for rule in rules] == ["total", r"FAKE_SSN_123-45-6789"]
    assert rules[0].match_type is MatchType.LITERAL
    assert rules[1].match_type is MatchType.REGEX
    assert rules[1].case_sensitive is True
    assert rules[1].whole_word is True


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
def test_an_exported_preset_round_trips_through_the_job_schema():
    """The parsed rules feed the engine's job schema unchanged."""
    payload = json.loads(json.dumps(EXPORT_PAYLOAD))
    rules = [RedactionRule.from_dict(rule) for rule in payload["rules"]]

    job_rules = [rule.to_dict() for rule in rules]

    assert job_rules[0]["pattern"] == "total"
    assert job_rules[1]["match_type"] == "regex"
    assert job_rules[1]["case_sensitive"] is True
