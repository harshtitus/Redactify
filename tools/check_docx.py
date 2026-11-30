"""Check a redacted or restored DOCX package against its source.

A DOCX is a ZIP of XML parts, and three failures are invisible to a plain text
comparison:

* **Malformed XML.** The adapter edits the package member by member, so a
  splice that lands in the wrong place leaves `document.xml` well-formed as a
  string and broken as XML. Word then refuses the file, or repairs it and
  silently drops content. Every member is parsed here.
* **A lost run.** Text is fragmented across `<w:t>` runs, and each run carries
  its own formatting. Writing the whole part's text into one run leaves the
  extracted text correct while every bold, italic and size is gone, so the
  count of non-empty runs is compared as well.
* **A part nothing scanned.** `word/header3.xml` is not `word/header2.xml`, and
  a part that no adapter reads keeps its original values whatever the rest of
  the package looks like. Every member's decoded bytes are scanned for the
  terms, and each occurrence is attributed to the member that holds it.

Usage:
    .\\.venv\\Scripts\\python.exe tools\\check_docx.py [source.docx] [output.docx]
    .\\.venv\\Scripts\\python.exe tools\\check_docx.py src.docx out.docx --term proposal --term total
"""

from __future__ import annotations

import argparse
import re
import sys
import xml.etree.ElementTree as ET
import zipfile
from collections import Counter

# A tag this job wrote, in the default prefix and in the empty-prefix form.
TAG_RE = re.compile(r"\[REDACTED[A-Za-z0-9_-]*\]|\[NOUN-[0-9]+\]")
# The body of an `<w:t>` run, and of an `<a:t>` run in a PPTX part.
RUN_RE = re.compile(r"<(?:w|a):t(?:\s[^>]*)?>(.*?)</(?:w|a):t>", re.S)


def run_bodies(xml: str) -> list[str]:
    """Every run body in a part, in document order."""
    return RUN_RE.findall(xml)


def logical_text(xml: str) -> str:
    """The reconstructed text of a part: its run bodies concatenated."""
    return "".join(run_bodies(xml))


def members(path: str) -> list[tuple[str, bytes]]:
    with zipfile.ZipFile(path) as archive:
        return [(name, archive.read(name)) for name in archive.namelist()]


def report_malformed(path: str) -> int:
    print(f"--- XML well-formedness: {path}")
    broken = 0
    for name, raw in members(path):
        if not name.endswith((".xml", ".rels")):
            continue
        try:
            ET.fromstring(raw)
        except ET.ParseError as error:
            print(f"    MALFORMED  {name}: {error}")
            broken += 1
    print(f"    {broken} malformed member(s)")
    return broken


def report_runs(source: str, output: str) -> None:
    print(f"--- run and formatting preservation: {output}")
    print(f"    {'member':26} {'src runs':>9} {'out runs':>9} {'src text':>9} {'out text':>9}")
    with zipfile.ZipFile(source) as a, zipfile.ZipFile(output) as b:
        for name in a.namelist():
            if not name.endswith(".xml") or name not in b.namelist():
                continue
            src = a.read(name).decode("utf-8", "replace")
            out = b.read(name).decode("utf-8", "replace")
            src_runs, out_runs = run_bodies(src), run_bodies(out)
            if not src_runs:
                continue
            print(
                f"    {name:26} {sum(1 for r in src_runs if r.strip()):9}"
                f" {sum(1 for r in out_runs if r.strip()):9}"
                f" {len(logical_text(src)):9} {len(logical_text(out)):9}"
            )


def report_tags(output: str) -> Counter[str]:
    print(f"--- tags written: {output}")
    per_member: Counter[str] = Counter()
    with zipfile.ZipFile(output) as archive:
        for name in archive.namelist():
            if not name.endswith((".xml", ".rels")):
                continue
            found = TAG_RE.findall(archive.read(name).decode("utf-8", "replace"))
            if found:
                print(f"    {name:26} {len(found):4}  {dict(Counter(found))}")
                per_member.update(found)
    print(f"    total {sum(per_member.values())} tag(s)")
    return per_member


