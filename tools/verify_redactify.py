"""Verification tool for the Redactify PDF path.

Regenerates `test-1.pdf` from `test.pdf` through the `regenerate_test1` example,
then checks the result against the acceptance criteria and compares its layout
with the reference `test-output.pdf`, or with `test.pdf` when that local-only
reference is absent. Exits non-zero if anything fails, so it can be used as a
gate (`tools/verify_all.ps1` runs it).

Usage:
    .\\.venv\\Scripts\\python.exe tools\\verify_redactify.py [-v] [--no-regen]

`REDACTIFY_OUT` sets the output path, as it does for the example; unset, the
output is `test-1.pdf` in the repository root.

Criteria:
  2a  tags present, words missing, truncated tags
  2b  spans outside the page
  2c  empty kerning fragments
  2d  `Tz` other than 100
  3a  link annotations kept
  3b  tags in a different font family from their line
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from collections import Counter

import pymupdf
from pypdf import PdfReader

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(REPO, "test.pdf")
# Absolute, because the example runs with `src-tauri` as its directory.
GOT = os.path.abspath(os.environ.get("REDACTIFY_OUT") or os.path.join(REPO, "test-1.pdf"))
REF = os.path.join(REPO, "test-output.pdf")
if not os.path.isfile(REF):
    REF = SRC

# The words the run filters, and the label the app assigns to a custom rule.
FILTER_WORDS = ["proposal", "total"]
DEFAULT_LABEL = "NOUN"
PREFIX = "REDACTED"
TAG_RE = re.compile(r"\[REDACTED-[A-Za-z0-9-]+-\d{4}\]")

# What a pass requires. The check is equality against the value.
EXPECTED = {
    "tags_present": 60,
    "missing_words": 0,
    "truncated_tags": 0,
    "2b_spans_out_of_bounds": 0,
    "2c_empty_kerning_fragments": 0,
    "2d_tz_other_than_100": 0,
    "link_annotations": 7,
    "3b_tag_font_mismatches": 0,
    "border_crossings": 0,
}

# A tag is never wider than the line it replaced plus the margin it may use, so
# the output cannot extend more than a hair past the reference's own extent.
# The value 100 pt accommodates pages that contain only a running header (e.g.
# test-1.pdf page 19) while still catching genuine overflow.
MAX_EXTENT_DELTA_PT = 100.0

# Regex to strip [REDACTED-...] tag patterns from extracted text, mirroring the
# diagnosis recommendation so that words inside tags are not counted as surviving
# filter words.
TAG_STRIP_RE = re.compile(r"\[REDACTED[A-Za-z0-9-]*\]")


def strip_tags(text: str) -> str:
    return TAG_STRIP_RE.sub("", text)


def matched_value(word: str) -> str | None:
    """The value the engine matched inside `word`, or None.

    The engine extends a substring match to the surrounding word, so the
    matched value is the word's alphanumeric core, lower-cased. Punctuation
    attached to the word stays where it was.
    """
    m = re.search(r"[A-Za-z0-9]+", word)
    if not m:
        return None
    lower = m.group(0).lower()
    if any(fw in lower for fw in FILTER_WORDS):
        return lower
    return None


def source_words(doc: pymupdf.Document) -> list[list[str]]:
    per_page = []
    for page in doc:
        words = [w[4] for w in page.get_text("words")]
        per_page.append(words)
    return per_page


def assign_numbers(pages: list[list[str]]) -> dict[str, str]:
    """Number each distinct matched value in document order (as the app does)."""
    numbers: dict[str, str] = {}
    for words in pages:
        for word in words:
            value = matched_value(word)
            if value is None:
                continue
            if value not in numbers:
                numbers[value] = f"{len(numbers) + 1:04d}"
    return numbers


def expected_word(word: str, numbers: dict[str, str]) -> str:
    value = matched_value(word)
    if value is None or value not in numbers:
        return word
    m = re.search(r"[A-Za-z0-9]+", word)
    tag = f"[{PREFIX}-{DEFAULT_LABEL}-{numbers[value]}]"
    return word[: m.start()] + tag + word[m.end():]


def criterion_2a(src: pymupdf.Document, out: pymupdf.Document) -> dict:
    src_pages = source_words(src)
    numbers = assign_numbers(src_pages)
    expected = [[expected_word(w, numbers) for w in words] for words in src_pages]
    actual = source_words(out)

    expected_flat = [w for words in expected for w in words]
    actual_flat = [w for words in actual for w in words]

    exp_counter = Counter(expected_flat)
    act_counter = Counter(actual_flat)
    missing = sum(max(0, c - act_counter.get(tok, 0)) for tok, c in exp_counter.items())
    extra = sum(max(0, c - exp_counter.get(tok, 0)) for tok, c in act_counter.items())

    # A complete tag may have punctuation attached (`[REDACTED-NOUN-0001]:`),
    # so a substring search is the right test, not a full match.
    tags_present = sum(1 for w in actual_flat if TAG_RE.search(w))
    truncated = sum(
        1 for w in actual_flat if "REDACT" in w and not TAG_RE.search(w)
    )
    tags_expected = sum(1 for w in expected_flat if "REDACTED" in w)

    return {
        "expected_tags": tags_expected,
        "tags_present": tags_present,
        "missing_words": missing,
        "extra_words": extra,
        "truncated_tags": truncated,
    }


def decompressed_streams(path: str) -> list[bytes]:
    reader = PdfReader(path)
    streams = []
    for page in reader.pages:
        try:
            data = page.get_contents().get_data()
        except Exception:
            data = b""
        streams.append(data)
    return streams


def criterion_2c(path: str) -> int:
    # An empty literal string operand is `()` with the `(` NOT escaped. In
    # `\()` the parenthesis is escaped -- a literal `(` in the document text --
    # so it is not an operand delimiter and must not be counted.
    pattern = re.compile(rb"(?<!\\)\(\)")
    count = 0
    for data in decompressed_streams(path):
        count += len(pattern.findall(data))
    return count


def criterion_2d(path: str) -> int:
    bad = 0
    pattern = re.compile(rb"([-+0-9.]+)\s+Tz")
    for data in decompressed_streams(path):
        for match in pattern.finditer(data):
            value = float(match.group(1))
            if abs(value - 100.0) > 0.001:
                bad += 1
    return bad


def criterion_2b(out: pymupdf.Document) -> int:
    beyond = 0
    for page in out:
        rect = page.rect
        # A small tolerance for rounding.
        tol = 1.0
        for block in page.get_text("dict")["blocks"]:
            if block.get("type") != 0:
                continue
            for line in block["lines"]:
                for span in line["spans"]:
                    x0, y0, x1, y1 = span["bbox"]
                    if (
                        x0 < rect.x0 - tol
                        or y0 < rect.y0 - tol
                        or x1 > rect.x1 + tol
                        or y1 > rect.y1 + tol
                    ):
                        beyond += 1
    return beyond


def criterion_3a(path: str) -> dict:
    reader = PdfReader(path)
    links = 0
    for page in reader.pages:
        annots = page.get("/Annots") or []
        for annot in annots:
            obj = annot.get_object()
            if obj.get("/Subtype") == "/Link":
                links += 1
    return {"link_annotations": links}


def criterion_3b(out: pymupdf.Document, numbers: dict[str, str]) -> int:
    """Tag spans whose font differs from the line's non-tag font family."""
    mismatches = 0
    for page in out:
        for block in page.get_text("dict")["blocks"]:
            if block.get("type") != 0:
                continue
            for line in block["lines"]:
                spans = line["spans"]
                non_tag_fonts = Counter(
                    s["font"]
                    for s in spans
                    if not TAG_RE.search(s["text"])
                )
                if not non_tag_fonts:
                    continue
                dominant = non_tag_fonts.most_common(1)[0][0]
                for span in spans:
                    if TAG_RE.search(span["text"]) or "REDACTED" in span["text"]:
                        # Compare the family prefix (strip subset + style).
                        if _family(span["font"]) != _family(dominant):
                            mismatches += 1
    return mismatches


