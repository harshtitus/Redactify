"""Residual-risk warnings (TRD 1.4 section 59.7) - Python reference engine.

This module mirrors the Rust implementation in
``src-tauri/src/engine/residual.rs``: deterministic checks over the REDACTED
text that flag what the rules may have missed. Every warning is
informational: it never blocks the job and never quotes the flagged value -
it names the kind, the location and a count, so a warning can be persisted
in a recovery container without becoming a second copy of the text it flags.

* **W1 person names** - values that look like person names (a deterministic
  two-consecutive-capitalised-words heuristic, the Python stand-in for the
  Rust section 59.3 candidate detector, which has no Python equivalent) and
  user reference-list values that survive redaction and repeat at least a
  configurable number of times. A candidate found via a "Name: " style label
  context counts even when it occurs once; bare capitalised pairs need
  ``person_threshold`` occurrences. Values an enabled rule already covers
  are excluded: the warning is for what the rules MISSED.
* **W2 dates near redactions** - a surviving match of an enabled
  date-classified rule (rule name contains "date", case-insensitive) inside
  the same sentence as a written tag. If no date rule is enabled, W2 never
  fires.
* **W3 low-confidence OCR** - NOT implemented in Python. The Python engine
  has no OCR at all, so there are no confidence readings to assess. The
  Rust engine implements W3 over OCR words read below a fixed 0.80
  confidence floor; the ``LOW_CONFIDENCE_OCR`` kind is defined here for
  parity but is never emitted by the Python engine.

Warnings come back in a fixed order (W1 per segment, then W2) so the same
document always produces the same list. The module imports nothing from the
network: the engine is offline by requirement.
"""

from __future__ import annotations

import enum
import re
from dataclasses import dataclass
from typing import Any, Dict, List, Optional, Sequence

from .matcher import compile_rules, find_matches
from .models import RedactionRule, MatchType

__all__ = [
    "ResidualWarning",
    "ResidualWarningKind",
    "ResidualRiskOptions",
    "SegmentInput",
    "assess",
    "describe_location",
]


class ResidualWarningKind(str, enum.Enum):
    """The kind of residual risk a warning describes (Rust parity names)."""

    #: A person-shaped value the enabled rules did not cover (W1).
    PERSON_NAME = "person_name"
    #: A reference-list value that survived redaction (W1).
    REFERENCE_LIST_VALUE = "reference_list_value"
    #: An unredacted date in the same sentence as a redaction (W2).
    DATE_NEAR_REDACTION = "date_near_redaction"
    #: OCR text read below the confidence floor (W3, Rust only - never
    #: emitted by the Python engine, which has no OCR).
    LOW_CONFIDENCE_OCR = "low_confidence_ocr"


@dataclass(frozen=True)
class ResidualWarning:
    """One residual-risk warning. The message never quotes the value."""

    kind: ResidualWarningKind
    message: str
    location: str


@dataclass(frozen=True)
class SegmentInput:
    """One redacted segment, as the residual pass sees it.

    ``replaced_text`` is the text as it was WRITTEN to the output: tags in
    place of values. ``location`` is a short human-readable string such as
    ``page 3`` or ``paragraph 5``.
    """

    segment_id: str
    location: str
    replaced_text: str


@dataclass
class ResidualRiskOptions:
    """How the residual-risk pass runs (Rust ``ResidualRiskOptions``)."""

    #: The settings toggle (section 59.7): warnings can be switched off.
    enabled: bool = True
    #: W1: a surviving person candidate must repeat at least this many times.
    person_threshold: int = 2
    #: W3: the fixed OCR confidence floor (Rust only; kept for parity).
    ocr_confidence_floor: float = 0.80


# ---------------------------------------------------------------------------
# Person-name heuristic (Python stand-in for the Rust candidate detector)
# ---------------------------------------------------------------------------

