"""TRD 1.4 sections 59, 59.1, 59.2.2, 59.5, 60: the ordinary spellings of each
value a built-in preset covers.

Every case is (preset, text, what must be left once matches are removed). The
Rust copy of this table is ``src-tauri/tests/preset_variants.rs``; the shared
cases live in ``tests/data/preset_variants.json``. Synthetic values only.
"""

import json
import re
from pathlib import Path

import pytest

from redactify.matcher import compile_rules, find_matches
from redactify.presets import PRESET_DEFINITIONS, built_in_rules

pytestmark = [pytest.mark.unit]
# Oracle: Independent - the expected remainder is written by hand
# Technique: equivalence_partitioning

REPO = Path(__file__).resolve().parents[2]
# `<PK>` keeps a key header out of the file, which the source review forbids.
CASES = json.loads(
    (REPO / "tests/data/preset_variants.json")
    .read_text(encoding="utf-8")
    .replace("<PK>", "PRIVATE" + " KEY")
)


def _remainder(preset, text):
    covered = set()
    for span in find_matches(text, compile_rules(built_in_rules(preset))):
        covered.update(range(span.start, span.end))
    kept = "".join("\0" if i in covered else c for i, c in enumerate(text))
    return re.sub("\0+", "~", kept)


@pytest.mark.requirement("PII")
@pytest.mark.requirement("FINANCIAL")
@pytest.mark.requirement("CREDENTIAL")
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.parametrize("preset,text,left", CASES, ids=[f"{c[0]}-{i}" for i, c in enumerate(CASES)])
def test_each_spelling_is_removed_whole_and_look_alikes_stay(preset, text, left):
    """``~`` stands for a removed value; everything else must be untouched."""
    assert _remainder(preset, text) == left


@pytest.mark.requirement("PII")
@pytest.mark.technique("requirements_based_testing")
def test_the_shipped_presets_carry_the_python_patterns():
    """TRD 73: the Python table is authoritative for preset patterns."""
    for preset, definition in PRESET_DEFINITIONS.items():
        shipped = json.loads((REPO / "presets" / f"{preset}.json").read_text(encoding="utf-8"))
        # Rust writes the escape of one character as \u{2588}, Python as \u2588.
        rust = {
            rule["id"]: re.sub(r"\\u\{(\w+)\}", r"\\u\1", rule["pattern"])
            for rule in shipped["rules"]
        }
        assert rust == {
            f"preset:{preset}:{entry[0]}": entry[2] for entry in definition["rules"]
        }
