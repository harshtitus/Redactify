"""PDF adapter (TRD section 27).

PDF support is security critical. The requirements are explicit that a visual
overlay is not redaction, so this adapter removes the text rather than covering
it:

* Every page's content stream is decompressed, tokenised, and the text-showing
  operators (``Tj``, ``TJ``, ``'``, ``"``) have their string operands rewritten.
  The original glyph codes are gone from the stream; there is nothing left to
  extract, copy or search.
* A match that spans several text-showing operations inside one ``BT``/``ET``
  block is resolved by mapping the *decoded* text of the block back to the
  individual operand ranges, so a value split across ``Tj`` calls is still
  removed in full.
* Metadata (``/Info``), XMP metadata, annotations, form-field values, hidden
  (invisible) text and embedded files are all sanitised.
* A page that needs the OCR path (no text layer, an all-invisible text layer,
  or a full-page scan, TRD section 32) has its placed images OCR'd, and a
  matched word is painted out of the image pixels, so a value that lives only
  in the scan is destroyed rather than merely reported.
"""

from __future__ import annotations

import re
import zlib
from pathlib import Path
from typing import Dict, Iterable, List, Optional, Sequence, Tuple

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span
from .base import DocumentAdapter, Segment

# A placed image covering at least this fraction of the page box makes the
# page a scanned page (TRD section 32). Same threshold as the Rust engine.
OCR_IMAGE_COVER_FRACTION = 0.5

# PDF string escapes.
_ESCAPES = {
    b"n": b"\n", b"r": b"\r", b"t": b"\t", b"b": b"\b", b"f": b"\f",
    b"(": b"(", b")": b")", b"\\": b"\\",
}

# Text-showing operators whose operands are strings we must rewrite.


def _require_pypdf():
    try:
        from pypdf import PdfReader, PdfWriter  # noqa: F401
    except ImportError as exc:  # pragma: no cover - dependency is declared
        raise InvalidDocumentError(
            "PDF support requires the 'pypdf' package."
        ) from exc


# ---------------------------------------------------------------------------
# Content-stream tokenising
# ---------------------------------------------------------------------------


def _decode_pdf_string(raw: bytes) -> Tuple[bytes, bytes]:
    """Decode a PDF literal string.

    Returns ``(inner_bytes, quote)`` where ``inner_bytes`` is the unescaped
    content between the delimiters and ``quote`` is ``b"("`` or ``b"<"``.
    """
    if raw.startswith(b"<"):
        digits = bytes(byte for byte in raw[1:-1] if not chr(byte).isspace())
        if len(digits) % 2:
            digits += b"0"  # PDF 32000 7.3.4.3: a missing last digit is 0
        try:
            return bytes.fromhex(digits.decode("ascii")), b"<"
        except ValueError:
            return b"", b"<"
    body = raw[1:-1]
    out = bytearray()
    index = 0
    while index < len(body):
        char = body[index : index + 1]
        if char == b"\\" and index + 1 < len(body):
            nxt = body[index + 1 : index + 2]
            if nxt in _ESCAPES:
                out += _ESCAPES[nxt]
                index += 2
                continue
            if nxt.isdigit():
                octal = body[index + 1 : index + 4]
                digits = b""
                for byte in octal:
                    if byte >= 0x30 and byte <= 0x37 and len(digits) < 3:
                        digits += bytes([byte])
                    else:
                        break
                out.append(int(digits, 8) & 0xFF)
                index += 1 + len(digits)
                continue
            if nxt in (b"\n", b"\r"):
                index += 2
                continue
            out += nxt
            index += 2
            continue
        out += char
        index += 1
    return bytes(out), b"("


def _find_strings(data: bytes) -> List[Tuple[int, int]]:
    """Return ``(start, end)`` for every PDF string literal in ``data``."""
    spans: List[Tuple[int, int]] = []
    index = 0
    length = len(data)
    while index < length:
        char = data[index : index + 1]
        if char == b"(":
            depth = 1
            cursor = index + 1
            while cursor < length and depth:
                current = data[cursor : cursor + 1]
                if current == b"\\":
                    cursor += 2
                    continue
                if current == b"(":
                    depth += 1
                elif current == b")":
                    depth -= 1
                cursor += 1
            spans.append((index, cursor))
            index = cursor
            continue
        if char == b"<" and not data[index : index + 2].startswith(b"<<"):
            cursor = data.find(b">", index)
            if cursor == -1:
                break
            spans.append((index, cursor + 1))
            index = cursor + 1
            continue
        index += 1
    return spans


