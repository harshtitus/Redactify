"""Rule matching, regex hardening, overlap resolution and replacement.

This is the format-independent half of the engine (TRD architectural principle
6: "Matching logic must be independent of document format"). A format adapter
extracts text segments and hands them here; it gets back resolved, non
overlapping spans with their replacement text.

Security notes
--------------
* User-supplied regex is validated with ``re`` (so the accepted grammar is the
  standard library's). Python's ``re`` cannot be interrupted mid-match, so a
  pattern whose parse tree can backtrack badly (a repeat over something
  variable, an alternation inside a repeat, two unbounded repeats in a row;
  see ``_looks_catastrophic``) is executed with the third-party ``regex``
  module instead, whose ``timeout=`` aborts the match at the wall-clock
  budget (TRD 19: "prevent unbounded execution"). Every other pattern keeps
  using ``re``, which is faster and has no known slow path on plain literals.
  A pattern that exceeds the budget fails the job closed with a
  ``ResourceLimitError``; it is never skipped silently, because a skipped rule
  leaves the sensitive value it was written to remove in the document.
  Residual risk: a pattern the classifier does not flag runs on ``re`` with no
  hard bound; the check after each rule only reports the overrun.
* Matches never re-scan replacement text (RED: "replacement must not trigger
  additional rules").
* Overlaps resolve deterministically per TRD section 17.
"""

from __future__ import annotations

import bisect
import re
import time
import unicodedata
from dataclasses import dataclass, replace
from typing import Iterable, Iterator, List, Optional, Sequence, Tuple, Union

import regex

try:  # Python 3.11+
    import re._constants as _sre_const
    import re._parser as _sre_parse
except ImportError:  # pragma: no cover - Python 3.8-3.10
    import sre_constants as _sre_const
    import sre_parse as _sre_parse

from .errors import RegexError, ResourceLimitError
from .models import MatchType, RedactionRule
from .presets import (
    UNVALIDATED_CONFIDENCE,
    VALIDATED_CONFIDENCE,
    VALIDATORS,
    uses_value_group,
    validator_for,
)



# Practical limits (TRD section 18: pattern size limits, input size limits).
MAX_PATTERN_LENGTH = 4_096
MAX_MATCH_BUDGET_SECONDS = 1.5
MAX_MATCHES_PER_SEGMENT = 200_000

# Literal rules and ordinary regex rules compile to a ``re`` pattern. A regex
# rule whose shape can backtrack badly compiles to a ``regex`` pattern so the
# match can be timed out.
CompiledPattern = Union[re.Pattern, "regex.Pattern"]

_REPEATS = (_sre_const.MAX_REPEAT, _sre_const.MIN_REPEAT)
_UNBOUNDED = _sre_const.MAXREPEAT


@dataclass(frozen=True)
class Span:
    """A resolved, non-overlapping redaction span within one segment."""

    start: int
    end: int
    rule: RedactionRule
    text: str
    replacement: str
    confidence: float
    page: Optional[int] = None


# ---------------------------------------------------------------------------
# Regex compilation
# ---------------------------------------------------------------------------


def _children(op, av) -> List:
    """Sub-patterns nested directly inside one parsed node."""
    if op in _REPEATS:
        return [av[2]]
    if op is _sre_const.SUBPATTERN:
        return [av[-1]]
    if op is _sre_const.BRANCH:
        return list(av[1])
    if op in (_sre_const.ASSERT, _sre_const.ASSERT_NOT):
        return [av[1]]
    if op is _sre_const.GROUPREF_EXISTS:
        return [x for x in av[1:] if x is not None]
    if hasattr(_sre_const, "ATOMIC_GROUP") and op is _sre_const.ATOMIC_GROUP:
        return [av]
    if hasattr(_sre_const, "POSSESSIVE_REPEAT") and op is _sre_const.POSSESSIVE_REPEAT:
        return [av[2]]
    return []


def _is_variable(sub) -> bool:
    """True if ``sub`` can match strings of more than one length or shape."""
    for op, av in sub:
        if op is _sre_const.BRANCH:
            return True
        if op in _REPEATS and av[0] != av[1]:
            return True
        if any(_is_variable(child) for child in _children(op, av)):
            return True
    return False


