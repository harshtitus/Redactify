"""Reference lists for one redaction job (CONOPS section 6.5, owner D-B A).

A reference list is a user-supplied set of sensitive values - employees,
customers, projects, stakeholders - matched verbatim during detection.

Owner decision D-B A: a reference list is held IN MEMORY for the lifetime of
one job and is NEVER persisted. Nothing here touches the filesystem beyond
reading the list the user supplies in the job request; there is no save path,
no cache file and no configuration entry, so no reference value can survive
the process or reach the recovery container (which stays value-only in its
authenticated payload).

The list is matched case-sensitively by exact text. A value that also matches
a regex rule is deduplicated by the overlap resolver, which already keeps the
highest-priority span (redactify/matcher.py resolve_overlaps).
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Dict, FrozenSet, Iterable, List, Sequence

from .models import MatchType, RedactionRule, RuleCategory

#: Hard ceiling on the number of values one reference list may hold. A list is
#: user-supplied data; without a bound, an oversized list could exhaust memory
#: during matching (CONOPS section 9: bounded parsing of untrusted input).
MAX_REFERENCE_VALUES = 100_000

#: Hard ceiling on the length of one reference value.
MAX_REFERENCE_VALUE_LEN = 512


@dataclass(frozen=True)
class ReferenceList:
    """One named, in-memory reference list for a single job."""

    name: str
    values: FrozenSet[str]

    def __post_init__(self) -> None:
        if not self.name or not self.name.strip():
            raise ValueError("a reference list must have a name")
        if len(self.values) > MAX_REFERENCE_VALUES:
            raise ValueError(
                f"reference list holds {len(self.values)} values, "
                f"which exceeds the {MAX_REFERENCE_VALUES} value limit"
            )
        for value in self.values:
            if not value:
                raise ValueError("reference values must be non-empty")
            if len(value) > MAX_REFERENCE_VALUE_LEN:
                raise ValueError(
                    f"a reference value exceeds the {MAX_REFERENCE_VALUE_LEN} "
                    "character limit"
                )


def load_reference_list(name: str, values: Iterable[str]) -> ReferenceList:
    """Load a reference list for the current job, in memory only.

    There is deliberately no path argument and no persistence: the caller
    passes the values it read from the user's job request, and the returned
    object lives only as long as the job holds it.
    """
    unique = frozenset(value for value in values if value)
    return ReferenceList(name=name, values=unique)


def reference_list_matches(
    lists: Sequence[ReferenceList],
    text: str,
) -> List[RedactionRule]:
    """Build literal rules from the job's reference lists for this segment.

    Each distinct value becomes one literal rule so the existing matcher,
    overlap resolver and labelled-tag machinery handle it unchanged; nothing
    new runs inside the matching loop. The rules are rebuilt per job and never
    stored.
    """
    seen: Dict[str, RedactionRule] = {}
    for reference in lists:
        # DEV-26 (D-107): the id is the value's position in this list's sorted
        # values. Deterministic across runs (the salted ``hash()`` was not),
        # and never computed from the value itself.
        for position, value in enumerate(sorted(reference.values)):
            if value in seen or value not in text:
                continue
            # No label kwarg: the Python RedactionRule carries no label field
            # (labelling is derived at replacement time), so the tagged output
            # comes from the matcher's own machinery.
            seen[value] = RedactionRule(
                id=f"reference:{reference.name}:{position:08d}",
                name=f"Reference value in {reference.name}",
                pattern=value,
                match_type=MatchType.LITERAL,
                case_sensitive=True,
                whole_word=False,
                category=RuleCategory.CUSTOM,
            )
    return list(seen.values())
