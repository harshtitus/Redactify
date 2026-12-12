"""One-shot redaction leak report for Redactify PDF output.

Replaces the question-per-script probes (count_words, diag_perpage, diag_struct,
diag_clip, diag_overlap_final, diag_norm_diff) with ONE read-only command that
prints ONE compact JSON object. It never writes into the repo and never runs
the redaction pipeline: it only reads the PDFs you point it at.

Usage (run from the repo root):

    .\\.venv\\Scripts\\python.exe tools\\leak_report.py `
        --source test.pdf --output test-1.pdf --words total,proposal

    # several outputs, an expected reference, non-zero exit on a hard problem
    .\\.venv\\Scripts\\python.exe tools\\leak_report.py --source test.pdf `
        --output test-1.pdf --output test.pdf.labelled.pdf `
        --reference test-output.pdf --words total,proposal --strict

    # prove the probe itself is sound BEFORE trusting a verdict
    .\\.venv\\Scripts\\python.exe tools\\leak_report.py --self-test

Reading the result (all counts are case-insensitive SUBSTRING counts):

* ``raw``       occurrences in the output text, tags included.
* ``stripped``  occurrences after removing redaction tags. This is the number
                that means "survived". A labelled tag such as
                ``[REDACTED-TOTAL-0001]`` contains the word it removed, so
                ``raw`` can be > 0 while ``stripped`` is 0.
* ``problems``  hard failures: survivors, tag/text overlaps, newly clipped
                words, page-count change. ``--strict`` exits 1 on any.
* ``warnings``  things to explain, not necessarily defects: tag count differs
                from source occurrences (rules may differ), a letter left
                after a tag (``[REDACTED]s``), byte-identical files, an output
                older than its source, no text layer.
* ``layout.shifted_words`` is INFORMATION, not a verdict. ``fixed`` and
                ``labelled`` modes shift following text by design; ``blank``
                mode should shift nothing.

Limits: text layer only. A word split across a line break or a hyphen is not
found. A scanned PDF has no text layer and is flagged. DOCX output is out of
scope here; use tools/check_docx_layout.py --content-only.

Exit codes: 0 report produced (and, with --strict, no problems), 1 --strict and
at least one problem or a failed --self-test, 2 bad input or missing dependency.
Output is ASCII-only JSON so a legacy Windows console codepage cannot break it.
"""

from __future__ import annotations

import argparse
import difflib
import hashlib
import json
import os
import re
import sys
import tempfile
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path

try:
    import pymupdf
except ImportError:  # pragma: no cover - environment problem, not a logic path
    print(
        json.dumps(
            {
                "error": "pymupdf is not installed",
                "fix": r".\.venv\Scripts\python.exe -m pip install pymupdf",
            }
        )
    )
    raise SystemExit(2)

# A tag this tool recognises as a redaction replacement. Matches the agent
# contract: fixed ([RDT]), labelled ([RDT-<LABEL>-<NNNN>]), both also with the
# older REDACTED prefix, and the reference document's [NOUN-<NNNN>].
TAG_RE = re.compile(r"\[(?:RDT|REDACTED)[A-Za-z0-9_-]*\]|\[NOUN-\d+\]")
NOUN_RE = re.compile(r"\[NOUN-\d+\]")
LABELLED_RE = re.compile(r"\[(?:RDT|REDACTED)-[A-Za-z0-9_]+(?:-[A-Za-z0-9_]+)*-\d{4,}\]")
# Word-level: pymupdf returns a tag as one "word" when it has no spaces.
TAG_WORD_RE = re.compile(r"^\[(?:RDT|REDACTED|NOUN-)")
# A letter glued to the end of a tag: the leftover plural "s" of a substring hit.
SUFFIX_RE = re.compile(r"(?:\[(?:RDT|REDACTED)[A-Za-z0-9_-]*\]|\[NOUN-\d+\])([A-Za-z])")

EDGE_MARGIN_PT = 2.0
OVERLAP_MIN_AREA = 1.0
SHIFT_MIN_PT = 2.0


# --------------------------------------------------------------------------
# reading
# --------------------------------------------------------------------------


