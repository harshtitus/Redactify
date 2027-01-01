"""F38 (D-184): a value a PDF draws as back-to-back pieces is still found.

``(Ja) Tj (ne) Tj`` draws "Jane" with no move of the pen between the pieces.
The Python engine must redact it and its verification must see it.
# Oracle: Independent - reads the output content stream with pypdf
# Technique: error_guessing
"""

from __future__ import annotations

import pytest

pytestmark = [pytest.mark.integration, pytest.mark.requires_pdf]

SPLIT = b"BT /F1 12 Tf 72 720 Td (Ja) Tj (ne) Tj ( Doe) Tj ET"
APART = b"BT /F1 12 Tf 72 720 Td (Ja) Tj 0 -20 Td (ne) Tj ET"


def _write_pdf(path, content):
    from pypdf import PageObject, PdfWriter
    from pypdf.generic import DecodedStreamObject, DictionaryObject, NameObject

    writer = PdfWriter()
    page = PageObject.create_blank_page(width=612, height=792)
    font = DictionaryObject()
    font[NameObject("/Type")] = NameObject("/Font")
    font[NameObject("/Subtype")] = NameObject("/Type1")
    font[NameObject("/BaseFont")] = NameObject("/Helvetica")
    fonts = DictionaryObject()
    fonts[NameObject("/F1")] = writer._add_object(font)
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


@pytest.mark.requirement("PDF-005")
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


@pytest.mark.requirement("PDF-005")
def test_pieces_on_separate_lines_stay_separate(redaction_engine, temp_dir):
    source = _write_pdf(temp_dir / "apart.pdf", APART)
    redaction_engine.add_rule({"id": "name", "pattern": "Jane", "case_sensitive": True})

    result = redaction_engine.redact(source, temp_dir / "out.pdf")

    assert result.replacement_count == 0


def test_verification_sees_a_split_value(temp_dir):
    from redactify.models import RedactionRule
    from redactify.verification import _remaining_matches

    source = _write_pdf(temp_dir / "split.pdf", SPLIT)
    rule = RedactionRule(id="name", name="name", pattern="Jane")

    assert len(_remaining_matches(source, [rule])) == 1