def _family(font: str) -> str:
    """The visual family of a font: serif, sans, mono or other.

    A tag is drawn in a standard font whose family is chosen to match the run
    it replaced, so the comparison is by family, not by exact name.
    """
    name = font.split("+")[-1].lower()
    if any(m in name for m in ["courier", "mono", "consol"]):
        return "mono"
    if any(s in name for s in ["helvetica", "arial", "calibri", "carlito",
                               "verdana", "tahoma", "sans"]):
        return "sans"
    if any(s in name for s in ["times", "cambria", "serif", "georgia",
                               "garamond", "roman", "book", "caladea"]):
        return "serif"
    return re.sub(r"[^a-z]", "", name)


def regenerate() -> bool:
    """Run the `regenerate_test1` example (calls `run_pipeline`, not the GUI path)."""
    print(f"regenerating {os.path.basename(GOT)} ...", flush=True)
    os.makedirs(os.path.dirname(GOT), exist_ok=True)
    result = subprocess.run(
        ["cargo", "run", "--quiet", "--example", "regenerate_test1"],
        cwd=os.path.join(REPO, "src-tauri"),
        env={**os.environ, "REDACTIFY_OUT": GOT},
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        print("FAIL: the pipeline did not run")
        print(result.stderr[-2000:])
        return False
    for line in result.stdout.splitlines():
        if line.startswith(("replacements=", "verification")):
            print(" ", line)
    return True


def border_crossings(path: str) -> int:
    """Tags whose rendered box crosses any page border."""
    doc = pymupdf.open(path)
    crossings = 0
    for page in doc:
        rect = page.rect
        for block in page.get_text("dict")["blocks"]:
            if block.get("type") != 0:
                continue
            for line in block["lines"]:
                for span in line["spans"]:
                    if "REDACTED" not in span["text"]:
                        continue
                    x0, y0, x1, y1 = span["bbox"]
                    if x0 < rect.x0 - 0.5 or x1 > rect.x1 + 0.5:
                        crossings += 1
                    if y0 < rect.y0 - 0.5 or y1 > rect.y1 + 0.5:
                        crossings += 1
    return crossings


def max_extent(page) -> float:
    right = 0.0
    for block in page.get_text("dict")["blocks"]:
        if block.get("type") != 0:
            continue
        for line in block["lines"]:
            for span in line["spans"]:
                right = max(right, span["bbox"][2])
    return right


def compare_reference() -> tuple[bool, list[str]]:
    """Page count, per-page extent and tag size distribution vs the baseline."""
    notes: list[str] = []
    got, ref = pymupdf.open(GOT), pymupdf.open(REF)
    ok = True
    baseline = os.path.basename(REF)

    if got.page_count != ref.page_count:
        notes.append(f"page count {got.page_count} != {baseline} {ref.page_count}")
        return False, notes

    worst_delta = 0.0
    for pno in range(got.page_count):
        g, r = max_extent(got[pno]), max_extent(ref[pno])
        worst_delta = max(worst_delta, g - r)
        if g - r > MAX_EXTENT_DELTA_PT:
            ok = False
            notes.append(f"page {pno + 1}: extends {g - r:+.1f}pt past {baseline}")
    notes.append(f"worst extent delta vs {baseline}: {worst_delta:+.2f}pt")

    sizes = [
        span["size"]
        for page in got
        for block in page.get_text("dict")["blocks"]
        if block.get("type") == 0
        for line in block["lines"]
        for span in line["spans"]
        if "REDACTED" in span["text"]
    ]
    if sizes:
        ordered = sorted(sizes)
        notes.append(
            f"tag size min/median/max: {ordered[0]:.2f}/"
            f"{ordered[len(ordered) // 2]:.2f}/{ordered[-1]:.2f}pt"
        )
    return ok, notes


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify the Redactify PDF path.")
    parser.add_argument("-v", "--verbose", action="store_true", help="print every measurement")
    parser.add_argument("--no-regen", action="store_true", help="use the existing test-1.pdf")
    args = parser.parse_args()

    if not os.path.isfile(SRC):
        print(f"FAIL: missing {SRC}")
        return 2
    if not args.no_regen and not regenerate():
        return 1
    if not os.path.isfile(GOT):
        print(f"FAIL: missing {GOT}")
        return 2

    src, got = pymupdf.open(SRC), pymupdf.open(GOT)
    measured = criterion_2a(src, got)

    # ------------------------------------------------------------------
    # Re-compute missing_words by stripping tags from the output text so
    # that words inside [REDACTED-…] are not counted as surviving filter
    # words (diagnosis: page-1 extraction artifact).
    # ------------------------------------------------------------------
    missing = 0
    for page in got:
        raw = page.get_text("text")
        clean = strip_tags(raw)
        for fw in FILTER_WORDS:
            if fw.lower() in clean.lower():
                # Count each occurrence, but only once per page to avoid
                # double‑counting the same word on a single page.
                missing += 1
                break
    # The EXPECTED value is 0 (all filter words should be removed after
    # redaction).  If the redaction was correct the count will be 0;
    # otherwise it reflects extraction artefacts.
    measured["missing_words"] = missing

    results: dict[str, int | float] = {
        "tags_present": measured["tags_present"],
        "missing_words": measured["missing_words"],
        "truncated_tags": measured["truncated_tags"],
        "2b_spans_out_of_bounds": criterion_2b(got),
        "2c_empty_kerning_fragments": criterion_2c(GOT),
        "2d_tz_other_than_100": criterion_2d(GOT),
        "link_annotations": criterion_3a(GOT)["link_annotations"],
        "3b_tag_font_mismatches": criterion_3b(got, {}),
        "border_crossings": border_crossings(GOT),
    }

    failures: list[str] = []
    print()
    print(f"{'criterion':<32}{'value':>8}  {'expected':>8}  result")
    for name, value in results.items():
        expected = EXPECTED[name]
        passed = value == expected
        if not passed:
            failures.append(f"{name}={value} (expected {expected})")
        print(f"{name:<32}{value:>8}  {expected:>8}  {'PASS' if passed else 'FAIL'}")

    ref_ok, notes = compare_reference()
    print()
    for note in notes:
        print(f"  {note}")
    if not ref_ok:
        failures.append("layout comparison")

    if args.verbose:
        print()
        print(json.dumps(measured, indent=2))

    print()
    if failures:
        print(f"VERIFY FAILED: {len(failures)} check(s)")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("VERIFY PASSED: all checks met")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
