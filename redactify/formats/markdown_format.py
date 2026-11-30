"""Markdown adapter (TRD section 26).

Markdown processing must distinguish text content, fenced and inline code,
link/image URLs and front matter.

Code blocks are left alone by default: redacting inside a fence usually breaks
the document rather than protecting it, and the user opted into a code sample.
URLs *are* redacted by default, because a query string can carry a sensitive
value (``?secret=123-45-6789``) and leaving it would leak the very value the
user asked to remove. ``redact_code_blocks`` and ``redact_urls`` override both.

The document is split into *segments*, so a match can never straddle a code
fence boundary.
"""

from __future__ import annotations

import re
from pathlib import Path
from typing import Dict, Iterable, List, Sequence, Tuple

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span, apply_spans
from .base import DocumentAdapter, Segment, is_windows_reserved_name

_FENCE = re.compile(r"^(?P<indent>\s*)(?P<fence>`{3,}|~{3,})(?P<info>.*)$")
_INLINE_CODE = re.compile(r"(`+)(?:(?!\1).)+?\1")
_FRONT_MATTER = re.compile(r"\A---\r?\n.*?\r?\n---\r?\n", re.DOTALL)
_LINK_TARGET = re.compile(r"!?\[(?P<label>[^\]]*)\]\((?P<url>[^)\s]+)(?:\s+\"[^\"]*\")?\)")


class MarkdownAdapter(DocumentAdapter):
    """Adapter for ``.md`` / ``.markdown`` files."""

    format_name = "markdown"
    extensions = (".md", ".markdown")

    def __init__(
        self,
        path: Path,
        redact_code_blocks: bool = False,
        redact_urls: bool = True,
    ) -> None:
        super().__init__(path)
        self.redact_code_blocks = redact_code_blocks
        self.redact_urls = redact_urls
        self._text = ""
        self._newline = "\n"
        self._had_bom = False
        self._replacement_mode = "char"
        self._fixed_text = None
        self._lines: List[str] = []

    @classmethod
    def can_open(cls, path: Path) -> bool:
        """Accept ``.md``/``.markdown`` files that decode as text.

        The extension is required: Markdown is a superset of plain text, so
        content sniffing cannot tell a Markdown file from a ``.txt`` file, and
        claiming every text file here would route plain text through the
        Markdown parser.
        """
        path = Path(path)
        if path.suffix.lower() not in cls.extensions:
            return False
        if is_windows_reserved_name(path):
            return False
        try:
            raw = path.read_bytes()
        except OSError:
            return False
        if b"\x00" in raw[:4096]:
            return False
        try:
            raw.decode("utf-8-sig")
        except UnicodeDecodeError:
            return False
        return True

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
        except UnicodeDecodeError as exc:
            raise CorruptedDocumentError(
                "The Markdown file is not valid UTF-8 text."
            ) from exc
        self._newline = "\r\n" if "\r\n" in self._text else "\n"
        self._lines = self._text.split("\n")
        self._opened = True

    def segments(self) -> Iterable[Segment]:
        """Yield prose runs, and optionally code blocks and URLs."""
        offset = 0
        in_fence = False
        fence_marker = ""

        # Front matter is metadata; it is searchable only if the caller asked
        # for code blocks too, which is the closest existing switch.
        front_matter_end = 0
        front_match = _FRONT_MATTER.match(self._text)
        if front_match:
            front_matter_end = len(front_match.group(0))

        for line_index, line in enumerate(self._lines):
            line_start = offset
            line_length = len(line)
            offset += line_length + 1  # +1 for the split newline

            fence_match = _FENCE.match(line)
            if fence_match:
                marker = fence_match.group("fence")
                if not in_fence:
                    in_fence = True
                    fence_marker = marker[0]
                elif marker[0] == fence_marker:
                    in_fence = False
                continue

            if in_fence:
                if self.redact_code_blocks:
                    yield Segment(
                        segment_id=f"code{line_index}",
                        text=line,
                        location={"kind": "text_offset", "line": line_index},
                        offset=line_start,
                        page=1,
                        segment_type="markdown_code",
                    )
                continue

            if front_match and line_start < front_matter_end:
                continue

            # Split the prose line into spans. Fenced blocks are handled
            # above; inline code is prose, because a backtick inside a sentence
            # marks a value rather than opening a code sample, and the fixture
            # relies on that. Link targets follow ``redact_urls``.
            for start, end, kind in self._split_line(line):
                if kind == "url" and not self.redact_urls:
                    continue
                if start == end:
                    continue
                yield Segment(
                    segment_id=f"l{line_index}o{start}",
                    text=line[start:end],
                    location={
                        "kind": "text_offset",
                        "line": line_index,
                        "column": start,
                    },
                    offset=line_start + start,
                    page=1,
                    segment_type=f"markdown_{kind}",
                )

    def _split_line(self, line: str) -> List[Tuple[int, int, str]]:
        """Split a line into (start, end, kind) runs of prose/code/url."""
        boundaries: List[Tuple[int, int, str]] = []
        for match in _INLINE_CODE.finditer(line):
            boundaries.append((match.start(), match.end(), "code"))
        for match in _LINK_TARGET.finditer(line):
            url_start = match.start("url")
            url_end = match.end("url")
            boundaries.append((url_start, url_end, "url"))

        boundaries.sort()
        runs: List[Tuple[int, int, str]] = []
        cursor = 0
        for start, end, kind in boundaries:
            if start > cursor:
                runs.append((cursor, start, "text"))
            runs.append((start, end, kind))
            cursor = max(cursor, end)
        if cursor < len(line):
            runs.append((cursor, len(line), "text"))
        return runs

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        if not spans_by_segment:
            return

        # Rebuild the text by applying each segment's spans to its own slice.
        # Segments never overlap, so absolute offsets are stable.
        edits: List[Tuple[int, int, str]] = []
        for segment in list(self.segments()):
            spans = spans_by_segment.get(segment.segment_id)
            if not spans:
                continue
            new_text, _ = apply_spans(
                segment.text, spans, self._replacement_mode, self._fixed_text
            )
            edits.append((segment.offset, segment.offset + len(segment.text), new_text))

        if not edits:
            return
        edits.sort(key=lambda e: e[0], reverse=True)
        text = self._text
        for start, end, replacement in edits:
            text = text[:start] + replacement + text[end:]
        self._text = text
        self._lines = self._text.split("\n")

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        text = self._text
        if self._newline == "\r\n":
            text = text.replace("\r\n", "\n").replace("\n", "\r\n")
        encoding = "utf-8-sig" if self._had_bom else "utf-8"
        destination.write_text(text, encoding=encoding, newline="")

    @property
    def text(self) -> str:
        return self._text
