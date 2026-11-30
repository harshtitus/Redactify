"""TRD section 32 — OCR for scanned PDF pages (decision D-b).

A PDF page whose content is a scanned image (no text layer, an invisible text
layer, or a full-page scan) must be OCR'd, matched and redacted in its pixels,
not merely reported. The values live in the image, so the redaction must
destroy the image pixels; a text-layer rewrite alone would leave every value
legible.
"""

import zlib

import pytest

pytestmark = [pytest.mark.integration]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning



# ---------------------------------------------------------------------------
# Fixture builders
# ---------------------------------------------------------------------------

_SCAN_WORDS = ("Invoice total: 4,500 EUR", "Project proposal for review")


def _scan_image(size=(1240, 1754), font_size=72):
    """Render the scan content into a PIL image (the 'scanned page')."""
    from PIL import Image, ImageDraw, ImageFont

    image = Image.new("RGB", size, "white")
    draw = ImageDraw.Draw(image)
    font = ImageFont.load_default(size=font_size)
    y = 200
    for line in _SCAN_WORDS:
        draw.text((100, y), line, fill="black", font=font)
        y += 200
    return image


def _build_scanned_pdf(path, with_text_layer=False):
    """Write a one-page PDF whose page is a full-bleed scanned image."""
    import io

    import pymupdf as fitz

    image = _scan_image()
    buffer = io.BytesIO()
    image.save(buffer, format="PNG")
    png = buffer.getvalue()

    doc = fitz.open()
    page = doc.new_page(width=612, height=792)
    page.insert_image(fitz.Rect(0, 0, 612, 792), stream=png)
    if with_text_layer:
        page.insert_text((72, 60), "A visible text layer sample", fontsize=12)
    doc.save(str(path))
    doc.close()
    return path


class _StubOcrEngine:
    """A deterministic stand-in for the OCR engine.

    Returns two words at fixed pixel positions on a 1240 x 1754 image: one
    high-confidence and one low-confidence, so the box mapping and the
    low-confidence flagging can be asserted without Tesseract.
    """

    name = "stub"

    def available(self):
        return True

    def recognise(self, image):
        from redactify.formats.image_format import OcrWord

        return [
            OcrWord("total", (100, 180, 400, 260), 0.95),
            OcrWord("proposal", (100, 380, 500, 460), 0.40),
        ]


# ---------------------------------------------------------------------------
# Page assessment (mirrors the Rust assess_page: three signals)
# ---------------------------------------------------------------------------


@pytest.mark.requirement("OCR-001")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_a_full_page_scan_is_flagged_for_ocr(tmp_path):
    from redactify.formats.pdf_format import PdfAdapter

    path = _build_scanned_pdf(tmp_path / "scan.pdf")
    adapter = PdfAdapter(path)
    adapter.open()
    assert adapter.pages_needing_ocr == [1]


@pytest.mark.requirement("OCR-001")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_an_ordinary_text_page_is_not_flagged_for_ocr(tmp_path):
    import pymupdf as fitz

    from redactify.formats.pdf_format import PdfAdapter

    path = tmp_path / "text.pdf"
    doc = fitz.open()
    page = doc.new_page(width=612, height=792)
    page.insert_text((72, 100), "an ordinary text page", fontsize=12)
    doc.save(str(path))
    doc.close()

    adapter = PdfAdapter(path)
    adapter.open()
    assert adapter.pages_needing_ocr == []


@pytest.mark.requirement("OCR-001")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_a_full_page_scan_with_a_text_layer_is_flagged_for_ocr(tmp_path):
    from redactify.formats.pdf_format import PdfAdapter

    path = _build_scanned_pdf(tmp_path / "scan.pdf", with_text_layer=True)
    adapter = PdfAdapter(path)
    adapter.open()
    assert adapter.pages_needing_ocr == [1]


# ---------------------------------------------------------------------------
# OCR words become segments mapped back to page coordinates
# ---------------------------------------------------------------------------