class _FontCodec:
    """A font's codes and the text they draw: a two-byte (Type0) font through
    its ToUnicode map, a one-byte font through its encoding or ToUnicode map.
    A one-byte font with neither has no codec and is read as Latin-1."""

    def __init__(self, to_unicode: Dict[int, str], width: int = 2) -> None:
        self.to_unicode = to_unicode
        self.width = width
        self.from_unicode = {text: code for code, text in sorted(to_unicode.items(), reverse=True)}

    def decode(self, data: bytes) -> Tuple[str, List[bytes]]:
        """The text, and for each of its characters the code bytes drawing it.
        A code that maps to several characters belongs to the first of them."""
        chars: List[str] = []
        codes: List[bytes] = []
        for index in range(0, len(data) - self.width + 1, self.width):
            code = data[index : index + self.width]
            text = self.to_unicode.get(int.from_bytes(code, "big"), "\ufffd")
            for position, char in enumerate(text):
                chars.append(char)
                codes.append(code if position == 0 else b"")
        return "".join(chars), codes

    def encode(self, text: str) -> Optional[bytes]:
        """The codes drawing ``text``, or None when the font has no glyph for one
        of its characters."""
        out = bytearray()
        for char in text:
            code = self.from_unicode.get(char)
            if code is None:
                return None
            out += code.to_bytes(self.width, "big")
        return bytes(out)


def _to_unicode_map(data: bytes) -> Dict[int, str]:
    """The ``bfchar`` and ``bfrange`` entries of a ToUnicode CMap."""

    def text(hex_digits: bytes) -> str:
        return bytes.fromhex(hex_digits.decode("ascii")).decode("utf-16-be", "replace")

    mapping: Dict[int, str] = {}
    for block in re.findall(rb"beginbfchar(.*?)endbfchar", data, re.S):
        for source, target in re.findall(rb"<([0-9A-Fa-f]+)>\s*<([0-9A-Fa-f]*)>", block):
            mapping[int(source, 16)] = text(target)
    for block in re.findall(rb"beginbfrange(.*?)endbfrange", data, re.S):
        for low, high, rest in re.findall(
            rb"<([0-9A-Fa-f]+)>\s*<([0-9A-Fa-f]+)>\s*(<[0-9A-Fa-f]*>|\[[^\]]*\])", block
        ):
            low, high = int(low, 16), int(high, 16)
            if high - low > 0xFFFF:
                continue
            if rest.startswith(b"["):
                for offset, target in enumerate(re.findall(rb"<([0-9A-Fa-f]*)>", rest)):
                    mapping[low + offset] = text(target)
                continue
            first = bytes.fromhex(rest[1:-1].decode("ascii"))
            for offset in range(high - low + 1):
                last = int.from_bytes(first[-2:], "big") + offset
                mapped = first[:-2] + (last & 0xFFFF).to_bytes(2, "big")
                mapping[low + offset] = mapped.decode("utf-16-be", "replace")
    return mapping


def _one_byte_map(font) -> Dict[int, str]:
    """The text each code of a one-byte font draws: its named or
    ``/Differences`` encoding, then its ToUnicode map over that. Empty when the
    font declares neither, so it stays Latin-1 as before."""
    try:
        # shortcut: pypdf's private tables; without them the font reads as Latin-1.
        from pypdf._codecs import adobe_glyphs, charset_encoding
    except ImportError:
        return {}
    mapping: Dict[int, str] = {}
    encoding = font.get("/Encoding")
    encoding = encoding.get_object() if encoding is not None else None
    if isinstance(encoding, str) and encoding in charset_encoding:
        mapping = dict(enumerate(charset_encoding[encoding]))
    elif hasattr(encoding, "get"):
        base = encoding.get("/BaseEncoding", "/StandardEncoding")
        mapping = dict(enumerate(charset_encoding.get(base, charset_encoding["/StandardEncoding"])))
        code = 0
        for item in encoding.get("/Differences", []):
            item = item.get_object()
            if isinstance(item, int):
                code = item
                continue
            glyph = adobe_glyphs.get(str(item))
            if glyph is None and str(item).startswith("/uni") and len(str(item)) == 8:
                glyph = chr(int(str(item)[4:], 16))
            if glyph:
                mapping[code] = glyph
            code += 1
    if "/ToUnicode" in font:
        mapping.update(_to_unicode_map(font["/ToUnicode"].get_object().get_data()))
    return {code: text for code, text in mapping.items() if code < 256}


def _page_codecs(page) -> Dict[bytes, _FontCodec]:
    """A codec for each font of a page that declares how its codes map to
    text, keyed by its resource name."""
    codecs: Dict[bytes, _FontCodec] = {}
    try:
        fonts = page["/Resources"]["/Font"]
        for name, reference in fonts.items():
            font = reference.get_object()
            key = name.lstrip("/").encode("latin-1")
            if font.get("/Subtype") != "/Type0":
                mapping = _one_byte_map(font)
                if mapping:
                    codecs[key] = _FontCodec(mapping, width=1)
                continue
            if "/ToUnicode" not in font:
                continue
            mapping = _to_unicode_map(font["/ToUnicode"].get_object().get_data())
            if mapping:
                codecs[key] = _FontCodec(mapping)
    except Exception:  # noqa: BLE001 - a page without readable fonts reads as Latin-1
        return codecs
    return codecs