def _risky(sub) -> bool:
    """Walk a parse tree for shapes that can backtrack catastrophically."""
    unbounded_run = 0
    for op, av in sub:
        if op in _REPEATS:
            _lo, hi, body = av
            if hi > 1 and _is_variable(body):
                return True  # (a+)+  (a|aa)*  (.*a){12}
            unbounded_run = unbounded_run + 1 if hi == _UNBOUNDED else 0
            if unbounded_run >= 2:
                return True  # \d+\d+  a*a*  (polynomial)
        else:
            unbounded_run = 0
        if any(_risky(child) for child in _children(op, av)):
            return True
    return False


def _looks_catastrophic(pattern: str) -> bool:
    """Return True if ``pattern`` has a shape prone to catastrophic backtracking.

    A hit does *not* make the pattern invalid and does not skip the rule: it
    routes the pattern to the ``regex`` engine, which can time the match out
    (RED-REGEX-003 requires bounded execution, not refusal). The check is
    deliberately over-inclusive: ``(foo|bar)+`` is flagged too, which only
    costs a different matcher, not a rejection. A pattern that does not parse
    is reported as not flagged; ``compile_rule`` rejects it separately.
    """
    try:
        return _risky(_sre_parse.parse(pattern))
    except (re.error, RecursionError):
        return False


def _needs_unicode_case_folding(pattern: str) -> bool:
    """Return True if a literal pattern contains non-ASCII cased characters.

    Case folding of accented text is locale-dependent, and a user typing
    ``café`` cannot reasonably be expected to know whether the document holds
    ``café`` or ``Café``. RED-009 therefore requires a non-ASCII literal to
    match case-insensitively, while RED-005 requires an ASCII literal to honour
    ``case_sensitive`` exactly. Both are satisfied by folding case only when the
    pattern contains a non-ASCII cased character.
    """
    for char in pattern:
        if ord(char) > 127 and char.lower() != char.upper():
            return True
    return False


def compile_rule(rule: RedactionRule) -> Optional[CompiledPattern]:
    """Compile a rule into a regex, or return ``None`` for a skipped rule.

    An empty or whitespace-only literal pattern is silently skipped (RED-010:
    "rejected or safely ignored, no crash, no infinite loop"). A regex rule
    whose pattern is empty is a validation error because ``re.compile('')``
    matches everywhere.

    Patterns the shape check judges safe run on ``re`` with no timeout. This
    is accepted for the Python reference/CLI engine (D-176, audit N2); the
    shipped GUI uses the Rust engine, which has a hard backtrack limit.

    A syntactically invalid pattern raises ``RegexError``, which is what
    RED-REGEX-002 asserts on. A syntactically valid but backtracking-prone
    pattern compiles normally; the bound is applied at match time.
    """
    if rule.match_type is MatchType.REGEX:
        if not rule.pattern:
            raise RegexError("pattern is empty; a regex rule must match something")
        if len(rule.pattern) > MAX_PATTERN_LENGTH:
            raise ResourceLimitError(
                f"regex pattern is {len(rule.pattern)} characters, which "
                f"exceeds the {MAX_PATTERN_LENGTH} character limit"
            )
        flags = re.MULTILINE
        if not rule.case_sensitive:
            flags |= re.IGNORECASE
        try:
            # Syntax gate: ``re`` defines the accepted grammar, so a pattern
            # that was invalid before (``\z``, variable-width lookbehind) stays
            # invalid and keeps the same error text.
            compiled = re.compile(rule.pattern, flags)
            if _looks_catastrophic(rule.pattern):
                return regex.compile(rule.pattern, flags)
            return compiled
        except (re.error, regex.error) as exc:
            raise RegexError(str(exc)) from exc

    if not rule.pattern or not rule.pattern.strip():
        return None

    flags = re.MULTILINE
    if not rule.case_sensitive or _needs_unicode_case_folding(rule.pattern):
        flags |= re.IGNORECASE

    # Build a pattern that matches the literal in either Unicode normal form.
    # Normalising the *document* instead would change character offsets and
    # therefore break every recorded location, so the pattern adapts.
    forms = {rule.pattern, unicodedata.normalize("NFC", rule.pattern),
             unicodedata.normalize("NFD", rule.pattern)}
    alternatives = sorted((re.escape(form) for form in forms), key=len, reverse=True)
    body = alternatives[0] if len(alternatives) == 1 else "(?:" + "|".join(alternatives) + ")"
    if rule.word_boundary:
        body = rf"(?<!\w){body}(?!\w)"
    try:
        return re.compile(body, flags)
    except re.error as exc:  # pragma: no cover - re.escape cannot fail
        raise RegexError(str(exc)) from exc