@pytest.mark.requirement("OCR-002")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("boundary_value_analysis")
def test_scanned_words_become_segments_in_page_coordinates(tmp_path):
    from redactify.formats.pdf_format import PdfAdapter

    path = _build_scanned_pdf(tmp_path / "scan.pdf")
    adapter = PdfAdapter(path, ocr_engine=_StubOcrEngine())
    adapter.open()

    ocr_segments = [s for s in adapter.segments() if s.segment_type == "pdf_ocr_word"]
    assert len(ocr_segments) == 2

    # The scan image is 1240 x 1754; pymupdf places it on the 612 x 792 page
    # preserving aspect ratio, so the placement rect (not the page box) is
    # what maps a pixel box to page points. Read the rect back from the file.
    import pymupdf as fitz

    with fitz.open(str(path)) as doc:
        rect = doc[0].get_image_rects(doc[0].get_images(full=True)[0][0])[0]
    sx = rect.width / 1240
    sy = rect.height / 1754

    first = ocr_segments[0].location
    assert first["kind"] == "pdf_ocr"
    assert first["page"] == 1
    assert first["bounds"] == pytest.approx(
        [rect.x0 + 100 * sx, rect.y0 + 180 * sy, rect.x0 + 400 * sx, rect.y0 + 260 * sy],
        abs=0.1,
    )
    assert first["band"] == "high"
    assert ocr_segments[1].location["band"] == "low"


# ---------------------------------------------------------------------------
# A matched scanned word is painted out of the image pixels
# ---------------------------------------------------------------------------


def _paint(adapter, word_text):
    from redactify.matcher import Span
    from redactify.models import RedactionRule

    rule = RedactionRule(id="r1", pattern=word_text)
    for segment in adapter.segments():
        if segment.segment_type != "pdf_ocr_word" or segment.text != word_text:
            continue
        start = segment.text.find(word_text)
        adapter.apply(
            {
                segment.segment_id: [
                    Span(
                        start=start,
                        end=start + len(word_text),
                        rule=rule,
                        text=word_text,
                        replacement="[REDACTED]",
                        confidence=1.0,
                        page=segment.page,
                    )
                ]
            }
        )


@pytest.mark.requirement("OCR-003")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_a_matched_scanned_word_is_painted_out_and_saved(tmp_path):
    from PIL import Image

    from redactify.formats.pdf_format import PdfAdapter

    path = _build_scanned_pdf(tmp_path / "scan.pdf")
    adapter = PdfAdapter(path, ocr_engine=_StubOcrEngine())
    adapter.open()

    before = {name: image.tobytes() for name, image in _embedded_images(path)}

    _paint(adapter, "total")
    output = tmp_path / "out.pdf"
    adapter.save(output)

    after = {name: image.tobytes() for name, image in _embedded_images(output)}
    assert set(after) == set(before), "the scan image must still be embedded"
    assert after != before, "the matched region's pixels must be destroyed"


def _embedded_images(path):
    """Yield (resource name, PIL image) for every embedded page image."""
    from pypdf import PdfReader

    reader = PdfReader(str(path))
    for page in reader.pages:
        for image_file in page.images:
            yield image_file.name, image_file.image


# ---------------------------------------------------------------------------
# End-to-end with the real OCR engine (Tesseract)
# ---------------------------------------------------------------------------


@pytest.mark.requires_ocr
@pytest.mark.requirement("OCR-004")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_a_scanned_pdf_is_ocr_redacted_end_to_end(tmp_path):
    """Full run: scan -> OCR -> match -> paint -> save -> independent check."""
    import pymupdf as fitz
    import pytesseract

    from redactify.engine import redact as engine_redact

    path = _build_scanned_pdf(tmp_path / "scan.pdf")
    output = tmp_path / "out.pdf"

    result = engine_redact(
        str(path),
        str(output),
        {
            "rules": [
                {"id": "w1", "pattern": "total", "case_sensitive": False},
                {"id": "w2", "pattern": "proposal", "case_sensitive": False},
            ]
        },
    )

    assert result["success"], result.get("error")
    # The scanned words were matched through OCR and reported.
    texts = [d["text"] for d in result["detections"]]
    assert any("total" in t.lower() for t in texts), texts
    assert any("proposal" in t.lower() for t in texts), texts

    # Independent reader: re-OCR the rendered output page; the values must be
    # gone from the pixels, and no text layer carries them either.
    with fitz.open(str(output)) as doc:
        pixmap = doc[0].get_pixmap(dpi=200)
        residue = pytesseract.image_to_string(
            _pil_from_pixmap(pixmap)
        ).lower()
    assert "total" not in residue
    assert "proposal" not in residue

    # The original scan's bytes must not survive anywhere in the output file.
    original_bytes = _png_of(_scan_image())
    assert original_bytes not in output.read_bytes()