class _TextRun:
    """A single string operand inside a text-showing operator."""

    __slots__ = ("operand_start", "operand_end", "text", "operator", "array_id", "codec", "chars", "codes")

    def __init__(
        self,
        operand_start: int,
        operand_end: int,
        text: bytes,
        operator: bytes,
        array_id: int,
        codec: Optional["_FontCodec"] = None,
    ):
        self.operand_start = operand_start
        self.operand_end = operand_end
        self.text = text
        self.operator = operator
        self.codec = codec
        #: The characters the run draws, and the bytes of ``text`` drawing each.
        if codec is None:
            self.chars = text.decode("latin-1")
            self.codes = [bytes([byte]) for byte in text]
        else:
            self.chars, self.codes = codec.decode(text)
        #: Identifies the ``TJ`` array the operand belongs to. Operands in the
        #: same array are fragments of one visual line, split only for kerning.
        self.array_id = array_id


_SET_FONT = re.compile(rb"/([^\s/\[\]()<>{}%]+)\s+[-+\d.]+\s+Tf\b")


def _collect_text_runs(stream: bytes, codecs: Optional[Dict[bytes, "_FontCodec"]] = None) -> List[_TextRun]:
    """Extract every string operand that contributes to visible page text.

    Each operand is tagged with the ``TJ`` array it came from, because operands
    in the same array are fragments of one visual word.
    """
    runs: List[_TextRun] = []
    font_at = [(found.start(), found.group(1)) for found in _SET_FONT.finditer(stream)] if codecs else []
    for match in re.finditer(rb"\b(Tj|TJ|'|\")\b", stream):
        operator = match.group(1)
        # Walk backwards from the operator to find the strings it consumes.
        prefix_start = max(0, match.start() - 8192)
        prefix = stream[prefix_start : match.start()]
        strings = _find_strings(prefix)
        if not strings:
            continue
        if operator in (b"'", b'"'):
            # ' takes one string; " takes two (word/char spacing then string).
            chosen = strings[-1:]
        else:
            # Take the strings back to the previous operator or array opener.
            chosen = []
            for start, end in reversed(strings):
                between = prefix[end:]
                if re.search(rb"\b(?:Tj|TJ|'|\"|BT|ET)\b", between):
                    break
                chosen.append((start, end))
            chosen.reverse()
        for start, end in chosen:
            inner, quote = _decode_pdf_string(prefix[start:end])
            at = prefix_start + start
            font = next((name for position, name in reversed(font_at) if position < at), None)
            runs.append(
                _TextRun(
                    operand_start=at,
                    operand_end=prefix_start + end,
                    text=inner,
                    operator=operator,
                    array_id=match.start(),
                    codec=(codecs or {}).get(font),
                )
            )
    return runs


#: Separator inserted between text runs that are genuinely separate.
#:
#: Two runs from *different* text-showing operators are distinct strings in the
#: content stream, so a match must not span them. Joining them with nothing
#: fuses the text and breaks word boundaries: ``(123-45-6789) Tj`` followed by
#: ``(Email: ...) Tj`` produced ``123-45-6789Email``, where ``\b`` no longer
#: matches after the ``9`` and the SSN went undetected. A newline is not a word
#: character, so it restores the boundary.
_RUN_SEPARATOR = "\n"

#: Operators that start a new run of text at a new position.
_POSITIONING_OPERATOR = re.compile(rb"\b(?:Tj|TJ|'|\"|Td|TD|T\*|Tm|BT|ET)\b")


#: Operators that move the pen to a new line or position.
_MOVING_OPERATOR = re.compile(rb"\b(?:Td|TD|T\*|Tm|BT|ET)\b|'|\"")


def _drawable_bytes(text: Optional[str], codec: Optional["_FontCodec"] = None) -> Optional[bytes]:
    """``text`` as the bytes the run's font draws, or None when it cannot draw
    it (the block character), so the value is blanked instead. A page-text
    separator is not a character of the page, so it is dropped."""
    if not text:
        return None
    text = text.replace(_RUN_SEPARATOR, "")
    if codec is not None:
        return codec.encode(text)
    try:
        return text.encode("latin-1")
    except UnicodeEncodeError:
        return None


def _blank(codec: Optional["_FontCodec"], count: int) -> bytes:
    """``count`` spaces in the run's font; nothing if the font has no space,
    so the value is removed rather than left."""
    space = b" " if codec is None else codec.encode(" ")
    return (space or b"") * count


def _encode_operand(text: bytes, quote: bytes) -> bytes:
    """A string operand drawing ``text``, written the way the original was."""
    if quote == b"<":
        return b"<" + text.hex().upper().encode("ascii") + b">"
    for plain, escaped in ((b"\\", b"\\\\"), (b"(", b"\\("), (b")", b"\\)"), (b"\r", b"\\r"), (b"\n", b"\\n")):
        text = text.replace(plain, escaped)
    return b"(" + text + b")"


def _drawn_back_to_back(previous: "_TextRun", current: "_TextRun", stream: bytes) -> bool:
    """True when only a text-showing operator lies between two runs, so the
    second is drawn where the first ended (F38)."""
    if current.operator in (b"'", b'"'):
        return False
    return not _MOVING_OPERATOR.search(stream[previous.operand_end : current.operand_start])


