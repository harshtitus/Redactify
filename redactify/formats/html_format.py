"""HTML adapter (TRD section 31).

HTML must be parsed with an HTML parser, not with regular expressions. This
module uses ``html.parser`` from the standard library, which is a real
tokenising parser: it does not need well-formed input and it does not execute
anything.

Inspectable locations (PRD section 5.3):
  * visible text
  * ``<title>`` and ``<meta>`` content
  * comments
  * selected attributes (``value``, ``content``, ``data-*``, ``href``, ``src``)
  * inline ``<script>`` bodies, so a key embedded in script text is found

Optional sanitisation can drop scripts, comments and hidden elements.
"""

from __future__ import annotations

import html
from html.parser import HTMLParser
from pathlib import Path
from typing import Dict, Iterable, List, Sequence, Tuple

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span, apply_spans
from .base import DocumentAdapter, Segment, is_windows_reserved_name

# Elements whose text content is hidden from a reader.
_HIDDEN_ELEMENTS = {"script", "style", "template", "noscript"}
# Attributes worth inspecting for sensitive values.
_SEARCHABLE_ATTRIBUTES = {
    "value", "content", "placeholder", "title", "alt", "href", "src",
    "action", "data-secret", "data-id", "name", "id", "for", "aria-label",
}


class _Collector(HTMLParser):
    """Tokenise HTML and record every searchable run with its source position."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=False)
        self.runs: List[Tuple[int, int, str, str, dict]] = []
        self._offset = 0
        self._tag_stack: List[str] = []
        self._hidden_depth = 0
        self._pending_attributes: List[Tuple[str, int]] = []
        self.scripts: List[str] = []
        self.comments: List[str] = []

    # -- helpers -----------------------------------------------------------

    def _advance(self, text: str) -> int:
        start = self._offset
        self._offset += len(text)
        return start

    # -- HTMLParser hooks --------------------------------------------------

    def handle_decl(self, decl: str) -> None:  # pragma: no cover - passthrough
        self._advance(f"<!{decl}>")

    def handle_comment(self, data: str) -> None:
        start = self._advance(f"<!--{data}-->")
        self.comments.append(data)
        if data.strip():
            self.runs.append(
                (start + 4, start + 4 + len(data), data, "comment", {"kind": "html_comment"})
            )

    def handle_starttag(self, tag: str, attrs) -> None:
        raw = self.get_starttag_text() or ""
        start = self._advance(raw)
        self._tag_stack.append(tag)
        if tag in _HIDDEN_ELEMENTS:
            self._hidden_depth += 1

        # Locate each attribute's value inside the raw tag text so that the
        # recorded offsets are real source offsets.
        search_from = 0
        for name, value in attrs:
            if value is None or not value.strip():
                continue
            if name not in _SEARCHABLE_ATTRIBUTES and not name.startswith("data-"):
                continue
            needle = f'"{value}"'
            position = raw.find(needle, search_from)
            quote = '"'
            if position == -1:
                needle = f"'{value}'"
                position = raw.find(needle, search_from)
                quote = "'"
            if position == -1:
                # Unquoted attribute value.
                needle = f"={value}"
                position = raw.find(needle, search_from)
                if position == -1:
                    continue
                value_start = start + position + 1
            else:
                value_start = start + position + 1
                search_from = position + len(needle)
            self.runs.append(
                (
                    value_start,
                    value_start + len(value),
                    value,
                    "attribute",
                    {"kind": "html_attribute", "tag": tag, "attribute": name},
                )
            )

    def handle_startendtag(self, tag: str, attrs) -> None:
        self.handle_starttag(tag, attrs)
        if self._tag_stack and self._tag_stack[-1] == tag:
            self._tag_stack.pop()
        if tag in _HIDDEN_ELEMENTS and self._hidden_depth:
            self._hidden_depth -= 1

    def handle_endtag(self, tag: str) -> None:
        self._advance(f"</{tag}>")
        if tag in self._tag_stack:
            while self._tag_stack:
                popped = self._tag_stack.pop()
                if popped in _HIDDEN_ELEMENTS and self._hidden_depth:
                    self._hidden_depth -= 1
                if popped == tag:
                    break

    def handle_data(self, data: str) -> None:
        start = self._advance(data)
        if not data.strip():
            return
        in_hidden = self._hidden_depth > 0
        kind = "script" if in_hidden and "script" in self._tag_stack else (
            "hidden" if in_hidden else "text"
        )
        if kind == "script":
            self.scripts.append(data)
        self.runs.append(
            (
                start,
                start + len(data),
                data,
                kind,
                {"kind": "html_text", "tag": self._tag_stack[-1] if self._tag_stack else ""},
            )
        )

    def handle_entityref(self, name: str) -> None:
        self._advance(f"&{name};")

    def handle_charref(self, name: str) -> None:
        self._advance(f"&#{name};")


class HtmlAdapter(DocumentAdapter):
    """Adapter for ``.html`` / ``.htm`` files."""

    format_name = "html"
    extensions = (".html", ".htm")

    def __init__(
        self,
        path: Path,
        sanitize_scripts: bool = False,
        sanitize_comments: bool = False,
    ) -> None:
        super().__init__(path)
        self.sanitize_scripts = sanitize_scripts
        self.sanitize_comments = sanitize_comments
        self._text = ""
        self._encoding = "utf-8"
        self._had_bom = False
        self._replacement_mode = "char"
        self._fixed_text = None

    @classmethod
    def can_open(cls, path: Path) -> bool:
        if is_windows_reserved_name(path):
            return False
        try:
            raw = Path(path).read_bytes()[:8192]
        except OSError:
            return False
        if b"\x00" in raw:
            return False
        lowered = raw.lower()
        return b"<html" in lowered or b"<!doctype html" in lowered or b"<body" in lowered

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
        self._had_bom = raw.startswith(b"\xef\xbb\xbf")
        try:
            self._text = raw.decode("utf-8-sig")
        except UnicodeDecodeError:
            try:
                self._text = raw.decode("cp1252")
                self._encoding = "cp1252"
            except UnicodeDecodeError as exc:
                raise CorruptedDocumentError(
                    "The HTML file is not valid text in any supported encoding."
                ) from exc
        self._opened = True

    def _collect(self) -> _Collector:
        collector = _Collector()
        collector.feed(self._text)
        collector.close()
        return collector

    def segments(self) -> Iterable[Segment]:
        for start, end, value, kind, location in self._collect().runs:
            yield Segment(
                segment_id=f"h{start}",
                text=value,
                location={**location, "start": start, "end": end},
                offset=start,
                page=1,
                segment_type=f"html_{kind}",
            )

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        if not spans_by_segment:
            return
        edits: List[Tuple[int, int, str]] = []
        for segment in list(self.segments()):
            spans = spans_by_segment.get(segment.segment_id)
            if not spans:
                continue
            new_text, _ = apply_spans(
                segment.text, spans, self._replacement_mode, self._fixed_text
            )
            if new_text != segment.text:
                edits.append((segment.offset, segment.offset + len(segment.text), new_text))
        if not edits:
            return
        edits.sort(key=lambda e: e[0], reverse=True)
        text = self._text
        for start, end, replacement in edits:
            text = text[:start] + replacement + text[end:]
        self._text = text

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def sanitize_metadata(self) -> None:
        """Drop scripts and/or comments when the caller opted in."""
        if not (self.sanitize_scripts or self.sanitize_comments):
            return
        text = self._text
        if self.sanitize_comments:
            import re

            text = re.sub(r"<!--.*?-->", "", text, flags=re.DOTALL)
        if self.sanitize_scripts:
            import re

            text = re.sub(
                r"<\s*(script|style)\b[^>]*>.*?<\s*/\s*\1\s*>",
                "",
                text,
                flags=re.DOTALL | re.IGNORECASE,
            )
        self._text = text

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        encoding = "utf-8-sig" if self._had_bom else self._encoding
        destination.write_text(self._text, encoding=encoding, newline="")

    @property
    def text(self) -> str:
        return self._text
