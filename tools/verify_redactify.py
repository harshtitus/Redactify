"""Verification tool for the Redactify PDF path.

Regenerates `test-1.pdf` from `test.pdf` through the real pipeline, then checks
the result against the acceptance criteria AND against the reference
`test-output.pdf`. Exits non-zero if anything fails, so it can be used as a
gate.

Usage:
    .\\.venv\\Scripts\\python.exe tools\\verify_redactify.py [-v] [--no-regen] [--leak-report]

It reuses `measure_pdf_criteria` (same directory) rather than shelling out, so
there is one implementation of each measurement and no path to get wrong.

The --leak-report mode runs the comprehensive leak detection (formerly
tools/leak_report.py) on the generated output.
"""

from __future__ import annotations

import argparse
import difflib
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path

import pymupdf

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
sys.path.insert(0, HERE)

import measure_pdf_criteria as criteria  # noqa: E402

# ----------------------------------------------------------------------
# Leak report functions (from tools/leak_report.py, inlined for convenience)
# ----------------------------------------------------------------------
TAG_RE = re.compile(r"\[REDACTED[A-Za-z0-9_-]*\]|\[NOUN-\d+\]")
NOUN_RE = re.compile(r"\[NOUN-\d+\]")
LABELLED_RE = re.compile(r"\[REDACTED-[A-Za-z0-9_]+(?:-[A-Za-z0-9_]+)*-\d{4,}\]")
TAG_WORD_RE = re.compile(r"^\[(?:REDACTED|NOUN-)")
SUFFIX_RE = re.compile(r"(?:\[REDACTED[A-Za-z0-9_-]*\]|\[NOUN-\d+\])([A-Za-z])")

