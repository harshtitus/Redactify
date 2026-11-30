"""Plain text adapter (TRD section 23).

Requirements: UTF-8 support, preserved line structure, detected encoding
errors, character-range search, preserved line endings where practical.

The adapter reads the file as bytes, decodes it explicitly, and remembers the
newline convention so that ``save`` reproduces it. Nothing is normalised in
place: the redacted output is the original text with only the matched spans
substituted, which is what preserves unrelated content byte-for-byte.
"""

from __future__ import annotations

from pathlib import Path
from typing import Dict, Iterable, Sequence

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span, apply_spans
from .base import DocumentAdapter, Segment, is_windows_reserved_name

# Encodings attempted in order. UTF-8 first; the BOM variants are handled by
# the codec itself.
_CANDIDATE_ENCODINGS = ("utf-8", "utf-8-sig", "utf-16", "cp1252", "latin-1")


class TextAdapter(DocumentAdapter):
    """Adapter for ``.txt`` files."""

    format_name = "txt"
    extensions = (".txt",)

    def __init__(self, path: Path) -> None:
        super().__init__(path)
        self._text = ""
        self._encoding = "utf-8"
        self._newline = "\n"
        self._had_bom = False
        self._trailing_newline = False

    @classmethod
    def can_open(cls, path: Path) -> bool:
        """Accept any file that decodes as text and is not a known binary format."""
        if is_windows_reserved_name(path):
            return False
        try:
            raw = Path(path).read_bytes()
        except OSError:
            return False
        if b"\x00" in raw[:4096] and not raw[:2] in (b"\xff\xfe", b"\xfe\xff"):
            # NUL bytes mean this is not text. UTF-16 is handled above because
            # it legitimately contains NUL bytes.
            return False
        return cls._decode(raw) is not None

    @staticmethod
    def _decode(raw: bytes):
        """Return ``(text, encoding, had_bom)`` or ``None`` if undecodable."""
        for encoding in _CANDIDATE_ENCODINGS:
            try:
                text = raw.decode(encoding)
            except (UnicodeDecodeError, LookupError):
                continue
            had_bom = encoding == "utf-8-sig" or raw.startswith(
                (b"\xff\xfe", b"\xfe\xff")
            )
            if encoding == "utf-8-sig" and not raw.startswith(b"\xef\xbb\xbf"):
                # ``utf-8-sig`` decodes plain UTF-8 too; only claim the BOM
                # when one is actually present so it can be reproduced.
                had_bom = False
            return text, encoding, had_bom
        return None

    def open(self) -> None:
        if is_windows_reserved_name(self.path):
            raise InvalidDocumentError(
                f"The document name {self.path.name!r} is a Windows reserved "
                "device name and cannot be read as a file."
            )
        try:
            raw = self.path.read_bytes()
        except OSError as exc:
            raise InvalidDocumentError(
                f"Could not read the document: {self.path.name}"
            ) from exc

        decoded = self._decode(raw)
        if decoded is None:
            raise CorruptedDocumentError(
                "The file is not valid text in any supported encoding "
                "(UTF-8, UTF-16, Windows-1252, Latin-1)."
            )
        text, encoding, had_bom = decoded

        if "\x00" in text:
            raise CorruptedDocumentError(
                "The file contains embedded NUL bytes and is not a text document."
            )

        self._text = text
        self._encoding = "utf-8" if encoding == "utf-8-sig" else encoding
        self._had_bom = had_bom
        self._newline = "\r\n" if "\r\n" in text else "\n"
        self._trailing_newline = text.endswith(("\n", "\r"))
        self._opened = True

    def segments(self) -> Iterable[Segment]:
        yield Segment(
            segment_id="text",
            text=self._text,
            location={"kind": "text_offset", "start": 0, "end": len(self._text)},
            offset=0,
            page=1,
            segment_type="text",
        )

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        spans = spans_by_segment.get("text", ())
        if not spans:
            return
        self._text, _ = apply_spans(
            self._text, spans, self._replacement_mode, self._fixed_text
        )

    # The engine sets these before calling ``apply`` so the adapter does not
    # need to know about replacement modes.
    _replacement_mode = "char"
    _fixed_text = None

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def sanitize_metadata(self) -> None:
        # A plain text file has no metadata container.
        return None

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        data = self._text
        if self._newline == "\r\n":
            # Re-normalise to CRLF without doubling existing CRLFs.
            data = data.replace("\r\n", "\n").replace("\n", "\r\n")
        encoding = "utf-8-sig" if self._had_bom else self._encoding
        destination.write_text(data, encoding=encoding, newline="")

    # -- accessors used by the engine --------------------------------------

    @property
    def text(self) -> str:
        return self._text

    @property
    def encoding(self) -> str:
        return self._encoding

    @property
    def newline(self) -> str:
        return self._newline
