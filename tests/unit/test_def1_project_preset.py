"""DEF-1 option A (D-118): the Project preset, Python reference side.

Requirement: TRD 1.4 sections 15 and 59.5.
Technique: equivalence_partitioning
Oracle: Independent - matched substrings compared with hand-written expectations
Synthetic data: synthetic project names and codes only
"""

import re

import pytest

from redactify.presets import built_in_rules, is_protected

pytestmark = pytest.mark.unit


def _found(text):
    out = []
    for rule in built_in_rules("project"):
        out.extend(m.group(0) for m in re.finditer(rule.pattern, text))
    return sorted(out)


@pytest.mark.requirement("PROJECT")
@pytest.mark.technique("equivalence_partitioning")
def test_project_names_and_codes_are_found():
    text = "Project Alpha starts; PRJ-1234 and PROJ-077 follow Project Nimbus2."
    assert _found(text) == sorted(["Project Alpha", "PRJ-1234", "PROJ-077", "Project Nimbus2"])


@pytest.mark.requirement("PROJECT")
@pytest.mark.technique("error_guessing")
def test_role_and_document_words_are_not_projects():
    assert _found("The Project Manager sent the Project Plan; project alpha; PRJ-12; XPRJ-1234.") == []


@pytest.mark.requirement("PROJECT")
@pytest.mark.technique("requirements_based_testing")
def test_project_preset_is_protected_and_categorised():
    assert is_protected("project")
    assert {rule.category.value for rule in built_in_rules("project")} == {"project"}