def _runs_are_contiguous(previous: "_TextRun", current: "_TextRun", stream: bytes) -> bool:
    """True when two runs are fragments of the same visual word.

    A ``TJ`` array splits a line into fragments for kerning, so its operands are
    separated only by a spacing number::

        [(G) 3 (u) -3 (ide) 5 (line) 6 (s)] TJ

    That is one word. Joining those fragments with a separator would hide it
    from every rule, because the text would read ``G\\nu\\nide\\nline\\ns``.

    Operands from different arrays are different text objects. They may be
    adjacent on the page, but the content stream has repositioned the pen
    between them, so they are separate strings and must not fuse::

        (123-45-6789) Tj   (Email: ...) Tj

    Fusing those produced ``123-45-6789Email``, where ``\\b`` no longer matches
    after the ``9`` and the SSN went undetected.

    So the array identity decides, and the stream is consulted only as a
    secondary signal for operands collected under the same array.
    """
    if previous.array_id != current.array_id:
        # Different text-showing operator: a real break, whether or not a
        # positioning operator happens to be written between the operands.
        return False

    between = stream[previous.operand_end : current.operand_start]
    return not _POSITIONING_OPERATOR.search(between)


def _concat_runs(runs: Sequence["_TextRun"], stream: bytes = b"") -> Tuple[str, List[int]]:
    """Join runs into one searchable string.

    Returns ``(text, owner_per_char)`` where ``owner_per_char[i]`` is the index
    of the run that produced character ``i``. ``-1`` marks a separator, which
    belongs to no run and therefore cannot be redacted.
    """
    pieces: List[str] = []
    owners: List[int] = []
    for run_index, run in enumerate(runs):
        if run_index:
            previous = runs[run_index - 1]
            if not _runs_are_contiguous(previous, run, stream):
                pieces.append(_RUN_SEPARATOR)
                owners.append(-1)
        decoded = run.chars
        pieces.append(decoded)
        owners.extend([run_index] * len(decoded))
    return "".join(pieces), owners


def _run_offsets(runs: Sequence["_TextRun"], stream: bytes = b"") -> List[List[int]]:
    """For each page-text position, the ``(run_index, offset_in_run)`` pair.

    A separator position maps to ``(-1, -1)``. Building this once per page keeps
    the rewrite arithmetic a simple lookup instead of index juggling.

    This must agree with :func:`_concat_runs` position for position, including
    where separators are inserted, or a span's offsets would point at the wrong
    characters in the stream.
    """
    positions: List[List[int]] = []
    for run_index, run in enumerate(runs):
        if run_index:
            previous = runs[run_index - 1]
            if not _runs_are_contiguous(previous, run, stream):
                positions.append([-1, -1])
        for offset in range(len(run.chars)):
            positions.append([run_index, offset])
    return positions


class OcrImagePlacement:
    """One placed image of an OCR page and the words read out of it.

    ``words`` are in the image's own pixel space (what the OCR engine sees).
    ``rect`` is the image's placement on the page in PDF points (top-left
    origin, as pymupdf reports it), or ``None`` when the placement could not
    be determined; word bounds are mapped into page coordinates through it.
    """

    __slots__ = ("page_number", "image_name", "rect", "image", "words", "dirty")

    def __init__(self, page_number, image_name, rect, image, words):
        self.page_number = page_number
        self.image_name = image_name
        self.rect = rect
        self.image = image
        self.words = words
        self.dirty = False


def _rewrite_stream(raw: bytes, codecs, spans: Sequence[Span]) -> bytes:
    """``raw`` with every span's text replaced, as the span asks, or blanked."""
    runs = _collect_text_runs(raw, codecs) if raw else []
    if not runs:
        return raw

    # The same concatenation the segment used, so a span's offsets mean the
    # same thing here.
    page_text, _owners = _concat_runs(runs, raw)
    positions = _run_offsets(runs, raw)

    # Per run, the ranges of its text to replace. A span may cover part of
    # one run, or several runs, and the separators in between are ignored.
    edits: Dict[int, List[Tuple[int, int, bytes]]] = {}
    for span in spans:
        if span.start >= len(page_text):
            continue
        end = min(span.end, len(page_text))

        # run_index -> the offsets within that run the span covers.
        covered: Dict[int, List[int]] = {}
        for index in range(span.start, end):
            run_index, offset = positions[index]
            if run_index < 0:
                continue
            covered.setdefault(run_index, []).append(offset)

        # The replacement goes into the first piece only; everything else
        # the span covers is blanked.
        written = _drawable_bytes(span.replacement, runs[min(covered)].codec) if covered else None
        for run_index, offsets in sorted(covered.items()):
            run = runs[run_index]
            start_in_run = min(offsets)
            end_in_run = min(max(offsets) + 1, len(run.chars))
            if end_in_run <= start_in_run:
                continue
            blank = _blank(run.codec, end_in_run - start_in_run)
            text = written if written is not None else blank
            if written is not None:
                written = b""  # later pieces of a written tag are emptied
            edits.setdefault(run_index, []).append((start_in_run, end_in_run, text))

    if not edits:
        return raw

    # Rewrite each changed operand whole, from the end of the stream so
    # earlier offsets stay valid.
    stream = bytearray(raw)
    for run_index in sorted(edits, reverse=True):
        run = runs[run_index]
        codes = list(run.codes)
        for start, end, replacement in sorted(edits[run_index], reverse=True):
            codes[start:end] = [replacement]
        quote = raw[run.operand_start : run.operand_start + 1]
        stream[run.operand_start : run.operand_end] = _encode_operand(b"".join(codes), quote)

    # The original characters are gone from the stream, not merely covered.
    return bytes(stream)


