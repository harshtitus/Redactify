"""Compare text spans (word boxes) between test.pdf, test.pdf.labelled.pdf and test-output.pdf.

Checks:
1. Words that are NOT filter words: identical text AND position?
2. Where filter words were: what does the output have there (label? blank?)
3. Line-level: does spacing/leading shift vs original?
4. Tag overlaps: do redaction tags overlap other text?
"""
import os
import re
import sys

import pymupdf

FILTER_WORDS = {"total", "proposal", "proposals"}

REQUIRED = ["test.pdf", "test-output.pdf", "test.pdf.labelled.pdf"]

missing = [f for f in REQUIRED if not os.path.isfile(f)]
if missing:
    print(f"compare_layouts: missing input file(s): {', '.join(missing)}")
    sys.exit(2)

def words_of(path):
    d = pymupdf.open(path)
    out = {}
    for i in range(d.page_count):
        ws = d[i].get_text("words")  # (x0,y0,x1,y1, word, block, line, word_no)
        out[i] = [(round(w[0],1), round(w[1],1), round(w[2],1), round(w[3],1), w[4]) for w in ws]
    return d, out

def intersect(a, b):
    x0 = max(a[0], b[0]); y0 = max(a[1], b[1])
    x1 = min(a[2], b[2]); y1 = min(a[3], b[3])
    if x1 <= x0 or y1 <= y0:
        return 0.0
    return (x1 - x0) * (y1 - y0)

TAG_RE = re.compile(r"^\[REDACTED", re.I)

def check_tag_overlaps(d, pages, name):
    """Check if redaction tags overlap other text."""
    print(f"=== {name}: tag overlaps other text? ===")
    overlaps = 0
    for p, ws in pages.items():
        tags = [w for w in ws if TAG_RE.match(w[4])]
        for t in tags:
            for other in ws:
                if other is t or TAG_RE.match(other[4]):
                    continue
                area = intersect(t, other)
                if area > 1.0:
                    overlaps += 1
                    if overlaps <= 8:
                        print(f"  p{p+1}: tag {t[4]!r} box=({t[0]:.0f},{t[1]:.0f},{t[2]:.0f},{t[3]:.0f}) "
                              f"overlaps {other[4]!r} box=({other[0]:.0f},{other[1]:.0f},{other[2]:.0f},{other[3]:.0f}) area={area:.0f}pt2")
    print(f"  TOTAL tag/other-text overlaps: {overlaps}")
    return overlaps

def tag_widths(pages, tag_pattern):
    """Extract unique tag word widths."""
    widths = sorted({round(t[2]-t[0],1) for ws in pages.values() for t in ws if tag_pattern.match(t[4])})
    return widths[:20]

orig_d, orig = words_of("test.pdf")
out_d, out = words_of("test-output.pdf")
lab_d, lab = words_of("test.pdf.labelled.pdf")

# --- 1. non-filter words: identical set per page? ---
for name, data in (("test-output.pdf", out), ("test.pdf.labelled.pdf", lab)):
    total_mismatch = 0
    pos_mismatch = 0
    for p in orig:
        o_set = {w for w in orig[p] if w[4].strip().lower().strip('.,:;()') not in FILTER_WORDS}
        n_set = {w for w in data.get(p, []) if w[4].strip().lower().strip('.,:;()') not in FILTER_WORDS}
        only_o = o_set - n_set
        only_n = n_set - o_set
        total_mismatch += len(only_o) + len(only_n)
        if only_o or only_n:
            print(f"[{name}] page {p+1}: non-filter word diffs: only_orig={len(only_o)} only_new={len(only_n)}")
            for w in list(only_o)[:3]: print("   orig:", w)
            for w in list(only_n)[:3]: print("   new :", w)
    print(f"[{name}] TOTAL non-filter word mismatches: {total_mismatch}")

# --- 2. what replaced a filter word (page 1, word 'proposal' in title) ---
print("\n--- filter-word neighbourhoods, page 1 (y-sorted lines) ---")
def show_lines(data, p, y0, y1, name):
    ws = sorted([w for w in data.get(p, []) if y0 <= w[1] <= y1], key=lambda w: (w[1], w[0]))
    line = ""
    last_y = None
    for w in ws:
        if last_y is not None and abs(w[1]-last_y) > 2:
            print(f"   [{name}] {line}")
            line = ""
        line += (" " if line else "") + w[4]
        last_y = w[1]
    if line: print(f"   [{name}] {line}")

for p in range(2):
    ys = [w[1] for w in orig[p] if w[4].strip().lower().strip('.,:;()') in FILTER_WORDS]
    if not ys: continue
    print(f"page {p+1}: filter words at y={sorted(set(ys))[:6]}")
    for y in sorted(set(ys))[:3]:
        show_lines(orig, p, y-2, y+2, "orig")
        show_lines(out, p, y-2, y+2, "out ")
        show_lines(lab, p, y-2, y+2, "lab ")
        print()

# --- 3. drawings (redaction boxes) in output ---
print("--- drawings on page 1 ---")
for name, d in (("test-output.pdf", out_d), ("test.pdf.labelled.pdf", lab_d)):
    dr = d[0].get_drawings()
    print(f"[{name}] {len(dr)} drawings; fills:", [tuple(round(c,2) for c in (dd.get('fill') or ())) for dd in dr[:5]])

# --- 4. text of page 1 raw extraction side by side ---
print("\n--- raw extraction page 1 ---")
print("[orig]:", repr(orig_d[0].get_text()[:400]))
print("[out ]:", repr(out_d[0].get_text()[:400]))
print("[lab ]:", repr(lab_d[0].get_text()[:400]))

# --- 5. Tag overlap checks (from check_overlap.py) ---
print()
check_tag_overlaps(lab_d, lab, "CURRENT (test.pdf.labelled.pdf)")
check_tag_overlaps(out_d, out, "EXPECTED (test-output.pdf)")

print("\n=== current tag word widths (pt) ===")
print(tag_widths(lab, TAG_RE))
print("=== expected tag word widths (pt) ===")
print(tag_widths(out, re.compile(r"\[NOUN-")))
