"""Compare lopdf's extracted page text with the raw PDF string operands.

Determines whether the extracted text maps one-to-one onto the content stream's
string operands. If it does not, blanking by character position is unsound.

One-off diagnostic, not part of the test suite.

Usage::

    .\\.venv\\Scripts\\python.exe tools/compare_extraction.py test.pdf
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

from pypdf import PdfReader


def string_operands(stream: bytes) -> list[bytes]:
    """Every literal string operand, in order."""
    operands = []
    index = 0
    while index < len(stream):
        if stream[index : index + 1] == b"(":
            index += 1
            start = index
            depth = 1
            while index < len(stream) and depth:
                if stream[index : index + 1] == b"\\":
                    index += 1
                elif stream[index : index + 1] == b"(":
                    depth += 1
                elif stream[index : index + 1] == b")":
                    depth -= 1
                index += 1
            operands.append(stream[start : index - 1])
        elif stream[index : index + 1] == b"<":
            while index < len(stream) and stream[index : index + 1] != b">":
                index += 1
            index += 1
        else:
            index += 1
    return operands


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(__doc__)
        return 2

    reader = PdfReader(argv[1])
    page = reader.pages[0]
    stream = page.get_contents().get_data()

    extracted = page.extract_text() or ""
    operands = string_operands(stream)

    joined = b"".join(operands).decode("latin-1")

    print(f"extracted length : {len(extracted)}")
    print(f"operands         : {len(operands)}")
    print(f"joined operands  : {len(joined)}")
    print()
    print("--- extracted (first 200) ---")
    print(repr(extracted[:200]))
    print()
    print("--- joined operands (first 200) ---")
    print(repr(joined[:200]))
    print()
    print(f"identical: {extracted == joined}")

    # How far does the common prefix run?
    limit = min(len(extracted), len(joined))
    common = 0
    while common < limit and extracted[common] == joined[common]:
        common += 1
    print(f"common prefix: {common} chars")
    if common < limit:
        print(f"  diverges at {common}")
        print(f"  extracted: {extracted[common:common + 60]!r}")
        print(f"  joined   : {joined[common:common + 60]!r}")

    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