def file_info(path: Path) -> dict:
    stat = path.stat()
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return {
        "path": str(path),
        "bytes": stat.st_size,
        "mtime": datetime.fromtimestamp(stat.st_mtime, tz=timezone.utc).isoformat(
            timespec="seconds"
        ),
        "sha256": digest.hexdigest()[:16],
    }


def load(path: Path) -> dict:
    """Everything the report needs from one PDF, read in a single open."""
    doc = pymupdf.open(str(path))
    try:
        pages = [
            {
                "text": page.get_text(),
                "words": page.get_text("words"),
                "w": page.rect.width,
                "h": page.rect.height,
            }
            for page in doc
        ]
        return {
            "pages": pages,
            "images": sum(len(page.get_images(full=True)) for page in doc),
            "drawings": sum(len(page.get_drawings()) for page in doc),
            "fonts": sorted({f[3] for page in doc for f in page.get_fonts(full=True)}),
        }
    finally:
        doc.close()


def structure(data: dict) -> dict:
    return {
        "pages": len(data["pages"]),
        "images": data["images"],
        "drawings": data["drawings"],
        "fonts": data["fonts"],
        "text_chars": sum(len(p["text"].strip()) for p in data["pages"]),
    }


# --------------------------------------------------------------------------
# measuring
# --------------------------------------------------------------------------


def count_hits(texts: list[str], words: list[str]) -> dict[str, list[int]]:
    """Per-page case-insensitive substring counts for every word."""
    lowered = [t.lower() for t in texts]
    return {w: [t.count(w.lower()) for t in lowered] for w in words}


def nonzero_pages(hits: dict[str, list[int]]) -> dict[str, dict[str, int]]:
    """Only the pages that have a hit, keyed by 1-based page number."""
    out: dict[str, dict[str, int]] = {}
    for word, per_page in hits.items():
        pages = {str(i + 1): n for i, n in enumerate(per_page) if n}
        if pages:
            out[word] = pages
    return out


def tag_kinds(text: str) -> tuple[int, dict[str, int]]:
    kinds = {"fixed": 0, "labelled": 0, "noun": 0, "other": 0}
    total = 0
    for match in TAG_RE.finditer(text):
        tag = match.group(0)
        total += 1
        if tag in ("[RDT]", "[REDACTED]"):
            kinds["fixed"] += 1
        elif NOUN_RE.fullmatch(tag):
            kinds["noun"] += 1
        elif LABELLED_RE.fullmatch(tag):
            kinds["labelled"] += 1
        else:
            kinds["other"] += 1
    return total, {k: v for k, v in kinds.items() if v}


def suffix_leftovers(texts: list[str], max_samples: int) -> tuple[int, list]:
    count, samples = 0, []
    for pno, text in enumerate(texts, 1):
        for match in SUFFIX_RE.finditer(text):
            count += 1
            if len(samples) < max_samples:
                start = max(match.start() - 8, 0)
                samples.append([pno, text[start : match.end() + 8].replace("\n", " ")])
    return count, samples


def _intersection(a, b) -> float:
    x0, y0 = max(a[0], b[0]), max(a[1], b[1])
    x1, y1 = min(a[2], b[2]), min(a[3], b[3])
    return 0.0 if x1 <= x0 or y1 <= y0 else (x1 - x0) * (y1 - y0)


def overlap_stats(pages: list[dict], max_samples: int) -> tuple[int, list]:
    """Tag word boxes that intersect non-tag text."""
    count, samples = 0, []
    for pno, page in enumerate(pages, 1):
        tags = [w for w in page["words"] if TAG_WORD_RE.match(w[4])]
        others = [w for w in page["words"] if not TAG_WORD_RE.match(w[4])]
        for tag in tags:
            for other in others:
                area = _intersection(tag, other)
                if area > OVERLAP_MIN_AREA:
                    count += 1
                    if len(samples) < max_samples:
                        samples.append([pno, tag[4][:24], other[4][:24], round(area, 1)])
    return count, samples