def _pil_from_pixmap(pixmap):
    from PIL import Image

    mode = "RGB" if pixmap.n >= 3 else "L"
    return Image.frombytes(mode, (pixmap.width, pixmap.height), pixmap.samples)


def _png_of(image):
    import io

    buffer = io.BytesIO()
    image.save(buffer, format="PNG")
    return buffer.getvalue()


# ---------------------------------------------------------------------------
# JPEG (DCTDecode) scans - the write-back must survive a non-Flate source
# filter (TRD section 32, decision D-38 in docs/IMPLEMENTATION_DECISIONS.md)
# ---------------------------------------------------------------------------

_JPEG_LINES = ("alpha bravo total", "charlie delta echo", "foxtrot golf hotel")


def _jpeg_scan_image(size=(1240, 1754), font_size=72):
    """Render three lines of text into a PIL image (the scanned page).

    A real TrueType face (load_test_font) renders crisper glyphs than the
    scaled default font, so Tesseract reads the untouched lines reliably.
    """
    from PIL import Image, ImageDraw

    from tests.conftest import load_test_font

    image = Image.new("RGB", size, "white")
    draw = ImageDraw.Draw(image)
    font = load_test_font(font_size)
    y = 200
    for line in _JPEG_LINES:
        draw.text((100, y), line, fill="black", font=font)
        y += 200
    return image


def _build_scan_pdf(path, image, save_format="JPEG", pdf_filter="/DCTDecode"):
    """Write a one-page PDF whose page is a full-bleed scan with a non-Flate
    image filter (JPEG -> DCTDecode, JPEG2000 -> JPXDecode).

    Built by hand with pypdf so the image XObject really carries the named
    filter: pymupdf re-encodes to raw samples, which would not exercise the
    defect.
    """
    import io

    from pypdf import PdfWriter
    from pypdf.generic import DictionaryObject, NameObject, NumberObject, StreamObject

    buffer = io.BytesIO()
    image.convert("RGB").save(buffer, format=save_format)
    raw_scan = buffer.getvalue()

    width, height = image.size
    writer = PdfWriter()
    page = writer.add_blank_page(width=width, height=height)

    xobject = StreamObject()
    xobject.update(
        {
            NameObject("/Type"): NameObject("/XObject"),
            NameObject("/Subtype"): NameObject("/Image"),
            NameObject("/Width"): NumberObject(width),
            NameObject("/Height"): NumberObject(height),
            NameObject("/ColorSpace"): NameObject("/DeviceRGB"),
            NameObject("/BitsPerComponent"): NumberObject(8),
            NameObject("/Filter"): NameObject(pdf_filter),
        }
    )
    xobject.set_data(raw_scan)
    image_ref = writer._add_object(xobject)  # noqa: SLF001

    xobjects = DictionaryObject()
    xobjects[NameObject("/Im0")] = image_ref
    resources = DictionaryObject()
    resources[NameObject("/XObject")] = xobjects
    page[NameObject("/Resources")] = resources

    contents = StreamObject()
    contents.set_data(f"q {width} 0 0 {height} 0 0 cm /Im0 Do Q".encode())
    page[NameObject("/Contents")] = writer._add_object(contents)  # noqa: SLF001

    with open(path, "wb") as handle:
        writer.write(handle)
    return path


def _dark_fraction(pil_image):
    """The fraction of pixels darker than mid-grey."""
    gray = pil_image.convert("L")
    hist = gray.histogram()
    return sum(hist[:128]) / sum(hist)


def _render_page(pdf_path, dpi=150):
    import pymupdf as fitz

    with fitz.open(str(pdf_path)) as doc:
        pixmap = doc[0].get_pixmap(dpi=dpi)
    return _pil_from_pixmap(pixmap)


