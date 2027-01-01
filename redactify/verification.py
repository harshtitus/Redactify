"""Output verification (TRD sections 57-58).

Verification is a separate stage that runs *after* the output has been saved
and re-opened. It never trusts the writer's success flag:

1. Re-open the saved output with the independent parser for its format.
2. Extract its content again.
3. Re-run the original rules over the extracted content.
4. Inspect metadata and structural containers.
5. Report the remaining matches and any unsupported content.

A document is only marked verified when step 3 finds nothing and no unsupported
content was recorded.
"""

from __future__ import annotations

from pathlib import Path
from typing import Iterable, List, Sequence, Tuple

from .formats import select_adapter
from .matcher import compile_rules, find_matches_joined, resolve_overlaps
from .models import RedactionRule, VerificationReport


def _remaining_matches(path: Path, rules: Sequence[RedactionRule]) -> List[Tuple[str, str]]:
    """Return ``(rule_id, matched_text)`` for anything still present in ``path``."""
    compiled = compile_rules(rules)
    if not compiled:
        return []

    adapter = select_adapter(path)
    adapter.open()

    remaining: List[Tuple[str, str]] = []
    joined = adapter.joined_views()
    for segment in adapter.segments():
        found = find_matches_joined(
            segment.text, joined.get(segment.segment_id), compiled, segment.page
        )
        spans = resolve_overlaps(found, segment.text)
        for span in spans:
            remaining.append((span.rule.id, span.text))
    return remaining


def _metadata_text(path: Path) -> str:
    """Return a string of the document's metadata, for inspection."""
    chunks: List[str] = []
    suffix = path.suffix.lower()
    try:
        if suffix == ".pdf":
            from pypdf import PdfReader

            reader = PdfReader(str(path))
            if reader.metadata:
                chunks.extend(str(value) for value in reader.metadata.values())
        elif suffix == ".docx":
            import docx

            properties = docx.Document(str(path)).core_properties
            for attribute in ("author", "title", "subject", "comments", "keywords"):
                value = getattr(properties, attribute, None)
                if value:
                    chunks.append(str(value))
        elif suffix in {".xlsx", ".xlsm"}:
            import openpyxl

            properties = openpyxl.load_workbook(str(path), read_only=True).properties
            for attribute in ("creator", "title", "subject", "description", "keywords"):
                value = getattr(properties, attribute, None)
                if value:
                    chunks.append(str(value))
        elif suffix == ".pptx":
            import pptx

            properties = pptx.Presentation(str(path)).core_properties
            for attribute in ("author", "title", "subject", "comments", "keywords"):
                value = getattr(properties, attribute, None)
                if value:
                    chunks.append(str(value))
    except Exception:  # noqa: BLE001 - metadata inspection is best-effort
        return ""
    return "\n".join(chunks)


def verify_output(
    output_path: Path,
    rules: Sequence[RedactionRule],
    warnings: Iterable[str] = (),
) -> VerificationReport:
    """Re-open, re-extract and re-scan a saved output document."""
    warnings = list(warnings)
    enabled = [rule for rule in rules if rule.enabled]
    remaining: List[Tuple[str, str]] = []

    try:
        remaining = _remaining_matches(output_path, enabled)
    except Exception as exc:  # noqa: BLE001 - an unverifiable output is a warning
        warnings.append(
            f"Output could not be re-opened for verification "
            f"({type(exc).__name__}), so it is not marked verified"
        )
        return VerificationReport(
            passed=False,
            checked_rules=len(enabled),
            remaining_matches=0,
            metadata_checked=False,
            warnings=warnings,
        )

    metadata_checked = False
    metadata = _metadata_text(output_path)
    if metadata:
        metadata_checked = True
        for rule_id, matched in remaining:
            if matched and matched in metadata:
                warnings.append(
                    f"Matched value for rule {rule_id!r} remains in document "
                    f"metadata"
                )

    passed = metadata_checked and not remaining and not any(
        "not inspected" in warning for warning in warnings
    )
    return VerificationReport(
        passed=passed,
        checked_rules=len(enabled),
        remaining_matches=len(remaining),
        metadata_checked=metadata_checked,
        warnings=warnings,
    )