def compile_rules(rules: Sequence[RedactionRule]) -> List[Tuple[RedactionRule, CompiledPattern]]:
    """Compile every enabled rule, dropping the ones that are safely ignored."""
    compiled: List[Tuple[RedactionRule, CompiledPattern]] = []
    for rule in rules:
        if not rule.enabled:
            continue
        pattern = compile_rule(rule)
        if pattern is None:
            continue
        compiled.append((rule, pattern))
    return compiled


# ---------------------------------------------------------------------------
# Replacement text
# ---------------------------------------------------------------------------


def build_replacement(
    rule: RedactionRule,
    matched_text: str,
    replacement_mode: str,
    fixed_text: Optional[str],
) -> str:
    """Return the text that replaces ``matched_text``.

    Modes:
      ``char``    (default) - one block character per matched character. This
                    preserves document length, which is what the suite's
                    length-preserving assertions expect.
      ``fixed``   - a literal tag such as ``[REDACTED]``.
      ``type``    - a tag derived from the rule's match type, e.g. ``[REGEX]``.
      ``category``- a tag derived from the rule's category, e.g. ``[PII]``.
    """
    if rule.replacement:
        return rule.replacement

    mode = (replacement_mode or "char").lower()
    if mode == "fixed":
        # TRD 1.4 sections 38.1 and 73: the default fixed tag is ``[RDT]``.
        return fixed_text if fixed_text is not None else "[RDT]"
    if mode == "type":
        return f"[{rule.match_type.value.upper()}]"
    if mode == "category":
        return f"[{rule.category.value.upper()}]"
    if mode == "tag":
        return fixed_text if fixed_text is not None else "[RDT]"

    # Default: length-preserving block characters. Newlines are preserved so
    # that line structure survives (TXT/Markdown requirements).
    return "".join("\n" if ch == "\n" else "\u2588" for ch in matched_text)


# ---------------------------------------------------------------------------
# Matching
# ---------------------------------------------------------------------------


def _candidate_confidence(rule: RedactionRule, matched_text: str) -> float:
    """Return the confidence for a preset candidate.

    A preset rule bound to a checksum validator reports high confidence when
    the checksum passes and reduced confidence when it does not. The match is
    still reported either way: suppressing it would silently leave a real
    sensitive value in the document, and the requirements describe the checksum
    as an aid ("should include"), not as a gate.

    Rules without a validator, and non-preset rules, keep their own confidence.
    """
    name = validator_for(rule.id)
    if not name:
        return rule.effective_confidence

    validator = VALIDATORS.get(name)
    if validator is None:  # pragma: no cover - catalogue and registry agree
        return rule.effective_confidence

    if validator(matched_text):
        return VALIDATED_CONFIDENCE
    return UNVALIDATED_CONFIDENCE


def _timed_matches(
    rule: RedactionRule, pattern: CompiledPattern, text: str, deadline: float
) -> Iterator[re.Match]:
    """Yield the matches of ``pattern`` in ``text``, aborting at ``deadline``.

    The message never contains document text or the pattern (PRD SEC-024).
    """
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise ResourceLimitError(
            "rule matching exceeded the execution budget; a rule is "
            "likely pathological. Disable the rule or narrow its pattern."
        )
    if not isinstance(pattern, regex.Pattern):
        yield from pattern.finditer(text)
        return
    try:
        yield from pattern.finditer(text, timeout=remaining)
    except TimeoutError as exc:
        hint = (
            " Its shape is known to backtrack catastrophically."
            if _looks_catastrophic(rule.pattern)
            else ""
        )
        raise ResourceLimitError(
            f"rule {rule.id!r} exceeded the execution budget and was stopped; "
            f"disable the rule or narrow its pattern.{hint}"
        ) from exc