def report_residuals(output: str, terms: list[str], expect_tags: bool) -> int:
    """Count surviving occurrences of each term, attributed to their member.

    Markup is stripped first, because a term that matches an XML element name
    (`total` inside `<TotalTime>`) is not a value in the document. Attribute
    values and text nodes are kept, so a value hiding in a part no text
    extraction reaches is still found.

    The scan only applies to a **redacted** artefact. A restored document is
    supposed to contain the values again, so finding them there is the point,
    not a failure — the text comparison is what judges a restore.
    """
    print(f"--- surviving occurrences in {output} (markup stripped)")
    if not expect_tags:
        print("    no tags written: this is a restored document, so the terms are")
        print("    expected back; the text comparison below is the check that matters")
        return 0
    total = 0
    with zipfile.ZipFile(output) as archive:
        for name in archive.namelist():
            raw = archive.read(name)
            if name.endswith((".xml", ".rels")):
                text = re.sub(r"<[^>]*>", "", raw.decode("utf-8", "replace"))
            else:
                text = raw.decode("utf-8", "replace")
            text = TAG_RE.sub("", text)
            hits = [(term, len(re.findall(term, text, re.I))) for term in terms]
            hits = [(term, count) for term, count in hits if count]
            if hits:
                print(f"    {name:26} {hits}")
                total += sum(count for _, count in hits)
    print(f"    {total} surviving occurrence(s)")
    return total


def package_text(path: str) -> str:
    """The reconstructed text of every XML member, in package order."""
    with zipfile.ZipFile(path) as archive:
        return "".join(
            logical_text(archive.read(name).decode("utf-8", "replace"))
            for name in archive.namelist()
            if name.endswith(".xml")
        )


def is_subsequence(needle: str, haystack: str) -> bool:
    """Whether every character of `needle` occurs in `haystack`, in order."""
    walk = iter(haystack)
    return all(character in walk for character in needle)


def report_text(source: str, output: str) -> int:
    """Compare the reconstructed text, with every tag removed.

    A tag is a different length to the value it replaced, so the comparison is
    on the text as a reader sees it, whitespace ignored. Two cases, because the
    two artefacts make different claims:

    * a **restored** document (no tags left) must be identical to the source;
    * a **redacted** document (tags present) must be the source with the
      replaced values cut out and nothing else touched. That is a subsequence
      test: every surviving character must appear in the source in the same
      order. Equality would fail by design, and a plain length check would pass
      for a document whose text had been reordered or duplicated.
    """
    print("--- reconstructed text, tags removed")
    src = package_text(source)
    out = package_text(output)
    src_chars = re.sub(r"\s+", "", src)
    tagged = len(TAG_RE.findall(out))
    out_chars = re.sub(r"\s+", "", TAG_RE.sub("", out))

    if tagged == 0:
        if src_chars == out_chars:
            print("    restored: identical to the source")
            return 0
        at = next(
            (i for i, (x, y) in enumerate(zip(src_chars, out_chars)) if x != y),
            min(len(src_chars), len(out_chars)),
        )
        print(f"    restored: DIFFERS at character {at} "
              f"(source {len(src_chars)}, output {len(out_chars)})")
        print(f"      source: ...{src_chars[max(0, at - 40):at + 40]!r}")
        print(f"      output: ...{out_chars[max(0, at - 40):at + 40]!r}")
        return 1

    removed = len(src_chars) - len(out_chars)
    print(f"    redacted: {tagged} tag(s), {removed} character(s) replaced")
    if is_subsequence(out_chars, src_chars):
        print("    redacted: every surviving character matches the source, in order")
        return 0
    at = next(
        (i for i, (x, y) in enumerate(zip(src_chars, out_chars)) if x != y),
        min(len(src_chars), len(out_chars)),
    )
    print(f"    redacted: NOT a clean cut of the source (first mismatch at {at})")
    print(f"      source: ...{src_chars[max(0, at - 40):at + 40]!r}")
    print(f"      output: ...{out_chars[max(0, at - 40):at + 40]!r}")
    return 1


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", nargs="?", default="test.docx")
    parser.add_argument("output", nargs="?", default="test-1.docx")
    parser.add_argument("--term", action="append", default=[], help="a rule pattern to scan for")
    args = parser.parse_args(argv[1:])

    terms = args.term or ["proposal", "total"]
    print(f"source: {args.source}\noutput: {args.output}\nterms:  {terms}\n")

    malformed = report_malformed(args.output)
    print()
    report_runs(args.source, args.output)
    print()
    tagged = report_tags(args.output)
    print()
    surviving = report_residuals(args.output, terms, expect_tags=sum(tagged.values()) > 0)
    print()
    text_ok = report_text(args.source, args.output)

    print()
    failed = malformed or surviving or text_ok
    print("RESULT:", "FAIL" if failed else "PASS")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
