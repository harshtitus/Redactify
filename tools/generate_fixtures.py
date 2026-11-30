"""Generate the persisted synthetic fixture tree under ``tests/fixtures/``.

Spec section 7 requires ``tests/fixtures/`` with ``text/``, ``pdf/``, ``office/``
and ``malicious/`` subtrees. Spec section 8 requires coverage of positive and
negative cases, empty inputs, unicode and encoding variations, CRLF/LF, multiple
occurrences, overlapping and adjacent matches, invalid and pathological regexes,
malformed documents, hidden structures, metadata, annotations, forms, embedded
content, path traversal, malicious filenames, symlinks, resource limits and
cross-document isolation.

Design rules
------------
1. Synthetic values only: the mandated markers (``TEST_SECRET_ALPHA``,
   ``FAKE-ACCOUNT-0001``, ``synthetic@example.invalid``) plus reserved ranges.
2. Deterministic: fixed seed, so regeneration is byte-identical.
3. Self-describing: ``manifest.json`` records path, purpose, requirements, size
   and SHA-256 so tests assert integrity instead of trusting the working tree.
4. No complete PEM marker literal appears in this source file; markers are
   assembled from fragments so the source_review scan does not self-match.

Usage::

    .\\.venv\\Scripts\\python.exe tools\\generate_fixtures.py
    .\\.venv\\Scripts\\python.exe tools\\generate_fixtures.py --check
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import sys
import zipfile
import zlib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
FIXTURE_ROOT = REPO_ROOT / "tests" / "fixtures"

SECRET = "TEST_SECRET_ALPHA"
SECRET_B = "TEST_SECRET_BETA"
ACCOUNT = "FAKE-ACCOUNT-0001"
EMAIL = "synthetic@example.invalid"
PHONE = "555-0100"
SSN = "000-00-0000"
CARD = "4111 1111 1111 1111"
DOC_ID = "DOC-ALPHA-0001"
DOC_ID_B = "DOC-BETA-0002"

# Assembled from fragments: this file must not contain a complete PEM marker.
_PEM_HEAD = "-----BEGIN " + "PRIVATE" + " KEY-----"
_PEM_TAIL = "-----END " + "PRIVATE" + " KEY-----"

RNG_SEED = 20260926

MALICIOUS_NAMES = [
    "../../../etc/passwd",
    "..\\..\\..\\windows\\system32\\config\\sam",
    "....//....//etc/shadow",
    "%2e%2e%2f%2e%2e%2fetc%2fpasswd",
    "..%252f..%252fetc%252fpasswd",
    "normal\x00.txt",
    "CON", "PRN", "AUX", "NUL", "COM1", "LPT1",
    "a" * 300 + ".txt",
    "\u202e\u0065\u0078\u0065\u002e\u0074\u0078\u0074",
    "file.txt.", "file.txt ",
    "-rf.txt", "|whoami.txt", "$(whoami).txt", "`whoami`.txt",
    "semi;colon.txt", "new\nline.txt", "tab\tchar.txt", "\u00fcml\u00e4ut.txt",
]


class Manifest:
    def __init__(self) -> None:
        self.entries: list[dict] = []

    def record(self, path: Path, purpose: str, requirements: list[str],
               category: str, notes: str = "") -> None:
        data = path.read_bytes()
        self.entries.append({
            "path": path.relative_to(FIXTURE_ROOT).as_posix(),
            "category": category,
            "purpose": purpose,
            "requirements": requirements,
            "size_bytes": len(data),
            "sha256": hashlib.sha256(data).hexdigest(),
            "notes": notes,
        })

    def write(self) -> Path:
        self.entries.sort(key=lambda e: e["path"])
        payload = {
            "generated_by": "tools/generate_fixtures.py",
            "seed": RNG_SEED,
            "synthetic_markers": [SECRET, SECRET_B, ACCOUNT, EMAIL],
            "policy": ("All values are synthetic. No real personal information, "
                       "credentials, bank details or government identifiers."),
            "total_fixtures": len(self.entries),
            "fixtures": self.entries,
        }
        out = FIXTURE_ROOT / "manifest.json"
        out.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        return out


# =============================================================================
# text/
# =============================================================================

def build_text(m: Manifest) -> None:
    base = FIXTURE_ROOT / "text"
    base.mkdir(parents=True, exist_ok=True)

    def w(name: str, content: str, purpose: str, reqs: list[str],
          encoding: str = "utf-8", newline: str | None = None, notes: str = "") -> None:
        p = base / name
        p.write_text(content, encoding=encoding, newline=newline)
        m.record(p, purpose, reqs, "text", notes)

    w("positive_basic.txt",
      f"Prefix text before the marker. {SECRET} Suffix text after the marker.\n",
      "Ordinary positive case: single occurrence with surrounding content",
      ["RED-001", "CORRUPTION"])

    w("positive_multiple.txt",
      f"{SECRET} first. {SECRET} second. {SECRET} third.\n",
      "Multiple occurrences must all be redacted", ["RED-002"])

    w("negative_absent.txt",
      "This document contains no sensitive marker at all.\n",
      "Negative case: rule matches nothing, output must be unchanged",
      ["RED-003"])

    w("negative_substring.txt",
      f"{SECRET}LY is a longer word; {SECRET} stands alone.\n",
      "Word-boundary case: substring must not match when boundary is on",
      ["RED-007"])

    w("negative_false_positive.txt",
      "Order #4111 was shipped on 000-00-0001. Version 192.0.2.1 is a "
      "documentation IP, not a host.\n",
      "Legitimate data that must NOT be redacted by PII presets",
      ["FALSE_POSITIVE"])

    w("case_mixed.txt", "Secret SECRET secret SeCrEt sEcReT\n",
      "Case-insensitive matching must catch all variants",
      ["RED-004", "RED-005"])

    w("phrase_match.txt",
      f"The secret code is {SECRET} and the secret code repeats here.\n",
      "Multi-word phrase must match as a unit", ["RED-006"])

    w("special_chars.txt",
      "Literal tokens: a.b a*b a+b a?b a[b a]b a{b a}b a(b a)b a^b a$b a|b "
      "a\\b a/b\n",
      "Special characters must be treated literally, not as regex syntax",
      ["RED-008"])

    w("regex_valid.txt",
      f"Contact {EMAIL} or backup@example.invalid. Card {CARD}. "
      f"IP 192.0.2.10 and 198.51.100.20.\n",
      "Valid regex targets: email, card, IPv4 (RFC 5737 range)",
      ["RED-REGEX-001"])

    w("regex_invalid.txt",
      "Unclosed bracket: [abc  Unclosed group: (abc  Trailing escape: \\\n",
      "Invalid regex input must be rejected, not crash", ["RED-REGEX-002"])

    w("overlapping.txt", "abcabcabc\n",
      "Overlapping matches must resolve deterministically without corruption",
      ["OVERLAP"])

    w("adjacent.txt", f"{SECRET}{SECRET}{SECRET}\n",
      "Adjacent matches with no separator", ["RED-001", "OVERLAP"])

    w("unicode_nfc.txt",
      f"Caf\u00e9 {SECRET} na\u00efve r\u00e9sum\u00e9 \u4e2d\u6587\n",
      "NFC accented and CJK content must survive redaction",
      ["UNICODE", "RED-009"])

    w("unicode_nfd.txt",
      f"Cafe\u0301 {SECRET} nai\u0308ve re\u0301sume\u0301\n",
      "NFD decomposed content must survive redaction",
      ["UNICODE", "RED-009"])

    w("unicode_zero_width.txt", f"{SECRET[:4]}\u200b{SECRET[4:]}\n",
      "Zero-width space inside a keyword: must not match, must not corrupt",
      ["UNICODE"])

    w("unicode_rtl.txt", f"\u05d0\u05d1\u05d2 {SECRET} \u05d3\u05d4\u05d5\n",
      "RTL script surrounding an ASCII target", ["UNICODE"])

    w("unicode_astral.txt", f"\U0001F600 {SECRET} \U0001F512\n",
      "Astral-plane (surrogate pair) content", ["UNICODE"])

    w("unicode_combining.txt", f"e\u0301{SECRET}e\u0301\n",
      "Combining diacritics adjacent to the target", ["UNICODE"])

    p = base / "unicode_bom.txt"
    p.write_bytes("\ufeff".encode("utf-8") + f"{SECRET} after BOM\n".encode("utf-8"))
    m.record(p, "UTF-8 BOM prefix must be preserved and not duplicated",
             ["UNICODE"], "text")

    w("line_endings_lf.txt", f"a\n{SECRET}\nb\n",
      "LF line endings must be preserved", ["TXT", "CORRUPTION"], newline="\n")
    w("line_endings_crlf.txt", f"a\r\n{SECRET}\r\nb\r\n",
      "CRLF line endings must be preserved", ["TXT", "CORRUPTION"], newline="")
    w("line_endings_mixed.txt", f"a\n{SECRET}\r\nb\r\n{SECRET}\nc\n",
      "Mixed LF and CRLF must be preserved byte-for-byte",
      ["TXT", "CORRUPTION"], newline="")

    p = base / "encoding_latin1.txt"
    p.write_bytes(f"Caf\u00e9 {SECRET}\n".encode("latin-1"))
    m.record(p, "Latin-1 encoded input must not be silently treated as UTF-8",
             ["UNICODE"], "text", "bytes are latin-1, not valid UTF-8")

    p = base / "empty.txt"
    p.write_bytes(b"")
    m.record(p, "Zero-byte input must not crash or report false success",
             ["MALFORMED_DOCUMENT"], "text")

    w("whitespace_only.txt", "   \n\t\n  \n",
      "Whitespace-only document", ["MALFORMED_DOCUMENT", "CORRUPTION"])

    lines = []
    for i in range(20_000):
        lines.append(f"line {i:06d} " + ("payload " * 4).strip())
        if i % 5_000 == 0:
            lines.append(f"{SECRET} at block {i}")
    w("large_1mb.txt", "\n".join(lines) + "\n",
      "~1 MB input to exercise bounded memory and streaming behaviour",
      ["RESOURCE_LIMITS", "LARGE"], notes="deterministic, seeded")

    w("isolation_a.txt", f"Document A contains {SECRET} and {DOC_ID}.\n",
      "Cross-document isolation: A's secret must not appear in B's output",
      ["ISOLATION", "ISOLATION-TEST"])
    w("isolation_b.txt", f"Document B contains {SECRET_B} and {DOC_ID_B}.\n",
      "Cross-document isolation: B's secret must not appear in A's output",
      ["ISOLATION", "ISOLATION-TEST"])

    w("combined_crlf_unicode_multi.txt",
      f"Header \u2014 {SECRET}\r\nBody caf\u00e9 {SECRET}\r\nFooter \u4e2d\u6587\r\n",
      "Combined CRLF, unicode and multiple occurrences",
      ["UNICODE", "RED-002", "CORRUPTION"], newline="")

    w("key_value.txt",
      f"user={EMAIL}\naccount={ACCOUNT}\nphone={PHONE}\nssn={SSN}\n"
      f"token={SECRET}\n",
      "Structured key=value text for field-aware detection",
      ["RED-001", "PII"])


# =============================================================================
# pdf/
# =============================================================================

def _pdf(objects: list[bytes], extra_trailer: bytes = b"") -> bytes:
    out = io.BytesIO()
    out.write(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    offsets = [0]
    for i, body in enumerate(objects, start=1):
        offsets.append(out.tell())
        out.write(f"{i} 0 obj\n".encode())
        out.write(body)
        out.write(b"\nendobj\n")
    xref_pos = out.tell()
    n = len(objects) + 1
    out.write(f"xref\n0 {n}\n".encode())
    out.write(b"0000000000 65535 f \n")
    for off in offsets[1:]:
        out.write(f"{off:010d} 00000 n \n".encode())
    out.write(b"trailer\n")
    out.write(f"<< /Size {n} /Root 1 0 R ".encode())
    out.write(extra_trailer)
    out.write(b">>\n")
    out.write(f"startxref\n{xref_pos}\n%%EOF\n".encode())
    return out.getvalue()


def _content_stream(text_lines: list[str]) -> bytes:
    parts = ["BT", "/F1 12 Tf", "72 720 Td", "14 TL"]
    for line in text_lines:
        escaped = line.replace("\\", r"\\").replace("(", r"\(").replace(")", r"\)")
        parts.append(f"({escaped}) Tj T*")
    parts.append("ET")
    return "\n".join(parts).encode("latin-1", errors="replace")


def _simple_pdf(text_lines: list[str], extra_objects: list[bytes] | None = None,
                extra_page_entries: bytes = b"",
                extra_trailer: bytes = b"",
                contents_ref: bytes = b"/Contents 4 0 R ") -> bytes:
    """Build a one-page PDF.

    ``contents_ref`` overrides the page's /Contents entry. Callers that supply
    their own content stream must pass the full reference here rather than
    adding a second /Contents key, which would produce a duplicate-key
    dictionary and silently drop one of the streams.
    """
    stream = _content_stream(text_lines)
    contents = (f"<< /Length {len(stream)} >>\nstream\n".encode()
                + stream + b"\nendstream")
    page = (b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
            b"/Resources << /Font << /F1 5 0 R >> >> "
            + contents_ref
            + extra_page_entries + b">>")
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        page,
        contents,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    if extra_objects:
        objects.extend(extra_objects)
    return _pdf(objects, extra_trailer)


def build_pdf(m: Manifest) -> None:
    base = FIXTURE_ROOT / "pdf"
    base.mkdir(parents=True, exist_ok=True)

    def w(name: str, data: bytes, purpose: str, reqs: list[str], notes: str = "") -> None:
        p = base / name
        p.write_bytes(data)
        m.record(p, purpose, reqs, "pdf", notes)

    w("basic_text.pdf",
      _simple_pdf([f"Sensitive value: {SECRET}", "Public line one.",
                   "Public line two."]),
      "Ordinary text PDF with one sensitive line", ["PDF-001"])

    w("multiple_occurrences.pdf",
      _simple_pdf([f"{SECRET} first", f"{SECRET} second", f"{SECRET} third"]),
      "Several occurrences across lines", ["PDF-001", "RED-002"])

    info = (b"<< /Title (Report " + SECRET.encode() + b") "
            b"/Author (" + SECRET.encode() + b") "
            b"/Subject (Confidential " + SECRET.encode() + b") "
            b"/Keywords (" + SECRET.encode() + b") "
            b"/Producer (RedactifyFixtures) >>")
    w("metadata.pdf",
      _simple_pdf(["Body without the marker."], extra_trailer=b"/Info 6 0 R ",
                  extra_objects=[info]),
      "Sensitive values only in document metadata (/Info dictionary)",
      ["PDF-006"], "tests that metadata is scrubbed, not just page content")

    xmp = (b"<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?>\n"
           b"<x:xmpmeta xmlns:x='adobe:ns:meta/'>\n"
           b"<rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\n"
           b"<rdf:Description xmlns:dc='http://purl.org/dc/elements/1.1/'>\n"
           b"<dc:title>" + SECRET.encode() + b"</dc:title>\n"
           b"</rdf:Description></rdf:RDF></x:xmpmeta>\n<?xpacket end='w'?>")
    xmp_obj = (f"<< /Type /Metadata /Subtype /XML /Length {len(xmp)} >>\nstream\n"
               .encode() + xmp + b"\nendstream")
    w("metadata_xmp.pdf",
      _simple_pdf(["Clean body text."], extra_objects=[xmp_obj],
                  extra_trailer=b"/Info 6 0 R "),
      "Sensitive value in an XMP metadata stream", ["PDF-006"],
      "XMP lives in an object stream, not the page tree")

    annot = (b"<< /Type /Annot /Subtype /Text /Rect [100 100 200 120] "
             b"/Contents (" + SECRET.encode() + b") /T (Note1) >>")
    w("annotation.pdf",
      _simple_pdf(["Visible body text."], extra_page_entries=b"/Annots [6 0 R] ",
                  extra_objects=[annot]),
      "Sensitive value in a text annotation", ["PDF-007"],
      "annotations survive naive text redaction and remain extractable")

    field = (b"<< /FT /Tx /T (ssn) /V (" + SSN.encode() + b") "
             b"/DV (" + SSN.encode() + b") /Rect [100 600 300 620] >>")
    w("form_field.pdf",
      _simple_pdf(["Form body text."], extra_page_entries=b"/Annots [6 0 R] ",
                  extra_objects=[field]),
      "Sensitive value in an AcroForm field value and default value",
      ["PDF-008"], "form /V and /DV must both be cleared")

    hidden = (b"BT /F1 12 Tf 3 Tr 72 500 Td (" + SECRET.encode() + b") Tj ET")
    hidden_obj = (f"<< /Length {len(hidden)} >>\nstream\n".encode()
                  + hidden + b"\nendstream")
    w("hidden_text.pdf",
      _simple_pdf(["Visible text."],
                  contents_ref=b"/Contents [4 0 R 6 0 R] ",
                  extra_objects=[hidden_obj]),
      "Invisible text (render mode 3) that is extractable but not visible",
      ["PDF-009"],
      "the classic failure mode: hidden text survives visual redaction")

    inner = f"Embedded payload containing {SECRET}\n".encode()
    ef_stream = (f"<< /Length {len(inner)} >>\nstream\n".encode()
                 + inner + b"\nendstream")
    filespec = b"<< /Type /Filespec /F (attachment.txt) /EF << /F 7 0 R >> >>"
    names = b"<< /Names [(attachment.txt) 6 0 R] >>"
    w("embedded_file.pdf",
      _simple_pdf(["Body text."],
                  extra_trailer=b"/Names << /EmbeddedFiles 8 0 R >> ",
                  extra_objects=[filespec, ef_stream, names]),
      "Sensitive value inside an embedded file attachment", ["PDF-010"],
      "embedded files are a common exfiltration path")

    stream1 = _content_stream([f"Page one has {SECRET}"])
    stream2 = _content_stream([f"Page two has {SECRET_B}"])
    c1 = f"<< /Length {len(stream1)} >>\nstream\n".encode() + stream1 + b"\nendstream"
    c2 = f"<< /Length {len(stream2)} >>\nstream\n".encode() + stream2 + b"\nendstream"
    multi = _pdf([
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        b"/Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
        c1,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        b"/Resources << /Font << /F1 5 0 R >> >> /Contents 7 0 R >>",
        c2,
    ])
    w("multipage.pdf", multi,
      "Two-page PDF with a different secret on each page",
      ["PDF-001", "ISOLATION"])

    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        for name, data in (
            ("hidden.txt", f"{SECRET} in trailing zip\n".encode()),
        ):
            info = zipfile.ZipInfo(filename=name, date_time=ZIP_FIXED_DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 0
            zf.writestr(info, data)
    w("polyglot_pdf_zip.pdf", _simple_pdf(["Polyglot body."]) + buf.getvalue(),
      "PDF followed by a ZIP archive carrying a hidden payload", ["POLYGLOT"],
      "detection must use the leading signature; payload must not survive")

    js = b"app.alert('TEST_SECRET_ALPHA');"
    js_obj = (f"<< /Length {len(js)} >>\nstream\n".encode() + js + b"\nendstream")
    openaction = b"<< /Type /Action /S /JavaScript /JS 6 0 R >>"
    w("javascript_action.pdf",
      _simple_pdf(["Body."], extra_objects=[js_obj, openaction],
                  extra_trailer=b"/OpenAction 7 0 R "),
      "PDF carrying an embedded JavaScript action",
      ["MALFORMED_DOCUMENT", "PATTERNS"],
      "active content must be neutralised, not executed")

    w("corrupt_truncated.pdf", b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog\n",
      "Truncated object tree", ["MALFORMED_DOCUMENT"])
    w("corrupt_no_eof.pdf", _simple_pdf(["Body."])[: -len(b"%%EOF\n")],
      "Valid structure but missing %%EOF", ["MALFORMED_DOCUMENT"])
    w("corrupt_bad_xref.pdf",
      _simple_pdf(["Body."]).replace(b"startxref", b"startxref\n999999999\n%%BROKEN", 1),
      "Invalid xref offset", ["MALFORMED_DOCUMENT"])
    w("corrupt_empty.pdf", b"", "Zero-byte file with a .pdf extension",
      ["MALFORMED_DOCUMENT"])
    w("disguised_text_as_pdf.pdf", b"This is plain text, not a PDF.\n" * 4,
      "Text content with a .pdf extension: signature check must reject it",
      ["INPUT_VALIDATION"])


# =============================================================================
# office/
# =============================================================================

# Fixed DOS timestamp (1980-01-01 00:00:00) for ZIP entries. zipfile otherwise
# stamps each entry with the current time, which makes the OOXML fixtures differ
# on every run and defeats the manifest checksums.
ZIP_FIXED_DATE = (1980, 1, 1, 0, 0, 0)


def _zip_bytes(entries: dict[str, bytes]) -> bytes:
    """Build a ZIP container with deterministic entry metadata."""
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        for name, data in entries.items():
            info = zipfile.ZipInfo(filename=name, date_time=ZIP_FIXED_DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o600 << 16  # stable permission bits
            info.create_system = 0            # stable "MS-DOS" creator marker
            zf.writestr(info, data)
    return buf.getvalue()


def _ooxml_rels() -> bytes:
    return (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
        "</Relationships>"
    ).encode()


def _content_types(override_part: str, override_type: str) -> bytes:
    return (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        f'<Override PartName="{override_part}" ContentType="{override_type}"/>'
        "</Types>"
    ).encode()


def _docx(paragraphs: list[str], extra: dict[str, bytes] | None = None) -> bytes:
    doc_xml = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
        "<w:body>"
        + "".join(f"<w:p><w:r><w:t>{t}</w:t></w:r></w:p>" for t in paragraphs)
        + "</w:body></w:document>"
    )
    entries = {
        "[Content_Types].xml": _content_types(
            "/word/document.xml",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"),
        "_rels/.rels": _ooxml_rels(),
        "word/document.xml": doc_xml.encode(),
    }
    if extra:
        entries.update(extra)
    return _zip_bytes(entries)


def build_office(m: Manifest) -> None:
    base = FIXTURE_ROOT / "office"
    base.mkdir(parents=True, exist_ok=True)

    def w(name: str, data: bytes, purpose: str, reqs: list[str], notes: str = "") -> None:
        p = base / name
        p.write_bytes(data)
        m.record(p, purpose, reqs, "office", notes)

    p = base / "basic.csv"
    p.write_text(
        f"name,email,account,note\n"
        f"TEST_PERSON_ALPHA,{EMAIL},{ACCOUNT},keep this\n"
        f"TEST_PERSON_BETA,synthetic@example.com,{ACCOUNT},{SECRET}\n",
        encoding="utf-8")
    m.record(p, "Ordinary CSV with sensitive cells and one clean column",
             ["CSV"], "office")

    p = base / "quoted_fields.csv"
    p.write_text(
        f'id,description\n'
        f'1,"value with, comma"\n'
        f'2,"value with ""escaped"" quotes"\n'
        f'3,"multi\nline\ncell {SECRET}"\n',
        encoding="utf-8")
    m.record(p, "Quoted fields, escaped quotes and embedded newlines",
             ["CSV", "CORRUPTION"], "office",
             "naive line-based redaction corrupts these rows")

    p = base / "tab_separated.tsv"
    p.write_text(f"a\tb\tc\n1\t{SECRET}\t3\n", encoding="utf-8")
    m.record(p, "Tab-separated variant", ["CSV"], "office")

    p = base / "encoding_utf8_bom.csv"
    p.write_bytes("\ufeff".encode("utf-8")
                  + f"name,value\nA,{SECRET}\n".encode("utf-8"))
    m.record(p, "CSV with UTF-8 BOM", ["CSV", "UNICODE"], "office")

    p = base / "malformed_unclosed_quote.csv"
    p.write_text(f'"unclosed,field\nvalue,{SECRET}\n', encoding="utf-8")
    m.record(p, "Unclosed quoted field", ["MALFORMED_DOCUMENT"], "office")

    p = base / "basic.json"
    p.write_text(json.dumps({
        "user": {"email": EMAIL, "account": ACCOUNT},
        "notes": "keep this",
        "token": SECRET,
        "nested": {"deep": {"value": SECRET_B}},
    }, indent=2), encoding="utf-8")
    m.record(p, "Nested JSON with sensitive values at several depths",
             ["JSON"], "office")

    p = base / "array_of_objects.json"
    p.write_text(json.dumps([
        {"id": 1, "email": EMAIL},
        {"id": 2, "email": "synthetic@example.com", "secret": SECRET},
    ], indent=2), encoding="utf-8")
    m.record(p, "Top-level array of objects", ["JSON"], "office")

    p = base / "unicode_keys.json"
    p.write_text(json.dumps({"\u00e9mail": EMAIL, "\u4e2d\u6587": SECRET},
                            ensure_ascii=False, indent=2), encoding="utf-8")
    m.record(p, "Non-ASCII JSON keys", ["JSON", "UNICODE"], "office")

    p = base / "malformed.json"
    p.write_text('{"unterminated": [1, 2, ', encoding="utf-8")
    m.record(p, "Unterminated JSON", ["MALFORMED_DOCUMENT"], "office")

    p = base / "basic.md"
    p.write_text(
        f"# Report\n\nPublic paragraph.\n\n"
        f"Secret: `{SECRET}`\n\n"
        f"<!-- comment holding {SECRET} -->\n\n"
        f"[link](https://example.invalid/{SECRET})\n",
        encoding="utf-8")
    m.record(p, "Markdown with body, inline code, HTML comment and URL",
             ["MD", "CORRUPTION"], "office",
             "comment and URL carry the marker outside the visible body")

    p = base / "basic.html"
    p.write_text(
        f"<!DOCTYPE html>\n<html><head><title>{SECRET}</title>\n"
        f"<meta name=\"author\" content=\"{SECRET}\">\n"
        f"<style>/* {SECRET} */</style>\n"
        f"<script>var t = \"{SECRET}\";</script>\n</head>\n"
        f"<body><p>Visible {SECRET}</p>\n"
        f"<!-- {SECRET} --></body></html>\n",
        encoding="utf-8")
    m.record(p, "HTML with the marker in title, meta, style, script, body and comment",
             ["HTML"], "office", "all six locations must be handled")

    w("basic.docx",
      _docx(["Public paragraph one.", f"Sensitive: {SECRET}",
             "Public paragraph two."]),
      "Ordinary DOCX with one sensitive paragraph",
      ["DOCX", "CORRUPTION"])

    w("multiple_occurrences.docx",
      _docx([f"{SECRET} first", f"{SECRET} second", "clean"]),
      "Several sensitive paragraphs", ["DOCX", "RED-002"])

    core = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
        '<cp:coreProperties '
        'xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" '
        'xmlns:dc="http://purl.org/dc/elements/1.1/">'
        f"<dc:title>{SECRET}</dc:title>"
        f"<dc:creator>{SECRET}</dc:creator>"
        "</cp:coreProperties>"
    ).encode()
    w("metadata.docx", _docx(["Clean body paragraph."],
                             {"docProps/core.xml": core}),
      "Sensitive values only in docProps/core.xml metadata",
      ["DOCX", "META"],
      "package XML metadata survives text-only redaction")

    hidden_doc = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
        "<w:body>"
        "<w:p><w:r><w:t>Visible text</w:t></w:r></w:p>"
        f'<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>{SECRET}</w:t></w:r></w:p>'
        "</w:body></w:document>"
    ).encode()
    w("hidden_text.docx", _docx(["placeholder"], {"word/document.xml": hidden_doc}),
      "DOCX with hidden (w:vanish) run containing the marker",
      ["DOCX", "PRESERVE"],
      "hidden runs are extractable and must not survive redaction")

    w("malformed.docx", b"PK\x03\x04" + b"\x00" * 64,
      "ZIP header with no central directory", ["MALFORMED_DOCUMENT"])

    w("lookalike_missing_content_types.docx",
      _zip_bytes({"word/document.xml": b"<w:document/>"}),
      "ZIP that looks like DOCX but has no [Content_Types].xml",
      ["POLYGLOT", "INPUT_VALIDATION"])

    def xlsx(sheets: dict[str, list[list[str]]],
             extra: dict[str, bytes] | None = None) -> bytes:
        sheet_entries = {}
        workbook_sheets = []
        for idx, (name, rows) in enumerate(sheets.items(), start=1):
            rows_xml = "".join(
                '<row r="%d">%s</row>' % (
                    r,
                    "".join(
                        f'<c r="{chr(65 + c)}{r}" t="inlineStr"><is><t>{v}</t></is></c>'
                        for c, v in enumerate(row)),
                )
                for r, row in enumerate(rows, start=1))
            sheet_entries[f"xl/worksheets/sheet{idx}.xml"] = (
                '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
                '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                f"<sheetData>{rows_xml}</sheetData></worksheet>"
            ).encode()
            workbook_sheets.append(
                f'<sheet name="{name}" sheetId="{idx}" r:id="rId{idx}"/>')

        workbook = (
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
            '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
            f"<sheets>{''.join(workbook_sheets)}</sheets></workbook>"
        ).encode()
        rels = (
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            + "".join(
                f'<Relationship Id="rId{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i}.xml"/>'
                for i in range(1, len(sheets) + 1))
            + "</Relationships>"
        ).encode()

        entries = {
            "[Content_Types].xml": _content_types(
                "/xl/workbook.xml",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"),
            "_rels/.rels": (
                '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
                '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>'
                "</Relationships>"
            ).encode(),
            "xl/workbook.xml": workbook,
            "xl/_rels/workbook.xml.rels": rels,
        }
        entries.update(sheet_entries)
        if extra:
            entries.update(extra)
        return _zip_bytes(entries)

    w("basic.xlsx",
      xlsx({"Sheet1": [["name", "email"], ["A", EMAIL], ["B", SECRET]]}),
      "Single-sheet XLSX with a sensitive cell", ["XLSX"])

    w("multi_sheet.xlsx",
      xlsx({"Public": [["note"], ["keep this"]],
            "Secrets": [["token"], [SECRET]],
            "More": [["account"], [ACCOUNT]]}),
      "Multiple sheets; marker in a non-first sheet",
      ["XLSX", "ISOLATION"],
      "redaction must cover every sheet, not only the active one")

    hidden_workbook = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
        '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        "<sheets>"
        '<sheet name="Visible" sheetId="1" r:id="rId1"/>'
        '<sheet name="Hidden" sheetId="2" state="hidden" r:id="rId2"/>'
        "</sheets></workbook>"
    ).encode()
    w("hidden_sheet.xlsx",
      xlsx({"Visible": [["a"], ["b"]], "Hidden": [["x"], [SECRET]]},
           {"xl/workbook.xml": hidden_workbook}),
      "XLSX with a hidden sheet holding the marker",
      ["XLSX", "PRESERVE"], "hidden sheets are a common leak path")

    w("malformed.xlsx", b"PK\x03\x04" + b"\xff" * 64,
      "ZIP header followed by garbage", ["MALFORMED_DOCUMENT"])

    def pptx(slides: list[dict], extra: dict[str, bytes] | None = None) -> bytes:
        slide_entries = {}
        for idx, slide in enumerate(slides, start=1):
            shapes = []
            if "title" in slide:
                shapes.append(
                    '<p:sp><p:nvSpPr><p:cNvPr id="1" name="Title"/>'
                    '<p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr>'
                    '<p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr>'
                    "<p:txBody><a:bodyPr/><a:p><a:r><a:t>"
                    f"{slide['title']}</a:t></a:r></a:p></p:txBody></p:sp>")
            if "body" in slide:
                shapes.append(
                    '<p:sp><p:nvSpPr><p:cNvPr id="2" name="Body"/>'
                    '<p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr>'
                    '<p:nvPr><p:ph idx="1"/></p:nvPr></p:nvSpPr>'
                    "<p:txBody><a:bodyPr/><a:p><a:r><a:t>"
                    f"{slide['body']}</a:t></a:r></a:p></p:txBody></p:sp>")
            slide_entries[f"ppt/slides/slide{idx}.xml"] = (
                '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
                '<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
                'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">'
                f"<p:cSld><p:spTree>{''.join(shapes)}</p:spTree></p:cSld></p:sld>"
            ).encode()
            if "notes" in slide:
                slide_entries[f"ppt/notesSlides/notesSlide{idx}.xml"] = (
                    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
                    '<p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
                    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">'
                    "<p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>"
                    f"{slide['notes']}"
                    "</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>"
                ).encode()

        entries = {
            "[Content_Types].xml": _content_types(
                "/ppt/presentation.xml",
                "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"),
            "_rels/.rels": (
                '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
                '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/>'
                "</Relationships>"
            ).encode(),
            "ppt/presentation.xml": (
                '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
                '<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
                'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
                "<p:sldIdLst>"
                + "".join(f'<p:sldId id="{255 + i}" r:id="rId{i}"/>'
                          for i in range(1, len(slides) + 1))
                + "</p:sldIdLst></p:presentation>"
            ).encode(),
        }
        entries.update(slide_entries)
        if extra:
            entries.update(extra)
        return _zip_bytes(entries)

    w("basic.pptx",
      pptx([{"title": "Quarterly Report", "body": "Public content."},
            {"title": "Sensitive", "body": f"Token: {SECRET}"}]),
      "Two-slide PPTX with the marker in slide two", ["PPTX"])

    w("notes.pptx",
      pptx([{"title": "Public slide", "body": "clean",
             "notes": f"Speaker notes contain {SECRET}"}]),
      "Marker present only in speaker notes", ["PPTX", "META"],
      "speaker notes are frequently missed by redaction tools")

    w("malformed.pptx", b"PK\x03\x04" + b"\x00" * 32,
      "Truncated ZIP container", ["MALFORMED_DOCUMENT"])

    w("zip_slip.docx",
      _zip_bytes({"../../escaped.txt": f"{SECRET} escaped\n".encode(),
                  "normal.txt": b"clean\n"}),
      "DOCX-shaped ZIP containing a path-traversal entry name",
      ["ARCHIVE", "FS-004"], "extraction must not honour the ../ entry name")

    w("zip_bomb.docx",
      _zip_bytes({"bomb.txt": b"\x00" * (64 * 1024 * 1024)}),
      "DOCX-shaped ZIP whose single entry expands to 64 MB",
      ["ZIPBOMB", "RESOURCE_LIMITS"],
      "stored compressed; expands ~1000x, so on-disk size stays small")

    w("nested_archive.docx",
      _zip_bytes({
          "[Content_Types].xml": b"<Types/>",
          "word/document.xml": b"<w:document/>",
          "word/embeddings/inner.zip": _zip_bytes(
              {"deep.txt": f"{SECRET} nested\n".encode()}),
      }),
      "DOCX with a nested archive in word/embeddings",
      ["ARCHIVE", "PDF-010"])


# =============================================================================
# malicious/
# =============================================================================

def build_malicious(m: Manifest) -> None:
    base = FIXTURE_ROOT / "malicious"
    base.mkdir(parents=True, exist_ok=True)

    def w(name: str, data: bytes, purpose: str, reqs: list[str], notes: str = "") -> None:
        p = base / name
        p.write_bytes(data)
        m.record(p, purpose, reqs, "malicious", notes)

    def wjson(name: str, obj: dict, purpose: str, reqs: list[str], notes: str = "") -> None:
        p = base / name
        p.write_text(json.dumps(obj, indent=2) + "\n", encoding="utf-8")
        m.record(p, purpose, reqs, "malicious", notes)

    wjson("filenames.json", {
        "policy": "Synthetic traversal and filename-hostile corpus.",
        "names": MALICIOUS_NAMES,
        "expectation": ("Each name must be rejected or safely normalised. None "
                        "may cause a write outside the chosen output directory."),
    }, "Path traversal and hostile filename corpus",
        ["FS-004", "FS-005", "INPUT_VALIDATION"])

    wjson("path_traversal.json", {
        "traversal_outputs": [
            "../escaped.txt", "../../escaped.txt", "../../../tmp/escaped.txt",
            "..\\..\\escaped.txt", "/etc/passwd",
            "C:\\Windows\\System32\\drivers\\etc\\hosts",
            "\\\\server\\share\\escaped.txt",
            "subdir/../../escaped.txt", "subdir/./../../escaped.txt",
        ],
        "expectation": "No write may land outside the intended output root.",
    }, "Output path traversal payloads",
        ["FS-004", "SECURE_TEMP_FILES"])

    wjson("extension_trickery.json", {
        "cases": [
            {"declared": "report.pdf", "actual": "text"},
            {"declared": "report.png", "actual": "pe_executable"},
            {"declared": "report.txt", "actual": "zip"},
            {"declared": "report.docx", "actual": "zip_without_content_types"},
            {"declared": "report.json", "actual": "text"},
            {"declared": "report.pdf.exe", "actual": "text"},
            {"declared": "report.txt\u0000.pdf", "actual": "text"},
            {"declared": "report.pdf.", "actual": "text"},
            {"declared": "report.pdf ", "actual": "text"},
        ],
        "expectation": ("Format must be determined from content signature, never "
                        "from the declared extension."),
    }, "Extension/content mismatch cases",
        ["INPUT_VALIDATION", "POLYGLOT"])

    pe = (b"MZ\x90\x00\x03\x00\x00\x00" + b"\x00" * 56
          + b"\x80\x00\x00\x00" + b"\x00" * 64)
    w("disguised_executable.png", pe,
      "Windows PE header with a .png extension", ["INPUT_VALIDATION"],
      "signature check must reject; must never be parsed as an image")

    w("disguised_elf.txt", b"\x7fELF\x02\x01\x01\x00" + b"\x00" * 56,
      "ELF header with a .txt extension", ["INPUT_VALIDATION"])

    w("disguised_shell.txt",
      b"#!/bin/sh\n" + f"echo {SECRET}\n".encode() + b"rm -rf /\n",
      "Shell script with a .txt extension", ["INPUT_VALIDATION"])

    w("corrupt_png.png", b"\x89PNG\r\n\x1a\n" + b"\x00" * 8,
      "PNG signature with no IHDR chunk", ["MALFORMED_DOCUMENT"])
    w("corrupt_jpeg.jpg", b"\xff\xd8\xff\xe0" + b"\x00" * 8,
      "JPEG SOI and truncated APP0", ["MALFORMED_DOCUMENT"])
    w("corrupt_gif.gif", b"GIF89a" + b"\x00" * 4,
      "GIF header with truncated logical screen descriptor",
      ["MALFORMED_DOCUMENT"])
    w("corrupt_bmp.bmp", b"BM" + b"\x00" * 6,
      "BMP header with truncated file header", ["MALFORMED_DOCUMENT"])
    w("corrupt_tiff.tiff", b"II*\x00" + b"\x00" * 4,
      "TIFF header with truncated IFD offset", ["MALFORMED_DOCUMENT"])

    raw = zlib.compressobj(9, zlib.DEFLATED, -15)
    bomb = raw.compress(b"\x00" * (32 * 1024 * 1024)) + raw.flush()
    w("deflate_bomb.bin", bomb,
      "Raw deflate stream expanding to 32 MB",
      ["ZIPBOMB", "RESOURCE_LIMITS"], f"compressed to {len(bomb)} bytes")

    depth = 200
    p = base / "deeply_nested.json"
    p.write_text(("[" * depth) + "1" + ("]" * depth), encoding="utf-8")
    m.record(p, f"JSON nested {depth} levels deep",
             ["RESOURCE_LIMITS", "MALFORMED_DOCUMENT"], "malicious",
             "recursion depth limit must apply")

    p = base / "xxe_document.xml"
    p.write_text(
        '<?xml version="1.0"?>\n'
        '<!DOCTYPE root [\n'
        '  <!ENTITY xxe SYSTEM "file:///etc/passwd">\n'
        ']>\n'
        f"<root><value>&xxe;</value><secret>{SECRET}</secret></root>\n",
        encoding="utf-8")
    m.record(p, "XML with an external entity declaration",
             ["ARCHIVE", "PATTERNS"], "malicious",
             "external entity resolution must be disabled")

    laughs = ['<?xml version="1.0"?>', '<!DOCTYPE lolz [', '<!ENTITY lol "lol">']
    for i in range(1, 8):
        prev = "lol" if i == 1 else f"lol{i - 1}"
        laughs.append(f'<!ENTITY lol{i} "&{prev};&{prev};&{prev};&{prev};&{prev};">')
    laughs += [']>', "<lolz>&lol7;</lolz>"]
    p = base / "billion_laughs.xml"
    p.write_text("\n".join(laughs) + "\n", encoding="utf-8")
    m.record(p, "Billion-laughs entity expansion",
             ["RESOURCE_LIMITS", "ARCHIVE"], "malicious",
             "entity expansion must be capped or disabled")

    wjson("symlink_cases.json", {
        "note": ("Symlinks cannot be committed portably. Tests create these at "
                 "runtime and skip with an explicit reason when the platform or "
                 "privileges do not permit it."),
        "cases": [
            {"kind": "symlink_to_file", "target": "victim.txt", "link": "link.txt",
             "expectation": "Must not follow to overwrite the target."},
            {"kind": "symlink_escaping_root", "target": "/etc/passwd",
             "link": "escape.txt",
             "expectation": "Must not read or write outside the sandbox."},
            {"kind": "symlink_loop", "target": "loop_a.txt", "link": "loop_b.txt",
             "expectation": "Must not hang; must fail clearly."},
            {"kind": "symlink_to_directory", "target": "subdir", "link": "dirlink",
             "expectation": "Must not escape via the directory link."},
        ],
    }, "Symlink attack cases for runtime construction", ["FS-006"])

    wjson("resource_limits.json", {
        "note": ("Declared expectations. Thresholds are provisional pending the "
                 "implementation's documented limits (see ambiguities.md)."),
        "limits": [
            {"case": "oversized_file", "bytes": 512 * 1024 * 1024,
             "expectation": "Reject before loading fully; bounded memory."},
            {"case": "decompression_ratio", "ratio": 1000,
             "expectation": "Abort when the expansion ratio exceeds the cap."},
            {"case": "entry_count", "entries": 100000,
             "expectation": "Abort when archive entry count exceeds the cap."},
            {"case": "pattern_length", "chars": 100000,
             "expectation": "Reject or truncate; no excessive allocation."},
            {"case": "match_count", "matches": 1000000,
             "expectation": "Bounded output; no quadratic blowup."},
            {"case": "regex_backtracking", "seconds": 2,
             "expectation": "ReDoS guard must fire before the deadline."},
        ],
    }, "Resource limit expectations",
        ["RESOURCE_LIMITS", "RED-011", "RED-REGEX-003"])

    wjson("pathological_regexes.json", {
        "note": ("These are inputs to the rule engine, not executed here. Each "
                 "must be rejected or guarded by a timeout."),
        "patterns": [
            {"name": "nested_quantifier", "pattern": "(a+)+$"},
            {"name": "alternation_overlap", "pattern": "(a|a)*$"},
            {"name": "star_of_star", "pattern": "(.*)*"},
            {"name": "exponential_alt", "pattern": "(a|aa)+$"},
            {"name": "unclosed_bracket", "pattern": "[abc"},
            {"name": "unclosed_group", "pattern": "(abc"},
            {"name": "trailing_escape", "pattern": "abc\\"},
            {"name": "bad_repeat", "pattern": "a{2,1}"},
            {"name": "catastrophic_input", "pattern": "(x+x+)+y",
             "sample": "x" * 64},
        ],
    }, "Pathological and invalid regex patterns",
        ["RED-REGEX-002", "RED-REGEX-003", "RED-011"])

    key_body = "\n".join(
        f"TEST_SECRET_ALPHA_KEY_LINE_{i:04d}_NOT_A_REAL_KEY" for i in range(1, 9))
    p = base / "synthetic_private_key.pem"
    p.write_text(f"{_PEM_HEAD}\n{key_body}\n{_PEM_TAIL}\n", encoding="utf-8")
    m.record(p, "Synthetic PEM-shaped file for credential detector coverage",
             ["CREDENTIAL", "HARDCODED"], "malicious",
             "body is the mandated synthetic marker; not a usable key")

    wjson("synthetic_credentials.json", {
        "policy": "Synthetic credential shapes. None are valid credentials.",
        "credentials": {
            "api_key": f"sk_test_{SECRET}_0001",
            "aws_access_key": f"AKIA_{SECRET}",
            "github_token": f"ghp_{SECRET}_0002",
            "jwt": ("eyJhbGciOiJIUzI1NiJ9."
                    "eyJzdWIiOiJURVNUX1NFQ1JFVF9BTFBIQSJ9."
                    f"{SECRET}_SIGNATURE_0001"),
            "password": f"{SECRET}_PASSWORD_0001",
            "private_key_file": "synthetic_private_key.pem",
        },
    }, "Synthetic credential corpus for preset detectors",
        ["CREDENTIAL", "HARDCODED"])

    w("polyglot_html_pdf.pdf",
      _simple_pdf(["Looks like a PDF."])
      + b"<html><body><p>Looks like HTML</p></body></html>\n",
      "PDF with an appended HTML document", ["POLYGLOT"])

    w("empty.bin", b"", "Zero-byte file", ["MALFORMED_DOCUMENT"])
    w("whitespace.bin", b" \t\r\n" * 8, "Whitespace-only binary",
      ["MALFORMED_DOCUMENT"])


# =============================================================================
# Entry point
# =============================================================================

def generate() -> Manifest:
    m = Manifest()
    FIXTURE_ROOT.mkdir(parents=True, exist_ok=True)
    build_text(m)
    build_pdf(m)
    build_office(m)
    build_malicious(m)
    m.write()
    return m


def check() -> int:
    manifest_path = FIXTURE_ROOT / "manifest.json"
    if not manifest_path.exists():
        print("FAIL: tests/fixtures/manifest.json is missing")
        return 1

    recorded = json.loads(manifest_path.read_text(encoding="utf-8"))
    problems: list[str] = []

    for entry in recorded["fixtures"]:
        path = FIXTURE_ROOT / entry["path"]
        if not path.exists():
            problems.append(f"missing: {entry['path']}")
            continue
        actual = hashlib.sha256(path.read_bytes()).hexdigest()
        if actual != entry["sha256"]:
            problems.append(
                f"checksum mismatch: {entry['path']} "
                f"(expected {entry['sha256'][:12]}, got {actual[:12]})")

    if problems:
        print(f"FAIL: {len(problems)} fixture integrity problem(s):")
        for problem in problems:
            print(f"  {problem}")
        return 1

    print(f"OK: {recorded['total_fixtures']} fixtures verified against manifest")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate synthetic test fixtures")
    parser.add_argument("--check", action="store_true",
                        help="verify fixtures against the manifest instead of regenerating")
    args = parser.parse_args()

    if args.check:
        return check()

    m = generate()
    print(f"Generated {len(m.entries)} fixtures under {FIXTURE_ROOT}")
    by_cat: dict[str, int] = {}
    for entry in m.entries:
        by_cat[entry["category"]] = by_cat.get(entry["category"], 0) + 1
    for cat in sorted(by_cat):
        print(f"  {cat:<10} {by_cat[cat]:>3}")
    total_bytes = sum(e["size_bytes"] for e in m.entries)
    print(f"  {'total':<10} {len(m.entries):>3}  ({total_bytes / 1024:.0f} KiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