def find_matches(
    text: str,
    compiled: Sequence[Tuple[RedactionRule, CompiledPattern]],
    page: Optional[int] = None,
) -> List[Span]:
    """Find every match of every rule in ``text``.

    Returns raw (possibly overlapping) spans. Call ``resolve_overlaps`` to turn
    them into the spans that are actually applied.

    Backtracking bound
    ------------------
    Every regex rule runs under the time left in this call's budget
    (``MAX_MATCH_BUDGET_SECONDS``, shared by all rules for one segment). A rule
    that does not finish in time raises ``ResourceLimitError``: the job fails
    closed. It is never skipped, whatever the input length.
    """
    spans: List[Span] = []
    deadline = time.monotonic() + MAX_MATCH_BUDGET_SECONDS

    for rule, pattern in compiled:
        found = 0
        for match in _timed_matches(rule, pattern, text, deadline):
            if match.end() == match.start():
                # Zero-width match: nothing to redact, and iterating it would
                # not terminate on some patterns.
                continue
            # Some patterns (e.g. ``password=secret``) match a label as well as
            # the value. When the rule nominates a capture group, only that
            # group is redacted so the surrounding document stays readable.
            group = rule.value_group
            if group is None and uses_value_group(rule.id):
                group = 1
            if group and match.lastindex and group <= match.lastindex:
                # Requested capture group exists - redact only that group.
                start, end = match.start(group), match.end(group)
                matched_text = match.group(group)
            elif group and match.lastindex and group > match.lastindex:
                # Requested capture group does not exist, but there are other
                # capture groups. Redact the portion after the last capture
                # group (the trailing literal text). This handles patterns like
                # ``(\d{2}/\d{2}/\d{4}) appointment`` with value_group=2 where
                # group 1 is the date and the literal " appointment" follows.
                last_group = match.lastindex
                start, end = match.end(last_group), match.end()
                matched_text = match.group(0)[match.end(last_group) - match.start():]
                # If the trailing portion is empty or whitespace only, fall back
                # to the full match to avoid zero-width redactions.
                if not matched_text or matched_text.isspace():
                    start, end = match.start(), match.end()
                    matched_text = match.group(0)
            else:
                start, end = match.start(), match.end()
                matched_text = match.group(0)

            spans.append(
                Span(
                    start=start,
                    end=end,
                    rule=rule,
                    text=matched_text,
                    replacement="",  # filled in later, once mode is known
                    confidence=_candidate_confidence(rule, matched_text),
                    page=page,
                )
            )
            found += 1
            if found >= MAX_MATCHES_PER_SEGMENT:
                raise ResourceLimitError(
                    f"rule {rule.id!r} produced more than "
                    f"{MAX_MATCHES_PER_SEGMENT} matches in a single segment; "
                    f"the rule is too broad to apply safely"
                )
        if time.monotonic() > deadline:
            raise ResourceLimitError(
                "rule matching exceeded the execution budget; a rule is "
                "likely pathological. Disable the rule or narrow its pattern."
            )

    return spans


# ---------------------------------------------------------------------------
# Overlap resolution (TRD section 17)
# ---------------------------------------------------------------------------

# Higher value wins when comparing match types.
_TYPE_SPECIFICITY = {
    MatchType.LITERAL: 0,
    MatchType.PHRASE: 1,
    MatchType.PRESET: 2,
    MatchType.REGEX: 3,
}


def _sort_key(span: Span) -> Tuple[int, int, int, int, str]:
    """Order spans by the TRD priority rules.

    Priority: explicit rule priority, then longer match, then more specific
    match type, then earlier start, then stable rule id.
    """
    return (
        -span.rule.priority,
        -(span.end - span.start),
        -_TYPE_SPECIFICITY.get(span.rule.match_type, 0),
        span.start,
        span.rule.id,
    )