def edge_words(pages: list[dict], max_samples: int) -> tuple[int, list]:
    """Words within EDGE_MARGIN_PT of, or past, any page edge."""
    count, samples = 0, []
    for pno, page in enumerate(pages, 1):
        width, height = page["w"], page["h"]
        for w in page["words"]:
            if (
                w[2] > width - EDGE_MARGIN_PT
                or w[0] < EDGE_MARGIN_PT
                or w[3] > height - EDGE_MARGIN_PT
                or w[1] < EDGE_MARGIN_PT
            ):
                count += 1
                if len(samples) < max_samples:
                    samples.append([pno, w[4][:24], round(w[2], 1), round(width, 1)])
    return count, samples


def _norm_word(word: str) -> str:
    return re.sub(r"[^a-z0-9]", "", word.lower())


def shift_stats(src_pages: list[dict], out_pages: list[dict], words: list[str]) -> dict:
    """How far do NON-filter words move horizontally, source -> output?

    A word is matched to the output word with the same text nearest in y, then
    x. A large count is expected in fixed/labelled mode and a non-zero count in
    blank mode is suspicious. Multi-word terms are filtered approximately.
    """
    filters = [_norm_word(w) for w in words if _norm_word(w)]
    compared = moved = 0
    max_dx = 0.0
    for src_page, out_page in zip(src_pages, out_pages):
        index: dict[str, list] = defaultdict(list)
        for w in out_page["words"]:
            key = _norm_word(w[4])
            if key:
                index[key].append(w)
        for w in src_page["words"]:
            key = _norm_word(w[4])
            if not key or any(f in key for f in filters):
                continue
            candidates = index.get(key)
            if not candidates:
                continue
            best = min(candidates, key=lambda c: (abs(c[1] - w[1]), abs(c[0] - w[0])))
            compared += 1
            dx = abs(best[0] - w[0])
            if dx > SHIFT_MIN_PT:
                moved += 1
                max_dx = max(max_dx, dx)
    return {"compared": compared, "shifted_words": moved, "max_shift_pt": round(max_dx, 1)}


def reference_diff(got_texts: list[str], ref_texts: list[str], max_diffs: int) -> dict:
    """Tag-format-insensitive word diff against the expected document."""

    def norm(texts: list[str]) -> list[str]:
        joined = "\n".join(texts)
        return re.sub(r"\s+", " ", TAG_RE.sub("<T>", joined)).strip().split()

    got, ref = norm(got_texts), norm(ref_texts)
    matcher = difflib.SequenceMatcher(None, ref, got, autojunk=False)
    diffs, total = [], 0
    for op, i1, i2, j1, j2 in matcher.get_opcodes():
        if op == "equal":
            continue
        total += 1
        if len(diffs) < max_diffs:
            diffs.append(
                [op, " ".join(ref[i1:i2])[:60], " ".join(got[j1:j2])[:60]]
            )
    return {
        "similarity": round(matcher.ratio(), 4),
        "differences": total,
        "first": diffs,  # each is [op, expected, got]
    }


# --------------------------------------------------------------------------
# assembling
# --------------------------------------------------------------------------