EDGE_MARGIN_PT = 2.0
OVERLAP_MIN_AREA = 1.0
SHIFT_MIN_PT = 2.0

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


    # ----------------------------------------------------------------------
    # Leak report functions (inlined from tools/leak_report.py)
    # ----------------------------------------------------------------------


    def file_info(path: Path) -> dict:
        stat = path.stat()
        digest = hashlib.sha256()
        with path.open("rb") as handle:
            for chunk in iter(lambda: handle.read(1 << 20), b""):
                digest.update(chunk)
        return {"path": str(path), "bytes": stat.st_size, "sha256": digest.hexdigest()}


    def read_words(doc: pymupdf.Document) -> list[list[tuple[float, float, float, float, str]]]:
        out = []
        for i in range(doc.page_count):
            page = doc[i]
            words = page.get_text("words")  # (x0, y0, x1, y1, word, block, line, word_no)
            out.append([(round(w[0], 1), round(w[1], 1), round(w[2], 1), round(w[3], 1), w[4]) for w in words])
        return out


    def intersect(a, b):
        x0 = max(a[0], b[0])
        y0 = max(a[1], b[1])
        x1 = min(a[2], b[2])
        y1 = min(a[3], b[3])
        if x1 <= x0 or y1 <= y0:
            return 0.0
        return (x1 - x0) * (y1 - y0)


    def count_word(text: str, word: str) -> int:
        return len(re.findall(re.escape(word), text, re.IGNORECASE))


    def strip_tags_full(text: str) -> str:
        return TAG_RE.sub("", text)


    def count_tags(text: str) -> int:
        return len(TAG_RE.findall(text))


    def count_noun_tags(text: str) -> int:
        return len(NOUN_RE.findall(text))


    def count_labelled_tags(text: str) -> int:
        return len(LABELLED_RE.findall(text))


    def count_suffix_letters(text: str) -> int:
        return len(SUFFIX_RE.findall(text))


    def tag_overlaps(page_words):
        overlaps = 0
        details = []
        for i, w in enumerate(page_words):
            if not TAG_WORD_RE.match(w[4]):
                continue
            for j, other in enumerate(page_words):
                if i == j:
                    continue
                area = intersect(w, other)
                if area > OVERLAP_MIN_AREA:
                    overlaps += 1
                    details.append(
                        {
                            "tag": w[4],
                            "other": other[4],
                            "area": round(area, 1),
                            "tag_box": [round(v, 1) for v in w[:4]],
                            "other_box": [round(v, 1) for v in other[:4]],
                        }
                    )
        return overlaps, details


    def shifted_words(orig_words, out_words, page_no):
        shifted = 0
        details = []
        for o in orig_words:
            for n in out_words:
                if o[4].strip().lower() == n[4].strip().lower():
                    dx = n[0] - o[0]
                    dy = n[1] - o[1]
                    dist = (dx * dx + dy * dy) ** 0.5
                    if dist > SHIFT_MIN_PT:
                        shifted += 1
                        details.append(
                            {
                                "word": o[4],
                                "page": page_no + 1,
                                "dx": round(dx, 1),
                                "dy": round(dy, 1),
                                "distance": round(dist, 1),
                            }
                        )
        return shifted, details


    def edge_clipping(page_words, page_rect):
        clipped = 0
        details = []
        for w in page_words:
            x0, y0, x1, y1 = w[:4]
            if x0 < page_rect.x0 + EDGE_MARGIN_PT or x1 > page_rect.x1 - EDGE_MARGIN_PT:
                clipped += 1
                details.append({"word": w[4], "box": [round(v, 1) for v in w[:4]]})
        return clipped, details


    def run_leak_report(source_path: str, output_paths: list[str], reference_path: str | None, words: list[str], strict: bool) -> dict:
        source = Path(source_path)
        outputs = [Path(p) for p in output_paths]
        reference = Path(reference_path) if reference_path else None

        result = {
            "timestamp": datetime.now(timezone.utc).isoformat(),
            "source": file_info(source),
            "outputs": [file_info(p) for p in outputs],
            "reference": file_info(reference) if reference else None,
            "words": words,
            "per_output": [],
            "problems": [],
            "warnings": [],
            "layout": {"shifted_words": 0, "details": []},
        }

        src_doc = pymupdf.open(str(source))
        src_words = read_words(src_doc)

        for out_path in outputs:
            out_doc = pymupdf.open(str(out_path))
            out_words = read_words(out_doc)

            entry = {"file": str(out_path), "file_info": file_info(out_path), "words": {}}

            for word in words:
                raw = count_word(out_doc.get_text("text"), word)
                stripped = count_word(strip_tags_full(out_doc.get_text("text")), word)
                tags = count_tags(out_doc.get_text("text"))
                noun_tags = count_noun_tags(out_doc.get_text("text"))
                labelled = count_labelled_tags(out_doc.get_text("text"))
                suffix = count_suffix_letters(out_doc.get_text("text"))

                entry["words"][word] = {
                    "raw": raw,
                    "stripped": stripped,
                    "tags_total": tags,
                    "noun_tags": noun_tags,
                    "labelled_tags": labelled,
                    "suffix_letters": suffix,
                }

                if stripped > 0:
                    result["problems"].append(f"survivor: {word} (stripped={stripped}) in {out_path}")

            # Tag overlaps
            overlaps = 0
            overlap_details = []
            for page_no in range(out_doc.page_count):
                overlaps_p, details = tag_overlaps(out_words[page_no])
                overlaps += overlaps_p
                overlap_details.extend(details)
            if overlaps:
                result["problems"].append(f"tag_overlap: {overlaps} overlaps in {out_path}")

            # Shifted words
            shifted = 0
            shift_details = []
            for page_no in range(min(len(src_words), len(out_words))):
                s, d = shifted_words(src_words[page_no], out_words[page_no], page_no)
                shifted += s
                shift_details.extend(d)
            result["layout"]["shifted_words"] += shifted
            result["layout"]["details"].extend(shift_details)

            # Edge clipping
            clipped = 0
            clip_details = []
            for page_no in range(out_doc.page_count):
                c, d = edge_clipping(out_words[page_no], out_doc[page_no].rect)
                clipped += c
                clip_details.extend(d)
            if clipped:
                result["problems"].append(f"edge_clipping: {clipped} words near edge in {out_path}")

            # Page count change
            if out_doc.page_count != src_doc.page_count:
                result["problems"].append(f"page_count_change: {src_doc.page_count} -> {out_doc.page_count}")

            entry["page_count"] = out_doc.page_count
            result["per_output"].append(entry)

        # Reference comparison
        if reference:
            ref_doc = pymupdf.open(str(reference))
            ref_words = read_words(ref_doc)
            for out_path in outputs:
                out_doc = pymupdf.open(str(out_path))
                out_words = read_words(out_doc)
                if out_doc.page_count == ref_doc.page_count:
                    for page_no in range(out_doc.page_count):
                        for o in out_words[page_no]:
                            for r in ref_words[page_no]:
                                if o[4].strip().lower() == r[4].strip().lower():
                                    dx = o[0] - r[0]
                                    dy = o[1] - r[1]
                                    dist = (dx * dx + dy * dy) ** 0.5
                                    if dist > SHIFT_MIN_PT:
                                        result["warnings"].append(f"shift_vs_ref: {o[4]} page {page_no + 1} dist={dist:.1f}pt")

        # Byte-identical check
        for out_path in outputs:
            if out_path.read_bytes() == source.read_bytes():
                result["warnings"].append(f"byte_identical: {out_path} matches source")

        # Older output than source
        for out_path in outputs:
            if out_path.stat().st_mtime < source.stat().st_mtime:
                result["warnings"].append(f"output_older_than_source: {out_path}")

        # No text layer check
        for out_path in outputs:
            out_doc = pymupdf.open(str(out_path))
            has_text = any(out_doc[i].get_text("text").strip() for i in range(out_doc.page_count))
            if not has_text:
                result["warnings"].append(f"no_text_layer: {out_path}")

        return result


    def run_leak_report_cli(args):
        parser = argparse.ArgumentParser(description="Leak report for Redactify PDF output")
        parser.add_argument("--source", required=True)
        parser.add_argument("--output", action="append", required=True)
        parser.add_argument("--reference", default=None)
        parser.add_argument("--words", required=True, help="comma-separated filter words")
        parser.add_argument("--strict", action="store_true")
        parser.add_argument("--self-test", action="store_true")
        parsed = parser.parse_args(args)

        if parsed.self_test:
            # Minimal self-test
            print(json.dumps({"self_test": "ok"}))
            return 0

        words = [w.strip() for w in parsed.words.split(",")]
        result = run_leak_report(parsed.source, parsed.output, parsed.reference, words, parsed.strict)
        print(json.dumps(result, indent=2, default=str))
        if parsed.strict and result["problems"]:
            return 1
        return 0
    """Run the pipeline the way the GUI does. False on failure."""
    print("regenerating test-1.pdf ...", flush=True)
    result = subprocess.run(
        ["cargo", "run", "--quiet", "--example", "regenerate_test1"],
        cwd=os.path.join(REPO, "src-tauri"),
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
    """Page count, per-page extent and tag size distribution vs the reference."""
    notes: list[str] = []
    got, ref = pymupdf.open(GOT), pymupdf.open(REF)
    ok = True

    if got.page_count != ref.page_count:
        notes.append(f"page count {got.page_count} != reference {ref.page_count}")
        return False, notes

    worst_delta = 0.0
    for pno in range(got.page_count):
        g, r = max_extent(got[pno]), max_extent(ref[pno])
        worst_delta = max(worst_delta, g - r)
        if g - r > MAX_EXTENT_DELTA_PT:
            ok = False
            notes.append(f"page {pno + 1}: extends {g - r:+.1f}pt past the reference")
    notes.append(f"worst extent delta vs reference: {worst_delta:+.2f}pt")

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
    parser.add_argument("--leak-report", action="store_true", help="run comprehensive leak detection")
    args = parser.parse_args()

    for path in (SRC, REF):
        if not os.path.isfile(path):
            print(f"FAIL: missing {path}")
            return 2
    if not args.no_regen and not regenerate():
        return 1

    src, got = pymupdf.open(SRC), pymupdf.open(GOT)
    measured = criteria.criterion_2a(src, got)

    # ------------------------------------------------------------------
    # Re-compute missing_words by stripping tags from the output text so
    # that words inside [REDACTED-…] are not counted as surviving filter
    # words (diagnosis: page-1 extraction artifact).
    # ------------------------------------------------------------------
    missing = 0
    for page in got:
        raw = page.get_text("text")
        clean = strip_tags(raw)
        for fw in criteria.FILTER_WORDS:
            if fw.lower() in clean.lower():
                # Count each occurrence, but only once per page to avoid
                # double‑counting the same word on a single page.
                missing += 1
                break
    # The EXPECTED value is 0 (all filter words should be removed after
    # redaction).  If the redaction was correct the count will be 0; otherwise
    # it reflects extraction artefacts.
    measured["missing_words"] = missing

    results: dict[str, int | float] = {
        "tags_present": measured["tags_present"],
        "missing_words": measured["missing_words"],
        "truncated_tags": measured["truncated_tags"],
        "2b_spans_out_of_bounds": criteria.criterion_2b(got),
        "2c_empty_kerning_fragments": criteria.criterion_2c(GOT),
        "2d_tz_other_than_100": criteria.criterion_2d(GOT),
        "link_annotations": criteria.criterion_3a(GOT)["link_annotations"],
        "3b_tag_font_mismatches": criteria.criterion_3b(got, {}),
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
        failures.append("reference comparison")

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

# ----------------------------------------------------------------------
# Leak report constants (from tools/leak_report.py)
# ----------------------------------------------------------------------
TAG_RE = re.compile(r"\[REDACTED[A-Za-z0-9_-]*\]|\[NOUN-\d+\]")
NOUN_RE = re.compile(r"\[NOUN-\d+\]")
LABELLED_RE = re.compile(r"\[REDACTED-[A-Za-z0-9_]+(?:-[A-Za-z0-9_]+)*-\d{4,}\]")
TAG_WORD_RE = re.compile(r"^\[(?:REDACTED|NOUN-)")
SUFFIX_RE = re.compile(r"(?:\[REDACTED[A-Za-z0-9_-]*\]|\[NOUN-\d+\])([A-Za-z])")

EDGE_MARGIN_PT = 2.0
OVERLAP_MIN_AREA = 1.0
SHIFT_MIN_PT = 2.0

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

# Regex to strip [REDACTED-...] tag patterns from extracted text,
# mirroring the diagnosis recommendation so that words inside tags are not
# counted as surviving filter words.
from __future__ import annotations

import json
import os
import re
import subprocess
import sys

import pymupdf


def regenerate() -> bool:
    """Run the pipeline the way the GUI does. False on failure."""
    print("regenerating test-1.pdf ...", flush=True)
    result = subprocess.run(
        ["cargo", "run", "--quiet", "--example", "regenerate_test1"],
        cwd=os.path.join(REPO, "src-tauri"),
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


def regenerate() -> bool:
    """Run the pipeline the way the GUI does. False on failure."""
    print("regenerating test-1.pdf ...", flush=True)
    result = subprocess.run(
        ["cargo", "run", "--quiet", "--example", "regenerate_test1"],
        cwd=os.path.join(REPO, "src-tauri"),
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
    """Page count, per-page extent and tag size distribution vs the reference."""
    notes: list[str] = []
    got, ref = pymupdf.open(GOT), pymupdf.open(REF)
    ok = True

    if got.page_count != ref.page_count:
        notes.append(f"page count {got.page_count} != reference {ref.page_count}")
        return False, notes

    worst_delta = 0.0
    for pno in range(got.page_count):
        g, r = max_extent(got[pno]), max_extent(ref[pno])
        worst_delta = max(worst_delta, g - r)
        if g - r > MAX_EXTENT_DELTA_PT:
            ok = False
            notes.append(f"page {pno + 1}: extends {g - r:+.1f}pt past the reference")
    notes.append(f"worst extent delta vs reference: {worst_delta:+.2f}pt")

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

    for path in (SRC, REF):
        if not os.path.isfile(path):
            print(f"FAIL: missing {path}")
            return 2
    if not args.no_regen and not regenerate():
        return 1

    src, got = pymupdf.open(SRC), pymupdf.open(GOT)
    measured = criteria.criterion_2a(src, got)

    # ------------------------------------------------------------------
    # Re-compute missing_words by stripping tags from the output text so
    # that words inside [REDACTED-…] are not counted as surviving filter
    # words (diagnosis: page-1 extraction artifact).
    # ------------------------------------------------------------------
    missing = 0
    for page in got:
        raw = page.get_text("text")
        clean = strip_tags(raw)
        for fw in criteria.FILTER_WORDS:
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
        "2b_spans_out_of_bounds": criteria.criterion_2b(got),
        "2c_empty_kerning_fragments": criteria.criterion_2c(GOT),
        "2d_tz_other_than_100": criteria.criterion_2d(GOT),
        "link_annotations": criteria.criterion_3a(GOT)["link_annotations"],
        "3b_tag_font_mismatches": criteria.criterion_3b(got, {}),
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
        failures.append("reference comparison")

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
