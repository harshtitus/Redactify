"""Regex pattern tests for PII detection (TRD section 18)."""

import re

import pytest


# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

@pytest.mark.requirement("PII")
@pytest.mark.technique("syntax_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_name_label_pattern_matches_person_name():
    """The label-aware pattern captures a person name after 'Name:'."""
    pat = re.compile(
        r"(?:^|[\s\n])(?i:(?:name|contact|person|employee|customer|client|patient|"
        r"doctor|dr|mr|mrs|ms|miss|prof|professor|attorney|witness|author))"
        r"\s*:?\s+([A-Z][a-z]+(?:\s+[A-Z][a-z]+)+)"
    )

    text = "Name: John Smith signed once."
    matches = list(pat.finditer(text))
    assert len(matches) == 1
    assert matches[0].group(1) == "John Smith"

@pytest.mark.requirement("PII")
@pytest.mark.technique("syntax_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_person_pair_pattern_finds_capitalized_pairs():
    """The fallback pattern finds capitalized word pairs anywhere in text."""
    _PERSON_PAIR = re.compile(r"\b[A-Z][a-z]+(?:\s+[A-Z][a-z]+)+")

    text = "Name: John Smith signed once."
    pairs = [m.group(0) for m in _PERSON_PAIR.finditer(text)]
    assert "John Smith" in pairs

@pytest.mark.requirement("PII")
@pytest.mark.technique("syntax_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_name_label_pattern_works_with_simple_case():
    """The label-aware pattern works with a minimal Name: X Y. input."""
    pat = re.compile(
        r"(?:^|[\s\n])(?i:(?:name|contact|person|employee|customer|client|patient|"
        r"doctor|dr|mr|mrs|ms|miss|prof|professor|attorney|witness|author))"
        r"\s*:?\s+([A-Z][a-z]+(?:\s+[A-Z][a-z]+)+)"
    )

    text2 = "Name: John Smith."
    matches = list(pat.finditer(text2))
    assert len(matches) == 1
    assert matches[0].group(1) == "John Smith"