"""How the Python engine reads PDF text: values drawn as back-to-back pieces
(F38, D-184), hexadecimal strings and two-byte (Type0) fonts. Each is redacted,
verified and restored.
# Oracle: Independent - reads the output with pypdf (content stream and text)
# Technique: error_guessing
"""

from __future__ import annotations

import pytest

pytestmark = [pytest.mark.integration, pytest.mark.requires_pdf]

RULE = {"id": "n", "name": "n", "pattern": "Jane", "match_type": "literal"}

# One-byte font (Helvetica), literal and hexadecimal strings.
PLAIN = b"BT /F1 12 Tf 72 720 Td (Jane) Tj ( Doe) Tj ET"
SPLIT = b"BT /F1 12 Tf 72 720 Td (Ja) Tj (ne) Tj ( Doe) Tj ET"
APART = b"BT /F1 12 Tf 72 720 Td (Ja) Tj 0 -20 Td (ne) Tj ET"
HEX = b"BT /F1 12 Tf 72 720 Td <4A61 6E65> Tj ( Doe) Tj ET"
HEX_SPLIT = b"BT /F1 12 Tf 72 720 Td <4A61> Tj <6E65> Tj ( Doe) Tj ET"

# Two-byte font (Type0, Identity-H) with a ToUnicode map.
GLYPHS = {" ": 3, "D": 0x27, "J": 0x2D, "a": 0x44, "e": 0x48, "n": 0x51, "o": 0x52}


def _codes(text):
    return "".join(f"{GLYPHS[char]:04X}" for char in text).encode("ascii")


CMAP = (
    b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n"
    b"/CMapName /Adobe-Identity-UCS def /CMapType 2 def\n"
    b"1 begincodespacerange <0000> <FFFF> endcodespacerange\n"
    + f"{len(GLYPHS)} beginbfchar\n".encode()
    + b"".join(f"<{code:04X}> <{ord(char):04X}>\n".encode() for char, code in GLYPHS.items())
    + b"endbfchar\nendcmap CMapName currentdict /CMap defineresource pop end end\n"
)
WIDE = b"BT /F1 12 Tf 72 720 Td <" + _codes("Jane Doe") + b"> Tj ET"
WIDE_SPLIT = b"BT /F1 12 Tf 72 720 Td <" + _codes("Ja") + b"> Tj <" + _codes("ne Doe") + b"> Tj ET"


def _font(writer, two_byte):
    from pypdf.generic import (
        ArrayObject,
        DecodedStreamObject,
        DictionaryObject,
        NameObject,
        NumberObject,
        TextStringObject,
    )

    font = DictionaryObject()
    font[NameObject("/Type")] = NameObject("/Font")
    if not two_byte:
        font[NameObject("/Subtype")] = NameObject("/Type1")
        font[NameObject("/BaseFont")] = NameObject("/Helvetica")
        return font
    to_unicode = DecodedStreamObject()
    to_unicode.set_data(CMAP)
    system = DictionaryObject()
    system[NameObject("/Registry")] = TextStringObject("Adobe")
    system[NameObject("/Ordering")] = TextStringObject("Identity")
    system[NameObject("/Supplement")] = NumberObject(0)
    descendant = DictionaryObject()
    descendant[NameObject("/Type")] = NameObject("/Font")
    descendant[NameObject("/Subtype")] = NameObject("/CIDFontType2")
    descendant[NameObject("/BaseFont")] = NameObject("/Arial")
    descendant[NameObject("/CIDSystemInfo")] = system
    font[NameObject("/Subtype")] = NameObject("/Type0")
    font[NameObject("/BaseFont")] = NameObject("/Arial")
    font[NameObject("/Encoding")] = NameObject("/Identity-H")
    font[NameObject("/DescendantFonts")] = ArrayObject([writer._add_object(descendant)])
    font[NameObject("/ToUnicode")] = writer._add_object(to_unicode)
    return font


def _write_pdf(path, content, two_byte=False):
    from pypdf import PageObject, PdfWriter
    from pypdf.generic import DecodedStreamObject, DictionaryObject, NameObject

    writer = PdfWriter()
    page = PageObject.create_blank_page(width=612, height=792)
    fonts = DictionaryObject()
    fonts[NameObject("/F1")] = writer._add_object(_font(writer, two_byte))
    resources = DictionaryObject()
    resources[NameObject("/Font")] = fonts
    page[NameObject("/Resources")] = resources
    stream = DecodedStreamObject()
    stream.set_data(content)
    page[NameObject("/Contents")] = writer._add_object(stream)
    writer.add_page(page)
    with open(path, "wb") as handle:
        writer.write(handle)
    return path