def build_report(
    source: Path,
    outputs: list[Path],
    words: list[str],
    reference: Path | None = None,
    max_samples: int = 5,
    max_diffs: int = 10,
) -> dict:
    words = [w for w in words if w]
    src = load(source)
    src_texts = [p["text"] for p in src["pages"]]
    src_hits = count_hits(src_texts, words)
    src_totals = {w: sum(v) for w, v in src_hits.items()}
    src_occurrences = sum(src_totals.values())
    src_edge, _ = edge_words(src["pages"], 0)

    source_entry = {
        **file_info(source),
        **structure(src),
        "occurrences": src_totals,
        "occurrence_pages": nonzero_pages(src_hits),
    }
    warnings_top: list[str] = []
    if source_entry["text_chars"] == 0:
        warnings_top.append("source has no text layer (scan?): counts are meaningless")
    if src_occurrences == 0 and words:
        warnings_top.append("source contains none of the filter words: wrong words or wrong source")

    ref = load(reference) if reference else None
    ref_texts = [p["text"] for p in ref["pages"]] if ref else []

    output_entries = []
    by_hash: dict[str, list[str]] = defaultdict(list)
    src_mtime = os.path.getmtime(source)

    for path in outputs:
        out = load(path)
        texts = [p["text"] for p in out["pages"]]
        info = file_info(path)
        by_hash[info["sha256"]].append(str(path))
        struct = structure(out)

        raw_hits = count_hits(texts, words)
        stripped_texts = [TAG_RE.sub("", t) for t in texts]
        stripped_hits = count_hits(stripped_texts, words)
        stripped = {w: sum(v) for w, v in stripped_hits.items()}
        tags, kinds = tag_kinds("\n".join(texts))
        leftovers, leftover_samples = suffix_leftovers(texts, max_samples)
        overlaps, overlap_samples = overlap_stats(out["pages"], max_samples)
        edge, edge_samples = edge_words(out["pages"], max_samples)
        shifts = shift_stats(src["pages"], out["pages"], words)

        problems: list[str] = []
        warnings: list[str] = []

        survivors = nonzero_pages(stripped_hits)
        for word, pages in survivors.items():
            problems.append(
                f"survivors:{word}={stripped[word]}@p" + ",".join(pages.keys())
            )
        if overlaps:
            problems.append(f"tag-overlaps:{overlaps}")
        if edge > src_edge:
            problems.append(f"edge-words:+{edge - src_edge}")
        if struct["pages"] != source_entry["pages"]:
            problems.append(f"page-count:{struct['pages']}!={source_entry['pages']}")

        if tags == 0:
            tags_vs_source = "no-tags"
            if not survivors and src_occurrences:
                warnings.append("no tags and no survivors: blank mode, or text removed outright")
        elif tags == src_occurrences:
            tags_vs_source = "match"
        else:
            tags_vs_source = f"mismatch:{tags}!={src_occurrences}"
            warnings.append(f"tag-count-{tags_vs_source}: rules or matching flags may differ")
        if leftovers:
            warnings.append(f"letters-after-tag:{leftovers} (substring match left a suffix)")
        if struct["text_chars"] == 0:
            warnings.append("output has no text layer: counts are meaningless")
        if info["sha256"] == source_entry["sha256"]:
            warnings.append("byte-identical to source: wrong file, or nothing was redacted")
        elif os.path.getmtime(path) < src_mtime:
            warnings.append("older than source: possibly a stale output")
        if struct["images"] != source_entry["images"]:
            warnings.append(f"images:{struct['images']}!={source_entry['images']}")

        entry = {
            **info,
            **struct,
            "raw": {w: sum(v) for w, v in raw_hits.items()},
            "stripped": stripped,
            "survivor_pages": survivors,
            "tags": tags,
            "tag_kinds": kinds,
            "tags_vs_source": tags_vs_source,
            "letters_after_tag": leftovers,
            "layout": {
                "overlaps": overlaps,
                "edge_words": edge,
                "edge_words_source": src_edge,
                **shifts,
            },
            "problems": problems,
            "warnings": warnings,
            "ok": not problems,
        }
        samples = {}
        if leftover_samples:
            samples["letters_after_tag"] = leftover_samples
        if overlap_samples:
            samples["overlaps"] = overlap_samples
        if edge_samples and edge > src_edge:
            samples["edge_words"] = edge_samples
        if samples:
            entry["samples"] = samples
        if ref is not None:
            entry["vs_reference"] = reference_diff(texts, ref_texts, max_diffs)
            entry["vs_reference"]["tags_reference"] = tag_kinds("\n".join(ref_texts))[0]
            if struct["pages"] != len(ref["pages"]):
                entry["vs_reference"]["page_count"] = [struct["pages"], len(ref["pages"])]
        output_entries.append(entry)

    return {
        "words": words,
        "source": source_entry,
        "outputs": output_entries,
        "identical_outputs": [v for v in by_hash.values() if len(v) > 1],
        "warnings": warnings_top,
        "ok": all(e["ok"] for e in output_entries),
        "notes": "counts are case-insensitive substring counts on the text layer; stripped = tags removed",
    }


# --------------------------------------------------------------------------
# self-test: known inputs, known answers
# --------------------------------------------------------------------------


def _make_pdf(path: Path, pages: list[list[tuple[float, float, str]]]) -> None:
    doc = pymupdf.open()
    for items in pages:
        page = doc.new_page()
        for x, y, text in items:
            page.insert_text((x, y), text, fontsize=11)
    doc.save(str(path))
    doc.close()