@pytest.mark.requires_ocr
@pytest.mark.parametrize(
    "save_format,pdf_filter",
    [("JPEG", "/DCTDecode"), ("JPEG2000", "/JPXDecode")],
    ids=["dctdecode", "jpxdecode"],
)
@pytest.mark.requirement("OCR-004")
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_a_non_flate_scan_is_redacted_and_stays_readable(
    tmp_path, save_format, pdf_filter
):
    """A scan whose source filter is not FlateDecode must redact like a PNG.

    Regression (JPEG/DCTDecode): the write-back reused the original DCT
    stream object, and pypdf's EncodedStreamObject.set_data re-encodes
    through the stream's own FlateDecode filter, so the freshly compressed
    pixels were compressed a second occasion. The output page rendered as noise
    (about 99 per cent dark pixels) and the image stream inflated to the
    wrong length. The same fix must hold for JPXDecode.
    """
    import pytesseract
    from pypdf import PdfReader

    from redactify.engine import redact as engine_redact

    image = _jpeg_scan_image()
    path = _build_scan_pdf(
        tmp_path / "scan.pdf", image, save_format=save_format, pdf_filter=pdf_filter
    )
    output = tmp_path / "out.pdf"

    result = engine_redact(
        str(path),
        str(output),
        {"rules": [{"id": "w", "pattern": "total", "case_sensitive": False}]},
    )
    assert result["success"], result.get("error")
    texts = " ".join(d["text"].lower() for d in result["detections"])
    assert "total" in texts, texts

    # (c) the output's dark-pixel fraction stays within a small multiple of
    # the original scan's. A destroyed page is 90+ per cent dark.
    before = _dark_fraction(image)
    rendered = _render_page(output)
    after = _dark_fraction(rendered)
    assert after <= max(0.05, 5 * before), (
        f"the page is destroyed: dark fraction {after:.3f} vs original {before:.3f}"
    )

    # (a) the matched word is gone, (b) every word that was readable before
    # the redaction is still readable after it - both from re-OCR of the
    # rendered pages, independent of the app. The baseline is Tesseract's own
    # reading of the ORIGINAL scan: it may misread a glyph (e.g. "alpha" as
    # "aloha") but it misreads it the same way in both, so the redaction must
    # change nothing else.
    baseline = pytesseract.image_to_string(_render_page(path)).lower()
    residue = pytesseract.image_to_string(rendered).lower()
    assert "total" not in residue, residue
    assert "total" in baseline, baseline

    # A word survives the redaction if the OCR reading of the output matches
    # its baseline reading within one character: OCR versions differ in how
    # they read the synthetic glyphs (5.5.3 reads "alpha" cleanly, 5.3.4
    # reads "aloha"), and the redaction itself must not change that reading.
    # The match is position-free because the painters only touch the matched
    # word's box.
    def tokens(text_value):
        return [w for w in text_value.split() if w.isalpha() and "total" not in w]

    def within_one(a, b):
        if a == b:
            return True
        if abs(len(a) - len(b)) > 1:
            return False
        # One substitution, insertion or deletion.
        i = 0
        while i < min(len(a), len(b)) and a[i] == b[i]:
            i += 1
        if len(a) == len(b):
            return a[i + 1 :] == b[i + 1 :]
        longer, shorter = (a, b) if len(a) > len(b) else (b, a)
        return longer[i + 1 :] == shorter[i:]

    missing = [
        word
        for word in tokens(baseline)
        if not any(within_one(word, other) for other in tokens(residue))
    ]
    assert not missing, (
        f"words readable before the redaction are gone after it: {missing}; "
        f"baseline={baseline!r} residue={residue!r}"
    )

    # (d) the output image decodes to exactly width x height x components.
    # Read the raw XObject stream from the SAVED FILE and inflate it here,
    # independent of the app and of pypdf's image conveniences (its
    # ImageFile.data re-encodes to PNG).
    from pypdf import PdfReader

    reader = PdfReader(str(output))
    xobjects = reader.pages[0]["/Resources"]["/XObject"].get_object()
    streams = [
        ref.get_object()
        for ref in xobjects.values()
        if ref.get_object().get("/Subtype") == "/Image"
    ]
    assert len(streams) == 1
    stream = streams[0]
    assert str(stream["/Filter"]) == "/FlateDecode", stream.get("/Filter")
    assert str(stream["/ColorSpace"]) == "/DeviceRGB"
    assert int(stream["/BitsPerComponent"]) == 8
    width, height = image.size
    decoded = stream.get_data()
    assert len(decoded) == width * height * 3, (
        f"the image stream inflates to {len(decoded)} bytes, "
        f"expected {width * height * 3}"
    )