def _content(path):
    from pypdf import PdfReader

    return PdfReader(str(path)).pages[0].get_contents().get_data()


def _text(path):
    from pypdf import PdfReader

    return PdfReader(str(path)).pages[0].extract_text()


def _remaining(path):
    from redactify.models import RedactionRule
    from redactify.verification import _remaining_matches

    return _remaining_matches(path, [RedactionRule(id="n", name="n", pattern="Jane")])


def _reversible_round_trip(temp_dir, source, replacement_mode):
    """Redact reversibly, then restore. Returns the redacted content stream and
    the restored text."""
    from redactify.engine import recover, redact

    redacted = temp_dir / "out.pdf"
    job = {
        "mode": "reversible",
        "password": "correct horse 42",
        "replacement_mode": replacement_mode,
        "rules": [RULE],
    }
    done = redact(str(source), str(redacted), job)
    assert done["success"], done.get("error")
    assert "Jane" not in _text(redacted)
    back = temp_dir / "back.pdf"
    restored = recover(str(redacted), done["recovery_package_path"], "correct horse 42", str(back))
    assert restored["success"], restored.get("error")
    return _content(redacted), _text(back)


# -- values drawn as pieces, and hexadecimal strings -------------------------


@pytest.mark.requirement("PDF-002")
def test_a_value_drawn_as_two_pieces_is_redacted(redaction_engine, temp_dir):
    source = _write_pdf(temp_dir / "split.pdf", SPLIT)
    output = temp_dir / "out.pdf"
    redaction_engine.add_rule({"id": "name", "pattern": "Jane", "case_sensitive": True})

    result = redaction_engine.redact(source, output)

    assert result.success
    assert result.replacement_count == 1
    data = _content(output)
    assert b"(Ja)" not in data and b"(ne)" not in data
    assert b"Doe" in data


@pytest.mark.requirement("PDF-002")
def test_pieces_on_separate_lines_stay_separate(redaction_engine, temp_dir):
    source = _write_pdf(temp_dir / "apart.pdf", APART)
    redaction_engine.add_rule({"id": "name", "pattern": "Jane", "case_sensitive": True})

    result = redaction_engine.redact(source, temp_dir / "out.pdf")

    assert result.replacement_count == 0


@pytest.mark.requirement("PDF-005")
def test_verification_sees_a_split_value(temp_dir):
    assert len(_remaining(_write_pdf(temp_dir / "split.pdf", SPLIT))) == 1


@pytest.mark.requirement("PDF-005")
@pytest.mark.parametrize(
    "content", [PLAIN, SPLIT, HEX, HEX_SPLIT], ids=["plain", "split", "hex", "hex-split"]
)
@pytest.mark.parametrize("replacement_mode", ["char", "fixed"])
def test_a_reversible_pdf_job_is_restored(temp_dir, content, replacement_mode):
    source = _write_pdf(temp_dir / "in.pdf", content)

    written, text = _reversible_round_trip(temp_dir, source, replacement_mode)

    assert b"Ja" not in written and b"4A61" not in written.upper().replace(b" ", b"")
    assert "Jane" in text and "Doe" in text, text


# -- two-byte (Type0) fonts ---------------------------------------------------


@pytest.mark.requirement("PDF-002")
@pytest.mark.parametrize("content", [WIDE, WIDE_SPLIT], ids=["whole", "split"])
def test_a_value_in_a_two_byte_font_is_redacted(temp_dir, content):
    from redactify.engine import redact

    source = _write_pdf(temp_dir / "in.pdf", content, two_byte=True)
    assert "Jane" in _text(source)
    output = temp_dir / "out.pdf"

    done = redact(str(source), str(output), {"mode": "irreversible", "rules": [RULE]})

    assert done["success"], done.get("error")
    assert done["replacement_count"] == 1
    assert "Jane" not in _text(output) and "Doe" in _text(output)
    hex_stream = _content(output).upper()
    assert _codes("Ja") not in hex_stream and _codes("ne") not in hex_stream