def self_test() -> int:
    failures: list[str] = []

    def check(name: str, condition: bool, detail: str = "") -> None:
        if not condition:
            failures.append(f"{name} {detail}".strip())

    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)
        src = d / "src.pdf"
        good = d / "good.pdf"
        good_copy = d / "good_copy.pdf"
        labelled = d / "labelled.pdf"
        current = d / "current.pdf"
        leaky = d / "leaky.pdf"
        blank = d / "blank.pdf"
        overlap = d / "overlap.pdf"
        edge = d / "edge.pdf"

        _make_pdf(
            src,
            [
                [(72, 72, "The Total is due. See the proposals attached.")],
                [(72, 72, "Proposal total again.")],
            ],
        )
        _make_pdf(
            good,
            [
                [(72, 72, "The [REDACTED] is due. See the [REDACTED]s attached.")],
                [(72, 72, "[REDACTED] [REDACTED] again.")],
            ],
        )
        good_copy.write_bytes(good.read_bytes())
        _make_pdf(
            labelled,
            [
                [(72, 72, "The [REDACTED-TOTAL-0001] is due. See the [REDACTED-PROPOSAL-0002]s attached.")],
                [(72, 72, "[REDACTED-PROPOSAL-0003] [REDACTED-TOTAL-0004] again.")],
            ],
        )
        # The application's own default prefix.
        _make_pdf(
            current,
            [
                [(72, 72, "The [RDT-TOTAL-0001] is due. See the [RDT-PROPOSAL-0002]s attached.")],
                [(72, 72, "[RDT] [RDT-TOTAL-0004] again.")],
            ],
        )
        _make_pdf(
            leaky,
            [
                [(72, 72, "The Total is due. See the [REDACTED]s attached.")],
                [(72, 72, "[REDACTED] [REDACTED] again.")],
            ],
        )
        _make_pdf(
            blank,
            [[(72, 72, "The is due. See the attached.")], [(72, 72, "again.")]],
        )
        _make_pdf(
            overlap,
            [
                [(72, 72, "The [REDACTED] is due."), (80, 72, "overlapping text")],
                [(72, 72, "[REDACTED] [REDACTED] again.")],
            ],
        )

        _make_pdf(
            edge,
            [
                [(72, 72, "The [REDACTED] is due. See the [REDACTED]s attached."), (575, 100, "EDGEWORD")],
                [(72, 72, "[REDACTED] [REDACTED] again.")],
            ],
        )

        words = ["total", "proposal"]
        report = build_report(
            src, [good, good_copy, labelled, current, leaky, blank, overlap, edge], words, reference=good
        )
        by_name = {Path(e["path"]).name: e for e in report["outputs"]}

        s = report["source"]
        check("source total", s["occurrences"]["total"] == 2, str(s["occurrences"]))
        check("source proposal", s["occurrences"]["proposal"] == 2, str(s["occurrences"]))

        g = by_name["good.pdf"]
        check("good survivors", not g["survivor_pages"], str(g["survivor_pages"]))
        check("good tags", g["tags"] == 4, str(g["tags"]))
        check("good tags_vs_source", g["tags_vs_source"] == "match", g["tags_vs_source"])
        check("good letters_after_tag", g["letters_after_tag"] == 1, str(g["letters_after_tag"]))
        check("good ok", g["ok"], str(g["problems"]))
        check("good vs_reference identical", g["vs_reference"]["differences"] == 0)

        lab = by_name["labelled.pdf"]
        check("labelled raw keeps words", lab["raw"]["total"] == 2, str(lab["raw"]))
        check("labelled stripped is zero", lab["stripped"] == {"total": 0, "proposal": 0}, str(lab["stripped"]))
        check("labelled kind", lab["tag_kinds"] == {"labelled": 4}, str(lab["tag_kinds"]))
        check("labelled ok", lab["ok"], str(lab["problems"]))

        cur = by_name["current.pdf"]
        check("current stripped is zero", cur["stripped"] == {"total": 0, "proposal": 0}, str(cur["stripped"]))
        check("current kinds", cur["tag_kinds"] == {"fixed": 1, "labelled": 3}, str(cur["tag_kinds"]))
        check("current letters_after_tag", cur["letters_after_tag"] == 1, str(cur["letters_after_tag"]))
        check("current ok", cur["ok"], str(cur["problems"]))

        lk = by_name["leaky.pdf"]
        check("leaky survivor", lk["survivor_pages"] == {"total": {"1": 1}}, str(lk["survivor_pages"]))
        check("leaky not ok", not lk["ok"])
        check("leaky tag mismatch", lk["tags_vs_source"].startswith("mismatch"), lk["tags_vs_source"])
        check("leaky differs from reference", lk["vs_reference"]["differences"] > 0)

        bl = by_name["blank.pdf"]
        check("blank no tags", bl["tags_vs_source"] == "no-tags", bl["tags_vs_source"])
        check("blank ok", bl["ok"], str(bl["problems"]))

        ov = by_name["overlap.pdf"]
        check("overlap detected", ov["layout"]["overlaps"] >= 1, str(ov["layout"]))
        check("overlap not ok", not ov["ok"])

        ed = by_name["edge.pdf"]
        check("edge word detected", ed["layout"]["edge_words"] == 1, str(ed["layout"]))
        check("edge word is a problem", any(p.startswith("edge-words") for p in ed["problems"]), str(ed["problems"]))

        check(
            "identical outputs grouped",
            any(
                {Path(p).name for p in group} == {"good.pdf", "good_copy.pdf"}
                for group in report["identical_outputs"]
            ),
            str(report["identical_outputs"]),
        )

        same = build_report(src, [src], words)["outputs"][0]
        check(
            "identical to source warned",
            any("byte-identical" in w for w in same["warnings"]),
            str(same["warnings"]),
        )

    result = {"self_test": "PASS" if not failures else "FAIL", "failures": failures}
    print(json.dumps(result))
    return 0 if not failures else 1


