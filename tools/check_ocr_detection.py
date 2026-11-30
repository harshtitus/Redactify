"""Independent OCR-need assessment for a PDF (uses pymupdf).

Implements, with an independent parser, the same decision the Rust backend
makes (``src-tauri/src/formats/pdf.rs::assess_page``, TRD section 32): a page
requires the OCR path when

1. its text layer yields no non-whitespace characters, or
2. every character is drawn invisibly (render mode 3), or
3. a placed image covers at least ``OCR_IMAGE_COVER_FRACTION`` (50%) of the
   page box — a searchable scan still holds every value in its pixels.

Usage:
    python tools/check_ocr_detection.py <file.pdf>            # per-page table
    python tools/check_ocr_detection.py <file.pdf> --json     # machine-readable
    python tools/check_ocr_detection.py --self-test           # verify the
                                                              algorithm itself

Exit status 0 = success (or all self-test assertions held).
"""

import json
import sys
import tempfile
from pathlib import Path

import pymupdf

OCR_IMAGE_COVER_FRACTION = 0.5


def assess_page(page, page_number):
    """The per-page decision, from pymupdf's own view of the page."""
    text = page.get_text() or ""
    text_chars = sum(1 for ch in text if not ch.isspace())

    # Placed images with their on-page rectangles (includes images inside
    # form XObjects, which the Rust scanner does not descend into: the two
    # views may differ there, and pymupdf's is the more complete one).
    area = abs(page.rect.width * page.rect.height)
    covered = 0.0
    for info in page.get_image_info():
        x0, y0, x1, y1 = info["bbox"]
        rect = pymupdf.Rect(x0, y0, x1, y1) & page.rect
        covered += rect.width * rect.height
    coverage = min(covered / area, 1.0) if area > 0 else 0.0

    # Render mode: get_texttrace marks each span's drawing mode, 3 = invisible.
    invisible_chars = 0
    total_traced = 0
    try:
        for span in page.get_texttrace():
            mode = span.get("type", 0)
            chars = sum(1 for ch in span.get("chars", []) if not str(ch[0]).isspace())
            total_traced += chars
            if mode == 3:
                invisible_chars += chars
    except (AttributeError, KeyError):
        total_traced = text_chars
    invisible_text = total_traced > 0 and invisible_chars == total_traced

    return {
        "page": page_number,
        "text_chars": text_chars,
        "image_coverage": round(coverage, 4),
        "invisible_text": invisible_text,
        "requires_ocr": text_chars == 0 or invisible_text or coverage >= OCR_IMAGE_COVER_FRACTION,
    }


def assess_document(path):
    doc = pymupdf.open(path)
    try:
        return [assess_page(page, index + 1) for index, page in enumerate(doc)]
    finally:
        doc.close()


def make_synthetic_documents(directory):
    """A scanned page (full-page image) and an ordinary text page."""
    scanned = pymupdf.open()
    page = scanned.new_page(width=595, height=842)
    pixmap = pymupdf.Pixmap(pymupdf.csRGB, pymupdf.IRect(0, 0, 595, 842))
    pixmap.set_rect(pixmap.irect, (200, 200, 200))
    page.insert_image(page.rect, pixmap=pixmap)
    page.insert_text((72, 700), "OCR text layer", fontsize=11)
    scanned_path = Path(directory) / "scanned.pdf"
    scanned.save(str(scanned_path))
    scanned.close()

    text = pymupdf.open()
    page = text.new_page(width=595, height=842)
    page.insert_text((72, 700), "Hello world", fontsize=11)
    text_path = Path(directory) / "text.pdf"
    text.save(str(text_path))
    text.close()

    return scanned_path, text_path


def self_test():
    with tempfile.TemporaryDirectory() as directory:
        scanned_path, text_path = make_synthetic_documents(directory)

        scanned = assess_document(str(scanned_path))
        assert len(scanned) == 1, scanned
        assert scanned[0]["requires_ocr"], f"a scan must require OCR: {scanned}"
        assert scanned[0]["image_coverage"] >= OCR_IMAGE_COVER_FRACTION, scanned[0]

        plain = assess_document(str(text_path))
        assert len(plain) == 1, plain
        assert not plain[0]["requires_ocr"], f"plain text needs no OCR: {plain}"

    print("OCR DETECTION SELF-TEST PASSED")


def main():
    if "--self-test" in sys.argv:
        self_test()
        return 0

    paths = [arg for arg in sys.argv[1:] if not arg.startswith("--")]
    if not paths:
        print(__doc__)
        return 2

    as_json = "--json" in sys.argv
    for path in paths:
        pages = assess_document(path)
        required = [p["page"] for p in pages if p["requires_ocr"]]
        if as_json:
            print(json.dumps({"file": path, "pages": pages, "requires_ocr": required}))
            continue
        print(f"===== {path}")
        print(
            f"{'page':>4} {'chars':>6} {'coverage':>9} {'invisible':>9}  requires_ocr"
        )
        for p in pages:
            print(
                f"{p['page']:>4} {p['text_chars']:>6} {p['image_coverage']:>9.4f} "
                f"{str(p['invisible_text']):>9}  {p['requires_ocr']}"
            )
        print(
            f"verdict: {len(required)} page(s) require the OCR path: {required}"
            if required
            else "verdict: no page requires OCR"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