#: Two or more consecutive capitalised words - the deterministic shape the
#: owner decision prescribes as the Python stand-in for the Rust section 59.3
#: person candidate detector.
_PERSON_PAIR = re.compile(r"\b[A-Z][a-z]+(?:\s+[A-Z][a-z]+)+")

#: A "Name: " style label in front of a capitalised run. The label is matched
#: case-insensitively via (?i:...); the captured value is validated as
#: capitalised because the (?i) flag only applies to the label group.
_LABELLED_NAME = re.compile(
    r"(?:^|[\s\n])(?i:(?:name|contact|person|employee|customer|client|patient|"
    r"doctor|dr|mr|mrs|ms|miss|prof|professor|attorney|witness|author))"
    r"\s*:?\s+([A-Z][a-z]+(?:\s+[A-Z][a-z]+)+)"
)

_CAPITALISED_WORD = re.compile(r"[A-Z][a-z]+")


def _labelled_candidates(text: str) -> List[str]:
    """Capitalised runs introduced by a name-style label, in text order."""
    found: List[str] = []
    seen = set()
    for match in _LABELLED_NAME.finditer(text):
        value = match.group(1)
        if not all(_CAPITALISED_WORD.fullmatch(word) for word in value.split()):
            continue
        if value not in seen:
            seen.add(value)
            found.append(value)
    return found


def _person_candidates(text: str) -> List[str]:
    """Every capitalised pair or run in the text, in text order, deduplicated."""
    found: List[str] = []
    seen = set()
    for match in _PERSON_PAIR.finditer(text):
        value = match.group(0)
        if value not in seen:
            seen.add(value)
            found.append(value)
    return found


def count_whole_word(text: str, value: str) -> int:
    """Case-insensitive whole-word occurrence count.

    Mirrors the Rust helper (and the Python reference-list matcher) so both
    engines count the same way: a hit only counts when the characters either
    side are not alphanumeric.
    """
    lowered = text.lower()
    needle = value.strip().lower()
    if not needle:
        return 0
    count = 0
    from_index = 0
    while True:
        found = lowered.find(needle, from_index)
        if found < 0:
            break
        start = found
        end = start + len(needle)
        before_ok = start == 0 or not lowered[start - 1].isalnum()
        after_ok = end >= len(lowered) or not lowered[end].isalnum()
        if before_ok and after_ok:
            count += 1
        from_index = end
    return count


def sentences(text: str) -> List[str]:
    """Split into sentences the way the Rust check does.

    A sentence is a line, or a run ended by ``.``, ``!`` or ``?`` followed by
    whitespace or the end of the text. Abbreviation-heavy sentences may split
    early, which only makes the check MORE sensitive, never less.
    """
    out: List[str] = []
    start = 0
    length = len(text)
    for index, char in enumerate(text):
        if char in ".!?":
            nxt = text[index + 1] if index + 1 < length else ""
            ends = nxt == "" or nxt in " \t\r\n\x0b\x0c"
        elif char == "\n":
            ends = True
        else:
            continue
        if ends:
            sentence = text[start:index + 1]
            if sentence.strip():
                out.append(sentence)
            start = index + 1
    if start < length and text[start:].strip():
        out.append(text[start:])
    return out


def _covered_by_rules(value: str, compiled) -> bool:
    """Is the value already covered by an enabled rule?

    The value is run through the same matcher the job used: any match at all
    means the rule machinery owns this value, so its survival is not a missed
    detection the warning exists to name. ``compile_rules`` drops disabled
    rules, which is what makes the enabled-only semantics.
    """
    return bool(find_matches(value, compiled))


def _date_rules(rules: Sequence[RedactionRule]) -> List[RedactionRule]:
    """Every enabled rule the user classified as a date rule.

    A rule is date-classified when its name names a date. The Python
    ``RedactionRule`` carries no label field (the Rust check also accepts a
    label), so the name is the only signal here.
    """
    return [
        rule
        for rule in rules
        if rule.enabled and "date" in rule.name.lower()
    ]