class PdfAdapter(DocumentAdapter):
    """Adapter for ``.pdf`` files."""

    format_name = "pdf"
    extensions = (".pdf",)

    def __init__(self, path: Path, ocr_engine=None) -> None:
        super().__init__(path)
        self._reader = None
        self._pages: List[bytes] = []
        self._stream_objects: List[Tuple[object, int]] = []
        self._replacement_mode = "char"
        self._fixed_text = None
        self.ocr_engine = ocr_engine
        self._needs_ocr: List[int] = []
        # page_number -> [(placement, OcrWord), ...] in reading order.
        self._ocr_words_by_page: Dict[int, List[Tuple[OcrImagePlacement, object]]] = {}

    @classmethod
    def can_open(cls, path: Path) -> bool:
        try:
            with open(path, "rb") as handle:
                return handle.read(5) == b"%PDF-"
        except OSError:
            return False

    def open(self) -> None:
        if not self.can_open(self.path):
            raise CorruptedDocumentError(
                "The file does not begin with a %PDF- signature; it is not a "
                "PDF document, whatever its extension claims."
            )
        _require_pypdf()
        from pypdf import PdfReader

        try:
            self._reader = PdfReader(str(self.path))
            page_count = len(self._reader.pages)
        except Exception as exc:
            raise CorruptedDocumentError(
                f"The PDF could not be parsed: {type(exc).__name__}."
            ) from exc

        if page_count == 0:
            raise CorruptedDocumentError("The PDF contains no pages.")

        self._pages = []
        self._codecs: List[Dict[bytes, _FontCodec]] = []
        #: Form XObjects by segment id: [stream object, content, codecs, page].
        self._forms: Dict[str, list] = {}
        self._form_numbers: set = set()
        self._stream_objects = []
        for page_number, page in enumerate(self._reader.pages, start=1):
            raw = self._page_stream(page)
            self._pages.append(raw)
            self._codecs.append(_page_codecs(page))
            self._collect_forms(page, page_number, self._codecs[-1])
            try:
                extracted = page.extract_text() or ""
            except Exception:  # noqa: BLE001 - extraction failure is a warning
                extracted = ""
            if not extracted.strip() or self._page_needs_ocr(page_number, page, extracted):
                self._needs_ocr.append(page_number)
            for key in ("/Contents", "/Annots", "/Resources"):
                if key in page:
                    self._stream_objects.append((page[key], page_number))
        self._opened = True
        self._load_ocr_words()

    def _page_needs_ocr(self, page_number: int, page, extracted_text: str) -> bool:
        """TRD section 32 assessment, mirroring the Rust ``assess_page``.

        Three signals: no text layer, an all-invisible text layer (render mode
        3), or a placed image covering at least ``OCR_IMAGE_COVER_FRACTION`` of
        the page box. The last two need placement and transparency data the
        pypdf object model does not expose, so they come from pymupdf; without
        pymupdf only the no-text-layer signal is available (the behaviour this
        adapter had before scanned-page OCR).
        """
        try:
            import pymupdf as fitz
        except ImportError:  # pragma: no cover - pymupdf is a declared dependency
            return False
        try:
            with fitz.open(str(self.path)) as document:
                fitz_page = document[page_number - 1]
                page_area = fitz_page.rect.get_area()
                covered = 0.0
                for image in fitz_page.get_images(full=True):
                    for rect in fitz_page.get_image_rects(image[0]):
                        covered += rect.get_area()
                coverage = min(1.0, covered / page_area) if page_area else 0.0
                traces = fitz_page.get_texttrace()
                total = sum(len(span["chars"]) for span in traces)
                invisible = total > 0 and all(span["opacity"] == 0 for span in traces)
        except Exception:  # noqa: BLE001 - assessment failure keeps the text path
            return False
        text_chars = len([c for c in extracted_text if not c.isspace()])
        return text_chars == 0 or invisible or coverage >= OCR_IMAGE_COVER_FRACTION

    def _load_ocr_words(self) -> None:
        """Read the placed images of every OCR-flagged page (TRD section 32).

        Words stay in the image's pixel space; the segment exposes bounds
        mapped back to page coordinates. A missing or unavailable OCR engine
        leaves the page to the existing inspectability warning rather than
        pretending it was read.
        """
        if not self._needs_ocr:
            return
        if self.ocr_engine is None:
            from .image_format import select_ocr_engine

            self.ocr_engine = select_ocr_engine()
        if not self.ocr_engine.available():
            for page_number in self._needs_ocr:
                self.warnings.append(
                    f"Page {page_number} is a scanned image, but no local OCR "
                    "engine is available, so its text could not be inspected."
                )
            return

        rects = self._pymupdf_image_rects()
        for page_number in self._needs_ocr:
            page = self._reader.pages[page_number - 1]
            entries: List[Tuple[OcrImagePlacement, object]] = []
            for name, image in self._page_images(page):
                try:
                    words = self.ocr_engine.recognise(image)
                except Exception as exc:  # noqa: BLE001 - OCR failure is a warning
                    self.warnings.append(
                        f"OCR failed on page {page_number} "
                        f"({type(exc).__name__}); its image was not scanned."
                    )
                    continue
                placement = OcrImagePlacement(
                    page_number,
                    name,
                    rects.get((page_number, name.lstrip("/"))),
                    image,
                    words,
                )
                for word in words:
                    entries.append((placement, word))
            if entries:
                self._ocr_words_by_page[page_number] = entries

    def _pymupdf_image_rects(self) -> Dict[Tuple[int, str], Tuple[float, float, float, float]]:
        """Placement rectangle (points, top-left origin) per (page, name)."""
        try:
            import pymupdf as fitz
        except ImportError:  # pragma: no cover
            return {}
        rects: Dict[Tuple[int, str], Tuple[float, float, float, float]] = {}
        try:
            with fitz.open(str(self.path)) as document:
                for index, page in enumerate(document, start=1):
                    for image in page.get_images(full=True):
                        placements = page.get_image_rects(image[0])
                        if placements:
                            rect = placements[0]
                            # pymupdf reports the resource name without the
                            # leading slash; pypdf's keys carry it.
                            rects[(index, image[7].lstrip("/"))] = (
                                rect.x0,
                                rect.y0,
                                rect.x1,
                                rect.y1,
                            )
        except Exception:  # noqa: BLE001 - no rects means pixel-space bounds
            return {}
        return rects

    @staticmethod
    def _word_page_bounds(placement: "OcrImagePlacement", word) -> List[float]:
        """Map a word's pixel box onto the page in PDF points."""
        if placement.rect is None or not placement.image.size[0]:
            return [float(v) for v in word.bbox]
        x0, y0, x1, y1 = placement.rect
        width, height = placement.image.size
        scale_x = (x1 - x0) / width
        scale_y = (y1 - y0) / height
        px0, py0, px1, py1 = word.bbox
        return [
            round(x0 + px0 * scale_x, 2),
            round(y0 + py0 * scale_y, 2),
            round(x0 + px1 * scale_x, 2),
            round(y0 + py1 * scale_y, 2),
        ]

    @staticmethod
    def _page_stream(page) -> bytes:
        """Return the concatenated, decompressed content streams of a page."""
        try:
            contents = page.get_contents()
        except Exception:  # noqa: BLE001 - malformed streams are reported
            return b""
        if contents is None:
            return b""
        try:
            data = contents.get_data()
        except Exception:  # noqa: BLE001
            return b""
        return data

    @staticmethod
    def _page_images(page) -> List[Tuple[str, object]]:
        """Decode every placed image of a page as ``(resource key, PIL)``.

        pypdf's ``ImageFile.name`` appends a format suffix to the resource
        key; the raw key is what the XObject lookup in ``save`` needs, so the
        suffix is stripped by matching against the resource dictionary. An
        image that cannot be decoded is skipped: the page keeps its text path
        and the OCR pass reads what it can.
        """
        images: List[Tuple[str, object]] = []
        try:
            keys = []
            resources = page["/Resources"].get_object()
            if "/XObject" in resources:
                keys = [str(key) for key in resources["/XObject"].get_object().keys()]
            for image_file in page.images:
                name = str(image_file.name)
                for key in keys:
                    # pypdf appends a format suffix to the bare resource key
                    # ("/fzImg0" becomes "fzImg0.png"); match back to the key
                    # the XObject dictionary actually stores.
                    if name.lstrip("/").startswith(key.lstrip("/")):
                        name = key
                        break
                images.append((name, image_file.image))
        except Exception:  # noqa: BLE001 - undecodable images keep the text path
            return images
        return images

    # -- segments ----------------------------------------------------------

    def _collect_forms(self, owner, page_number: int, codecs, depth: int = 0) -> None:
        """Record every form XObject ``owner`` can draw, nested ones too, once
        each (D-168). A form reads its own fonts, else those of what draws it."""
        if depth > 8:
            return
        try:
            xobjects = owner["/Resources"]["/XObject"]
            entries = list(xobjects.items())
        except Exception:  # noqa: BLE001 - no XObjects
            return
        for _, reference in entries:
            try:
                form = reference.get_object()
                if form.get("/Subtype") != "/Form":
                    continue
                if reference.idnum in self._form_numbers:
                    continue
                # Numbered in the order found, not by object number, which
                # changes when the file is written and must match on restore.
                self._form_numbers.add(reference.idnum)
                own = _page_codecs(form) if "/Resources" in form else {}
                form_codecs = {**codecs, **own}
                self._forms[f"form{len(self._forms) + 1}"] = [form, form.get_data(), form_codecs, page_number]
            except Exception:  # noqa: BLE001 - an unreadable form is skipped
                continue
            self._collect_forms(form, page_number, form_codecs, depth + 1)

    def _text_streams(self):
        """``(segment_id, content, codecs, page_number)`` for every page and
        every form XObject."""
        for page_number, raw in enumerate(self._pages, start=1):
            yield f"page{page_number}", raw, self._codecs[page_number - 1], page_number
        for segment_id, (_, raw, codecs, page_number) in self._forms.items():
            yield segment_id, raw, codecs, page_number

    def segments(self) -> Iterable[Segment]:
        for segment_id, raw, codecs, page_number in self._text_streams():
            if not raw:
                continue
            runs = _collect_text_runs(raw, codecs)
            if not runs:
                continue
            text, _ = _concat_runs(runs, raw)
            yield Segment(
                segment_id=segment_id,
                text=text,
                location={"kind": "pdf", "page": page_number},
                offset=0,
                page=page_number,
                segment_type="pdf_text",
            )
        for page_number, entries in sorted(self._ocr_words_by_page.items()):
            for index, (placement, word) in enumerate(entries):
                yield Segment(
                    segment_id=f"ocrpage{page_number}w{index}",
                    text=word.text,
                    location={
                        "kind": "pdf_ocr",
                        "page": page_number,
                        "bounds": self._word_page_bounds(placement, word),
                        "confidence": word.confidence,
                        "band": word.band,
                    },
                    offset=0,
                    page=page_number,
                    segment_type="pdf_ocr_word",
                )

    def joined_views(self) -> Dict[str, Tuple[str, List[int]]]:
        """Each page's text with the break dropped between two runs drawn back
        to back, with no move of the pen between them (F38, D-184)."""
        views: Dict[str, Tuple[str, List[int]]] = {}
        for segment_id, raw, codecs, _ in self._text_streams():
            runs = _collect_text_runs(raw, codecs) if raw else []
            if not runs:
                continue
            apart, owners = _concat_runs(runs, raw)
            kept: List[str] = []
            index_map: List[int] = []
            for index, char in enumerate(apart):
                # An empty run can put two separators side by side: keep those.
                before = owners[index - 1] if index else -1
                after = owners[index + 1] if index + 1 < len(owners) else -1
                if (
                    owners[index] < 0
                    and before >= 0
                    and after >= 0
                    and _drawn_back_to_back(runs[before], runs[after], raw)
                ):
                    continue
                kept.append(char)
                index_map.append(index)
            if len(kept) != len(apart):
                views[segment_id] = ("".join(kept), index_map)
        return views

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        """Rewrite the content streams so matched text no longer exists."""
        for segment_id, spans in spans_by_segment.items():
            if not spans:
                continue
            if segment_id.startswith("ocrpage"):
                self._paint_ocr_segment(segment_id, spans)
                continue
            if segment_id in self._forms:
                form = self._forms[segment_id]
                form[1] = _rewrite_stream(form[1], form[2], spans)
                continue
            index = int(segment_id.replace("page", "")) - 1
            self._pages[index] = _rewrite_stream(self._pages[index], self._codecs[index], spans)

    def _paint_ocr_segment(self, segment_id: str, spans: Sequence[Span]) -> None:
        """Paint matched OCR words out of the scanned image's pixels.

        The fill is opaque and the image is the one written back at save time,
        so the original pixels of the match are destroyed (TRD section 27).
        """
        from PIL import ImageDraw

        match = re.match(r"^ocrpage(\d+)w(\d+)$", segment_id)
        if match is None:
            return
        page_number, index = int(match.group(1)), int(match.group(2))
        entries = self._ocr_words_by_page.get(page_number)
        if not entries or index >= len(entries):
            return
        placement, word = entries[index]
        if not spans:
            return

        draw = ImageDraw.Draw(placement.image)
        left, top, right, bottom = word.bbox
        draw.rectangle([left, top, right, bottom], fill=(0, 0, 0))
        placement.dirty = True
        if word.band == "low":
            self.warnings.append(
                f"Page {page_number}: a matched value was recognised at low "
                "OCR confidence (below 0.75); review it before relying on "
                "the redaction."
            )

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    # -- sanitisation ------------------------------------------------------

    def sanitize_metadata(self) -> None:
        if self._reader is None:
            return
        try:
            if self._reader.metadata:
                for key in list(self._reader.metadata.keys()):
                    try:
                        self._reader.metadata[key] = ""
                    except Exception:  # noqa: BLE001
                        continue
                # ``/Info`` is rewritten on save; blanking the values is not
                # always enough, so the writer is also told to drop XMP.
        except Exception:  # noqa: BLE001 - metadata is best-effort
            pass

    def sanitize_structures(self) -> None:
        """Remove annotations, form values, embedded files and XMP metadata."""
        if self._reader is None:
            return
        for page in self._reader.pages:
            try:
                if "/Annots" in page:
                    annotations = page["/Annots"]
                    if annotations is not None:
                        try:
                            annotations = annotations.get_object()
                            for annotation in list(annotations):
                                obj = annotation.get_object()
                                if "/Contents" in obj:
                                    obj["/Contents"] = ""
                                if "/V" in obj:
                                    obj["/V"] = ""
                                if "/T" in obj and obj.get("/FT") in ("/Tx", "/Ch"):
                                    obj["/T"] = ""
                        except Exception:  # noqa: BLE001
                            continue
            except Exception:  # noqa: BLE001
                continue

        try:
            root = self._reader.trailer["/Root"]
            if "/Names" in root:
                names = root["/Names"]
                if "/EmbeddedFiles" in names:
                    del names["/EmbeddedFiles"]
            if "/Metadata" in root:
                del root["/Metadata"]
            if "/AcroForm" in root:
                form = root["/AcroForm"]
                fields = form.get("/Fields")
                if fields is not None:
                    for field in list(fields):
                        obj = field.get_object()
                        if "/V" in obj:
                            obj["/V"] = ""
        except Exception:  # noqa: BLE001
            pass

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        from pypdf import PdfWriter
        from pypdf.generic import DecodedStreamObject, NameObject, NumberObject

        self.sanitize_structures()
        self._write_redacted_images()

        for form, raw, _, _ in self._forms.values():
            if raw != form.get_data():
                form.set_data(raw)

        writer = PdfWriter()
        for index, page in enumerate(self._reader.pages):
            stream = DecodedStreamObject()
            stream.set_data(self._pages[index])
            page[NameObject("/Contents")] = writer._add_object(stream)  # noqa: SLF001
            writer.add_page(page)

        # Drop metadata entirely rather than writing empty values, so nothing
        # sensitive can survive in /Info or XMP.
        writer.add_metadata({})

        with open(destination, "wb") as handle:
            writer.write(handle)

    def _write_redacted_images(self) -> None:
        """Write every painted scanned image back into its XObject.

        Runs before the writer clones the object graph, so the output holds
        the redacted pixels and the original scan's bytes are gone. The image
        is re-encoded as 8-bit RGB with Flate compression, which replaces any
        original filter, decode array or transparency mask.
        """
        dirty = [
            placement
            for entries in self._ocr_words_by_page.values()
            for placement, _ in entries
            if placement.dirty
        ]
        if not dirty:
            return
        from pypdf.generic import DecodedStreamObject, NameObject, NumberObject

        for placement in dirty:
            page = self._reader.pages[placement.page_number - 1]
            try:
                resources = page["/Resources"].get_object()
                xobjects = resources["/XObject"].get_object()
                xobject = xobjects[NameObject(placement.image_name)].get_object()
            except Exception:  # noqa: BLE001 - fail visible, not silent
                self.warnings.append(
                    f"Page {placement.page_number}: a redacted scanned image "
                    "could not be written back; the redaction is incomplete."
                )
                continue
            raw = placement.image.convert("RGB").tobytes()
            width, height = placement.image.size
            expected = width * height * 3

            # A FRESH DecodedStreamObject, not the original stream: reusing an
            # EncodedStreamObject makes pypdf re-encode through the stream's
            # own filter (its set_data compresses again once /Filter is
            # FlateDecode), so the freshly compressed pixels were compressed a
            # second time and the page rendered as noise. Copy the entries that
            # still describe the image, drop the ones that described the old
            # encoding, and store the compressed pixels directly.
            replacement = DecodedStreamObject()
            dropped = {
                "/Length", "/Filter", "/DecodeParms", "/Decode",
                "/SMask", "/Mask", "/ColorSpace", "/BitsPerComponent",
            }
            for key, value in xobject.items():
                if str(key) in dropped:
                    continue
                replacement[key] = value
            replacement[NameObject("/Filter")] = NameObject("/FlateDecode")
            replacement[NameObject("/ColorSpace")] = NameObject("/DeviceRGB")
            replacement[NameObject("/BitsPerComponent")] = NumberObject(8)
            replacement.set_data(zlib.compress(raw))

            # Decode it back before trusting the write: the stream must hold
            # exactly the pixel data, or the save aborts here rather than
            # shipping a corrupt page.
            decoded = zlib.decompress(replacement.get_data())
            if len(decoded) != expected:
                raise CorruptedDocumentError(
                    f"Page {placement.page_number}: the redacted image "
                    f"decodes to {len(decoded)} bytes, expected {expected}; "
                    "the save was aborted rather than write a corrupt page."
                )

            xobjects[NameObject(placement.image_name)] = replacement

    # -- accessors ---------------------------------------------------------

    @property
    def pages_needing_ocr(self) -> List[int]:
        return list(self._needs_ocr)

    @property
    def reader(self):
        return self._reader