@pytest.mark.requirement("PDF-005")
def test_verification_reads_a_two_byte_font(temp_dir):
    assert len(_remaining(_write_pdf(temp_dir / "in.pdf", WIDE, two_byte=True))) == 1


@pytest.mark.requirement("PDF-005")
@pytest.mark.parametrize("replacement_mode", ["char", "fixed"])
def test_a_two_byte_font_value_is_restored(temp_dir, replacement_mode):
    source = _write_pdf(temp_dir / "in.pdf", WIDE, two_byte=True)

    _, text = _reversible_round_trip(temp_dir, source, replacement_mode)

    assert "Jane Doe" in text


@pytest.mark.requirement("PDF-005")
def test_to_unicode_ranges_and_ligatures_are_read():
    from redactify.formats.pdf_format import _FontCodec, _to_unicode_map

    mapping = _to_unicode_map(
        b"1 beginbfrange <0010> <0012> <0041> endbfrange\n"
        b"1 beginbfrange <0020> <0021> [<0061> <00660069>] endbfrange\n"
    )

    assert mapping == {0x10: "A", 0x11: "B", 0x12: "C", 0x20: "a", 0x21: "fi"}
    text, codes = _FontCodec(mapping).decode(bytes.fromhex("00100021"))
    assert text == "Afi" and codes == [b"\x00\x10", b"\x00\x21", b""]


# -- text inside form XObjects ------------------------------------------------


def _write_form_pdf(path, compressed, nested):
    """A page that draws a form showing "Dear Jane"; with ``nested`` the page
    draws an outer form that draws that form."""
    from pypdf import PageObject, PdfWriter
    from pypdf.generic import ArrayObject, DecodedStreamObject, DictionaryObject, FloatObject, NameObject

    writer = PdfWriter()

    def form(content, resources):
        stream = DecodedStreamObject()
        stream.set_data(content)
        stream[NameObject("/Type")] = NameObject("/XObject")
        stream[NameObject("/Subtype")] = NameObject("/Form")
        stream[NameObject("/BBox")] = ArrayObject([FloatObject(0), FloatObject(0), FloatObject(612), FloatObject(792)])
        stream[NameObject("/Resources")] = resources
        return writer._add_object(stream.flate_encode() if compressed else stream)

    fonts = DictionaryObject()
    fonts[NameObject("/F1")] = writer._add_object(_font(writer, False))
    font_resources = DictionaryObject()
    font_resources[NameObject("/Font")] = fonts
    inner = form(b"BT /F1 12 Tf 72 700 Td (Dear Jane) Tj ET", font_resources)
    drawn = inner
    if nested:
        outer_resources = DictionaryObject()
        outer_resources[NameObject("/XObject")] = DictionaryObject({NameObject("/In"): inner})
        drawn = form(b"q /In Do Q", outer_resources)

    page = PageObject.create_blank_page(width=612, height=792)
    resources = DictionaryObject()
    resources[NameObject("/XObject")] = DictionaryObject({NameObject("/Fm"): drawn})
    page[NameObject("/Resources")] = resources
    content = DecodedStreamObject()
    content.set_data(b"q /Fm Do Q")
    page[NameObject("/Contents")] = writer._add_object(content)
    writer.add_page(page)
    with open(path, "wb") as handle:
        writer.write(handle)
    return path


def _form_streams(path):
    """Every form XObject's decoded content in the file, read by pypdf."""
    from pypdf import PdfReader

    reader = PdfReader(str(path))
    found = []
    for number in range(1, int(reader.trailer["/Size"])):
        try:
            obj = reader.get_object(number)
        except Exception:  # noqa: BLE001 - a gap in the object numbers
            continue
        if hasattr(obj, "get_data") and obj.get("/Subtype") == "/Form":
            found.append(obj.get_data())
    return found


FORM_CASES = pytest.mark.parametrize(
    "compressed,nested", [(False, False), (True, False), (True, True)], ids=["plain", "compressed", "nested"]
)


@pytest.mark.requirement("PDF-002")
@FORM_CASES
def test_a_value_inside_a_form_is_redacted(temp_dir, compressed, nested):
    from redactify.engine import redact

    source = _write_form_pdf(temp_dir / "in.pdf", compressed, nested)
    assert "Jane" in _text(source)
    output = temp_dir / "out.pdf"

    done = redact(str(source), str(output), {"mode": "irreversible", "rules": [RULE]})

    assert done["success"], done.get("error")
    assert done["replacement_count"] == 1
    assert "Jane" not in _text(output) and "Dear" in _text(output)
    streams = _form_streams(output)
    assert streams and not any(b"Jane" in data for data in streams)