def _date_patterns_for_w2(rules: Sequence[RedactionRule]) -> List[re.Pattern]:
    """Compile patterns for W2 that match the unredacted date portions.

    For rules with ``value_group``, the redacted portion is the nominated
    capture group; the date is typically in group 1. We compile a pattern
    that matches group 1 (or the full pattern if no value_group) so it can
    find the surviving date in the redacted text.
    """
    patterns: List[re.Pattern] = []
    for rule in rules:
        if rule.match_type is not MatchType.REGEX:
            continue
        if not rule.pattern:
            continue
        flags = re.MULTILINE
        if not rule.case_sensitive:
            flags |= re.IGNORECASE
        try:
            pattern = re.compile(rule.pattern, flags)
        except re.error:
            continue

        # If the rule uses value_group, we want to match the non-redacted
        # groups (especially group 1, the date). Create a pattern that
        # matches just group 1 by using a lookahead/lookbehind approach,
        # or simply use the first capture group's pattern.
        # For simplicity and robustness, we extract the first capture group
        # pattern from the regex source.
        if rule.value_group and rule.value_group > 1:
            # Try to extract the first capture group pattern
            group1_pattern = _extract_first_capture_group(r"" + rule.pattern)
            if group1_pattern:
                try:
                    patterns.append(re.compile(group1_pattern, flags))
                    continue
                except re.error:
                    pass
        # Fallback: use the full pattern (works for rules without value_group)
        patterns.append(pattern)
    return patterns


def _extract_first_capture_group(pattern: str) -> Optional[str]:
    """Extract the first capture group's pattern from a regex.

    This is a best-effort heuristic for patterns like ``(\\d{2}/\\d{2}/\\d{4}) appointment``.
    Returns the pattern inside the first unescaped ``(...)`` that is not a
    non-capturing group.
    """
    # Find the first capturing group (not (?:...), (?=...), (?!...), etc.)
    depth = 0
    in_escape = False
    group_start = -1
    for i, ch in enumerate(pattern):
        if in_escape:
            in_escape = False
            continue
        if ch == '\\':
            in_escape = True
            continue
        if ch == '(':
            if depth == 0:
                # Check if this is a non-capturing group
                if i + 2 < len(pattern) and pattern[i+1] == '?':
                    # Non-capturing group, skip to matching )
                    depth = 1
                    continue
                group_start = i
            depth += 1
        elif ch == ')':
            if depth > 0:
                depth -= 1
                if depth == 0 and group_start >= 0:
                    # Return the content of the first capturing group
                    return pattern[group_start + 1:i]
    return None


# ---------------------------------------------------------------------------
# Location rendering
# ---------------------------------------------------------------------------


def describe_location(location: Dict[str, Any]) -> str:
    """A short human-readable location for a warning ("page 3").

    Mirrors the Rust ``describe_location`` for the location dictionaries the
    Python adapters build. Warnings are persisted, so the text is fixed and
    never carries a value. Unknown shapes return an empty string so the
    caller can fall back to the segment id.
    """
    kind = str(location.get("kind", ""))
    if kind == "text_offset":
        if "start" in location:
            return f"text offset {location['start']}"
        if "line" in location:
            return f"line {location['line']}"
        return ""
    if kind == "pdf":
        return f"page {location.get('page', '?')}"
    if kind == "spreadsheet":
        sheet = location.get("sheet", "?")
        if "cell" in location:
            return f"sheet {sheet} cell {location['cell']}"
        if "row" in location and "column" in location:
            return f"sheet {sheet} row {location['row']} column {location['column']}"
        if location.get("comment"):
            return f"sheet {sheet} comment"
        return f"sheet {sheet}"
    if kind == "word":
        # DOCX segment ids are "p0", "p1", ...; paragraphs read 1-based.
        segment = str(location.get("segment", ""))
        digits = "".join(ch for ch in segment if ch.isdigit())
        return f"paragraph {int(digits) + 1}" if digits else "paragraph"
    if kind == "powerpoint":
        return f"slide {location.get('slide', '?')}"
    if kind == "image":
        return "image"
    return ""