def find_matches_joined(
    text: str,
    view: Optional[Tuple[str, List[int]]],
    compiled: Sequence[Tuple[RedactionRule, CompiledPattern]],
    page: Optional[int] = None,
) -> List[Span]:
    """``find_matches`` plus the matches that cross a join of ``view``, mapped
    back onto ``text`` (F38, D-184). ``view`` is ``(joined_text, index_map)``."""
    spans = find_matches(text, compiled, page)
    if view is None:
        return spans
    joined, index_map = view
    for found in find_matches(joined, compiled, page):
        if found.end <= found.start:
            continue
        start = index_map[found.start]
        end = index_map[found.end - 1] + 1
        if end - start == found.end - found.start:
            continue  # the same text the segment itself was searched in
        spans.append(replace(found, start=start, end=end, text=text[start:end]))
    return spans


def resolve_overlaps(spans: Iterable[Span], text: Optional[str] = None) -> List[Span]:
    """Return a deterministic, non-overlapping selection of spans.

    Selection is greedy in priority order: the highest-priority span is taken,
    then the next highest that does not overlap anything already taken. The
    result is sorted by position so the caller can apply replacements in one
    left-to-right pass.

    With ``text`` (F8, D-185), a span that lost is not dropped: each winner it
    overlaps grows over the part of it no winner covers, up to the next winner.
    """
    ordered = sorted(spans, key=_sort_key)
    selected: List[Span] = []
    losers: List[Span] = []

    for candidate in ordered:
        if any(
            candidate.start < taken.end and taken.start < candidate.end
            for taken in selected
        ):
            losers.append(candidate)
            continue
        selected.append(candidate)

    selected.sort(key=lambda s: (s.start, s.end))
    if text is None or not losers:
        return selected
    bounds = [[s.start, s.end] for s in selected]
    for loser in losers:
        # Winners never overlap, so their ends are sorted as well.
        i = bisect.bisect_right(bounds, loser.start, key=lambda b: b[1])
        hit = []
        while i < len(bounds) and bounds[i][0] < loser.end:
            hit.append(i)
            i += 1
        if not hit:
            continue
        first, last = hit[0], hit[-1]
        floor = bounds[first - 1][1] if first > 0 else 0
        bounds[first][0] = min(bounds[first][0], max(loser.start, floor))
        for i in hit[:-1]:
            bounds[i][1] = bounds[i + 1][0]
        ceiling = bounds[last + 1][0] if last + 1 < len(bounds) else loser.end
        bounds[last][1] = max(bounds[last][1], min(loser.end, ceiling))
    return [
        replace(span, start=s, end=e, text=text[s:e])
        for span, (s, e) in zip(selected, bounds)
    ]


# ---------------------------------------------------------------------------
# Application
# ---------------------------------------------------------------------------


def apply_spans(
    text: str,
    spans: Sequence[Span],
    replacement_mode: str = "char",
    fixed_text: Optional[str] = None,
) -> Tuple[str, List[Span]]:
    """Replace every span in ``text`` and return the new text.

    Replacements are applied right-to-left so that earlier offsets stay valid,
    and each span is applied exactly once. Replacement text is never re-scanned.
    """
    resolved: List[Span] = []
    pieces: List[str] = []
    cursor = len(text)

    for span in sorted(spans, key=lambda s: s.start, reverse=True):
        if span.end > cursor:
            # Should not happen after resolve_overlaps, but guard anyway: a
            # silently corrupting splice is worse than a skipped span.
            continue
        replacement = build_replacement(
            span.rule, span.text, replacement_mode, fixed_text
        )
        resolved.append(
            Span(
                start=span.start,
                end=span.end,
                rule=span.rule,
                text=span.text,
                replacement=replacement,
                confidence=span.confidence,
                page=span.page,
            )
        )
        pieces.append(text[span.end:cursor])
        pieces.append(replacement)
        cursor = span.start

    pieces.append(text[:cursor])
    pieces.reverse()
    resolved.reverse()
    return "".join(pieces), resolved


