"""Verify the multi-segment overlap fix against a real multi-page PDF.

This is a one-off diagnostic, not part of the test suite. It reproduces the
reported failure: a word that appears at the same offset on many pages was
collapsed to a single match, and the survivor was written into whichever page
happened to be long enough — corrupting unrelated text on that page.

Usage::

    .\\.venv\\Scripts\\python.exe tools/verify_pdf_fix.py test.pdf guidelines
"""

from __future__ import annotations

import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from redactify import redact  # noqa: E402

JOB = {
    "rules": [
        {
            "id": "rule-guidelines",
            "name": "guidelines",
            "pattern": "guidelines",
            "match_type": "literal",
            "case_sensitive": False,
            "whole_word": True,
            "enabled": True,
            "replacement": None,
            "category": "custom",
            "priority": 0,
            "confidence": None,
        }
    ],
    "replacement_mode": "fixed",
    "replacement_text": "[REDACTED]",
}


def main(argv: list[str]) -> int:
    if len(argv) < 3:
        print(__doc__)
        return 2

    source = Path(argv[1]).resolve()
    word = argv[2]
    output = source.with_suffix(".verify.pdf")

    job = {**JOB, "rules": [{**JOB["rules"][0], "pattern": word, "name": word}]}

    result = redact(str(source), str(output), job)
    if not result["success"]:
        print("FAILED:", result.get("error"))
        return 1

    from pypdf import PdfReader

    before = PdfReader(str(source))
    after = PdfReader(str(output))

    print(f"replacements: {result['replacement_count']}")
    print(f"verification: {result['verification']['passed']}")
    print()

    # The replacement is character blanking, not a tag, so the check is whether
    # the word is gone rather than whether a marker appeared. Counting markers
    # would report a false failure against a correct blanking replacement.
    mismatches = 0
    for index in range(len(before.pages)):
        old = before.pages[index].extract_text() or ""
        new = after.pages[index].extract_text() or ""
        old_hits = old.lower().count(word.lower())
        new_hits = new.lower().count(word.lower())

        if new_hits:
            print(f"  page {index + 1}: {new_hits} occurrence(s) survived")
            mismatches += 1
            continue

        # A page that never had the word must be left alone, apart from
        # whitespace, so unrelated text is not disturbed.
        if old_hits == 0 and old.strip() != new.strip():
            print(f"  page {index + 1}: CORRUPT -- no '{word}' but the text changed")
            mismatches += 1

    print()
    if mismatches:
        print(f"FAIL: {mismatches} page(s) wrong")
        return 1

    remaining = sum(
        (page.extract_text() or "").lower().count(word.lower()) for page in after.pages
    )
    total_before = sum(
        (page.extract_text() or "").lower().count(word.lower()) for page in before.pages
    )
    print(f"'{word}' before: {total_before} | after: {remaining}")
    print("PASS: every occurrence removed and no unrelated page changed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