# ---------------------------------------------------------------------------
# Assessment
# ---------------------------------------------------------------------------


def assess(
    segments: Sequence[SegmentInput],
    written_tags: Sequence[str],
    rules: Sequence[RedactionRule],
    reference_values: Sequence[str],
    opts: Optional[ResidualRiskOptions] = None,
    context: Any = None,
) -> List[ResidualWarning]:
    """Assess the redacted output and return the residual-risk warnings.

    The order is fixed (W1 per segment, then W2) so the same document always
    produces the same list: the warnings are persisted, and a stable order is
    what makes two runs comparable. ``context`` is an optional job context
    whose ``check()`` is honoured between segments, mirroring the Rust
    cancellation checks.
    """
    options = opts if opts is not None else ResidualRiskOptions()
    if not options.enabled:
        return []

    warnings: List[ResidualWarning] = []
    compiled = compile_rules(rules)
    threshold = max(options.person_threshold, 1)

    # W1: surviving person candidates and reference-list values, per segment.
    for segment in segments:
        if context is not None:
            context.check()
        text = segment.replaced_text
        location = segment.location

        # Collect all person candidates: labelled (from "Name: ..." etc.) and
        # plain capitalised pairs.  Deduplicate by the exact string value.
        labelled = _labelled_candidates(text)
        plain = _person_candidates(text)
        all_candidates: List[str] = []
        seen_candidates: set = set()
        for src in (labelled, plain):
            for v in src:
                if v not in seen_candidates:
                    seen_candidates.add(v)
                    all_candidates.append(v)

        for value in all_candidates:
            # The warning is about repetition, so the value is recounted in
            # the redacted text itself.  A label-context candidate counts even
            # when it occurs once (owner decision); bare capitalised pairs need
            # the threshold.
            occurrences = count_whole_word(text, value)
            # If the candidate was found via a label context, a single
            # occurrence satisfies the threshold; otherwise need >= threshold.
            is_label_ctx = value in set(labelled)
            if not is_label_ctx and occurrences < threshold:
                continue
            if _covered_by_rules(value, compiled):
                continue
            warnings.append(
                ResidualWarning(
                    kind=ResidualWarningKind.PERSON_NAME,
                    message=(
                        f"the name-like value at {location} appears {occurrences} "
                        f"times but is not covered by any enabled rule; review "
                        f"whether it must be redacted"
                    ),
                    location=location,
                )
            )

        for value in reference_values:
            if not value.strip():
                continue
            count = count_whole_word(text, value)
            if count >= threshold and not _covered_by_rules(value, compiled):
                warnings.append(
                    ResidualWarning(
                        kind=ResidualWarningKind.REFERENCE_LIST_VALUE,
                        message=(
                            f"a reference-list value appears {count} times at "
                            f"{location} and is not covered by any enabled rule; "
                            f"review whether it must be redacted"
                        ),
                        location=location,
                    )
                )

    # W2: an unredacted date in the same sentence as a written tag.
    dates = _date_rules(rules)
    if dates and written_tags:
        date_patterns = _date_patterns_for_w2(dates)
        for segment in segments:
            if context is not None:
                context.check()
            for sentence in sentences(segment.replaced_text):
                if not any(tag in sentence for tag in written_tags):
                    continue
                # Check if any date pattern matches in this sentence
                has_date = any(pattern.search(sentence) for pattern in date_patterns)
                if has_date:
                    warnings.append(
                        ResidualWarning(
                            kind=ResidualWarningKind.DATE_NEAR_REDACTION,
                            message=(
                                f"an unredacted date shares a sentence with a "
                                f"redaction at {segment.location}; dates next to "
                                f"redacted values can re-identify them"
                            ),
                            location=segment.location,
                        )
                        )

    return warnings