# --------------------------------------------------------------------------
# cli
# --------------------------------------------------------------------------


def _split_words(values: list[str]) -> list[str]:
    words: list[str] = []
    for value in values:
        words.extend(part.strip() for part in value.split(",") if part.strip())
    return words


def _require_pdf(path: Path, label: str) -> str | None:
    if not path.exists():
        return f"{label} not found: {path}"
    if path.suffix.lower() != ".pdf":
        hint = " Use tools/check_docx_layout.py --content-only for DOCX." if path.suffix.lower() == ".docx" else ""
        return f"{label} is not a PDF: {path}.{hint}"
    return None


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Read-only Redactify PDF leak report.")
    parser.add_argument("--source", type=Path, help="the original, unredacted PDF")
    parser.add_argument("--output", type=Path, action="append", default=[], help="a redacted PDF (repeatable)")
    parser.add_argument("--words", action="append", default=[], help="filter words, comma separated (repeatable)")
    parser.add_argument("--reference", type=Path, help="the expected output, for a tag-insensitive diff")
    parser.add_argument("--strict", action="store_true", help="exit 1 if any output has a problem")
    parser.add_argument("--pretty", action="store_true", help="indent the JSON")
    parser.add_argument("--max-samples", type=int, default=5)
    parser.add_argument("--max-diffs", type=int, default=10)
    parser.add_argument("--self-test", action="store_true", help="check the probe against known inputs")
    args = parser.parse_args(argv[1:])

    if args.self_test:
        return self_test()

    words = _split_words(args.words)
    if not args.source or not args.output or not words:
        print(json.dumps({"error": "need --source, at least one --output, and --words (or use --self-test)"}))
        return 2

    errors = [e for e in (_require_pdf(args.source, "source"),) if e]
    errors += [e for o in args.output if (e := _require_pdf(o, "output"))]
    if args.reference:
        errors += [e for e in (_require_pdf(args.reference, "reference"),) if e]
    if errors:
        print(json.dumps({"error": errors}))
        return 2

    try:
        report = build_report(
            args.source, args.output, words, args.reference, args.max_samples, args.max_diffs
        )
    except Exception as exc:  # a corrupt PDF must not look like a clean verdict
        print(json.dumps({"error": f"{type(exc).__name__}: {exc}"}))
        return 2

    if args.pretty:
        print(json.dumps(report, indent=2))
    else:
        print(json.dumps(report, separators=(",", ":")))
    return 1 if args.strict and not report["ok"] else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