@pytest.mark.requirement("PDF-005")
def test_verification_reads_a_form(temp_dir):
    assert len(_remaining(_write_form_pdf(temp_dir / "in.pdf", True, True))) == 1


@pytest.mark.requirement("PDF-005")
@pytest.mark.parametrize("replacement_mode", ["char", "fixed"])
def test_a_value_inside_a_form_is_restored(temp_dir, replacement_mode):
    source = _write_form_pdf(temp_dir / "in.pdf", True, True)

    _, text = _reversible_round_trip(temp_dir, source, replacement_mode)

    assert "Dear Jane" in text


# -- one-byte fonts with a custom encoding --------------------------------------

CUSTOM = b"BT /F1 12 Tf 72 720 Td <01020304> Tj ( Doe) Tj ET"
ONE_BYTE_CMAP = (
    b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n"
    b"1 begincodespacerange <00> <FF> endcodespacerange\n"
    b"1 beginbfrange <20> <7E> <0020> endbfrange\n"
    b"4 beginbfchar <01> <004A> <02> <0061> <03> <006E> <04> <0065> endbfchar\n"
    b"endcmap CMapName currentdict /CMap defineresource pop end end\n"
)


def _write_custom_font_pdf(path, kind):
    """Helvetica drawing "Jane" with codes 1-4: mapped by a ``/Differences``
    table, or by a one-byte ToUnicode map."""
    from pypdf import PageObject, PdfWriter
    from pypdf.generic import ArrayObject, DecodedStreamObject, DictionaryObject, NameObject, NumberObject

    writer = PdfWriter()
    font = _font(writer, False)
    if kind == "differences":
        encoding = DictionaryObject()
        encoding[NameObject("/Type")] = NameObject("/Encoding")
        encoding[NameObject("/BaseEncoding")] = NameObject("/WinAnsiEncoding")
        encoding[NameObject("/Differences")] = ArrayObject(
            [NumberObject(1), NameObject("/J"), NameObject("/a"), NameObject("/n"), NameObject("/e")]
        )
        font[NameObject("/Encoding")] = encoding
    else:
        to_unicode = DecodedStreamObject()
        to_unicode.set_data(ONE_BYTE_CMAP)
        font[NameObject("/ToUnicode")] = writer._add_object(to_unicode)
    page = PageObject.create_blank_page(width=612, height=792)
    fonts = DictionaryObject()
    fonts[NameObject("/F1")] = writer._add_object(font)
    resources = DictionaryObject()
    resources[NameObject("/Font")] = fonts
    page[NameObject("/Resources")] = resources
    stream = DecodedStreamObject()
    stream.set_data(CUSTOM)
    page[NameObject("/Contents")] = writer._add_object(stream)
    writer.add_page(page)
    with open(path, "wb") as handle:
        writer.write(handle)
    return path


CUSTOM_FONTS = pytest.mark.parametrize("kind", ["differences", "to-unicode"])


@pytest.mark.requirement("PDF-002")
@CUSTOM_FONTS
def test_a_value_in_a_custom_encoded_font_is_redacted(temp_dir, kind):
    from redactify.engine import redact

    source = _write_custom_font_pdf(temp_dir / "in.pdf", kind)
    assert "Jane" in _text(source)
    output = temp_dir / "out.pdf"

    done = redact(str(source), str(output), {"mode": "irreversible", "rules": [RULE]})

    assert done["success"], done.get("error")
    assert done["replacement_count"] == 1
    assert "Jane" not in _text(output) and "Doe" in _text(output)
    assert b"01020304" not in _content(output).upper()


@pytest.mark.requirement("PDF-005")
@CUSTOM_FONTS
@pytest.mark.parametrize("replacement_mode", ["char", "fixed"])
def test_a_value_in_a_custom_encoded_font_is_restored(temp_dir, kind, replacement_mode):
    source = _write_custom_font_pdf(temp_dir / "in.pdf", kind)

    _, text = _reversible_round_trip(temp_dir, source, replacement_mode)

    assert "Jane Doe" in text
