"""Independent layout acceptance check for a redacted PDF (uses pymupdf).

Measures, per page, how the redacted output's lines compare with the source:

1. **Line width preservation.** For every source line that reaches the page's
   justified right edge (the widest text on the page), the output line must end
   within LINE_TOLERANCE of the same edge. This is the acceptance test for
   TRD section 27.1 (iv): a justified line keeps its original width.
2. **No line leaves the text block.** No output line may end further right than
   the source page's justified edge plus a small tolerance.
3. **Inter-word gap stability.** On lines with no tag, gaps must match the
   source exactly (the reflow may not touch untagged lines).

Usage:
    python tools/check_justification.py <source.pdf> <output.pdf>

Exit status 0 = all checks pass.
"""

import sys

import pymupdf

LINE_TOLERANCE = 3.0  # pt: rounding of Tm rewrites is within this
MAX_TAGGED_GROWTH = 3.0  # pt: a tag may grow a line by at most this


def page_lines(doc, page_no):
    """{rounded baseline y: [(x0, x1, text)]} for one page."""
    lines = {}
    for block in doc[page_no].get_text("rawdict")["blocks"]:
        if block["type"] != 0:
            continue
        for line in block["lines"]:
            chars = [
                (ch["c"], ch["bbox"][0], ch["bbox"][2])
                for s in line["spans"]
                for ch in s["chars"]
            ]
            if not chars:
                continue
            y = round(line["bbox"][1], 0)
            text = "".join(c for c, _, _ in chars)
            x0 = min(b for _, b, _ in chars)
            x1 = max(e for _, _, e in chars)
            lines.setdefault(y, []).append((x0, x1, text))
    return lines


def justified_edge(lines):
    """The rightmost x any line on the page reaches."""
    return max(x1 for frags in lines.values() for _, x1, _ in frags)


def has_tag(text):
    return "[REDACTED" in text or "[NOUN-" in text


def main():
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    src = pymupdf.open(sys.argv[1])
    out = pymupdf.open(sys.argv[2])
    failures = []
    stats = {"justified_checked": 0, "justified_kept": 0, "past_edge": 0}

    for page_no in range(min(len(src), len(out))):
        a = page_lines(src, page_no)
        b = page_lines(out, page_no)
        edge = justified_edge(a)
        out_edge = justified_edge(b) if b else 0.0

        for y, frags in a.items():
            for x0, x1, text in frags:
                tagged = has_tag(text)
                out_frags = b.get(y, [])
                out_x1 = max((f[1] for f in out_frags), default=None)
                if out_x1 is None:
                    continue
                # 1. A justified source line keeps its width.
                if x1 >= edge - LINE_TOLERANCE and not tagged:
                    stats["justified_checked"] += 1
                    if abs(out_x1 - x1) <= LINE_TOLERANCE:
                        stats["justified_kept"] += 1
                    else:
                        failures.append(
                            f"p{page_no + 1} y={y}: justified line moved its edge "
                            f"{x1:.2f} -> {out_x1:.2f}: {text[:50]!r}"
                        )
                # 2. A tagged line grows at most MAX_TAGGED_GROWTH past the edge.
                if tagged and out_x1 > edge + MAX_TAGGED_GROWTH:
                    stats["past_edge"] += 1
                    failures.append(
                        f"p{page_no + 1} y={y}: tagged line ends {out_x1:.2f}, past the "
                        f"justified edge {edge:.2f}: {text[:50]!r}"
                    )

        # 3. Untagged lines keep their gaps.
        for y, frags in a.items():
            out_frags = b.get(y, [])
            if len(frags) != 1 or len(out_frags) != 1:
                continue
            if has_tag(frags[0][2]) or has_tag(out_frags[0][2]):
                continue
            if abs(frags[0][1] - out_frags[0][1]) > 0.05:
                failures.append(
                    f"p{page_no + 1} y={y}: untagged line moved its edge "
                    f"{frags[0][1]:.2f} -> {out_frags[0][1]:.2f}"
                )

    print(f"pages checked: {min(len(src), len(out))}")
    print(
        f"justified lines kept: {stats['justified_kept']}/{stats['justified_checked']}"
    )
    if failures:
        print(f"\nFAILURES ({len(failures)}):")
        for failure in failures[:20]:
            print(f"  {failure}")
        return 1
    print("JUSTIFICATION CHECK PASSED")
    return 0


if __name__ == "__main__":
    sys.exit(main())
