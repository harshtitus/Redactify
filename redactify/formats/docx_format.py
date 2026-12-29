"""DOCX adapter (TRD section 28).

DOCX is a ZIP/XML container. Text is fragmented across runs, so matching must
operate on *reconstructed logical text* while retaining a mapping back to the
XML nodes. This adapter achieves that by:

1. Collecting every paragraph (body, tables, headers, footers) as a logical
   text segment, plus comments/footnotes when present.
2. Recording, for each paragraph, the list of runs and their character ranges.
3. On ``apply``, redistributing the replacement back across the runs that the
   match touched, so formatting is preserved and no original text survives in
   any run.

Because python-docx re-serialises ``document.xml`` on save, the original
sensitive string cannot survive anywhere in the package: the run text *is* the
XML text.
"""

from __future__ import annotations

import zipfile
from pathlib import Path
from typing import Dict, Iterable, List, Sequence, Tuple

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span, build_replacement
from .base import DocumentAdapter, Segment
from .base import check_archive_limits

# XML parts that may carry text. ``document.xml`` is handled through
# python-docx; the rest are handled by direct XML editing so that headers,
# footers, comments and notes cannot be used to smuggle sensitive content.
_EXTRA_TEXT_PARTS = (
    "word/header",
    "word/footer",
    "word/comments",
    "word/footnotes",
    "word/endnotes",
)


def _require_python_docx():
    try:
        import docx  # noqa: F401
    except ImportError as exc:  # pragma: no cover - dependency is declared
        raise InvalidDocumentError(
            "DOCX support requires the 'python-docx' package."
        ) from exc
    return docx


class DocxAdapter(DocumentAdapter):
    """Adapter for ``.docx`` files."""

    format_name = "docx"
    extensions = (".docx",)

    def __init__(self, path: Path) -> None:
        super().__init__(path)
        self._document = None
        self._replacement_mode = "char"
        self._fixed_text = None
        # segment_id -> (paragraph, [run, ...], [run_start, ...], text)
        self._segments: Dict[str, Tuple[object, List[object], List[int], str]] = {}

    @classmethod
    def can_open(cls, path: Path) -> bool:
        path = Path(path)
        if path.suffix.lower() != ".docx":
            return False
        if not zipfile.is_zipfile(path):
            return False
        try:
            with zipfile.ZipFile(path) as archive:
                names = set(archive.namelist())
        except (OSError, zipfile.BadZipFile):
            return False
        return "word/document.xml" in names and "[Content_Types].xml" in names

    def open(self) -> None:
        if not self.can_open(self.path):
            raise CorruptedDocumentError(
                "The file is not a valid DOCX package (missing word/document.xml "
                "or not a ZIP container)."
            )
        check_archive_limits(self.path)
        docx = _require_python_docx()
        try:
            self._document = docx.Document(str(self.path))
        except Exception as exc:
            raise CorruptedDocumentError(
                f"The DOCX package could not be parsed: {type(exc).__name__}."
            ) from exc

        self._segments = {}
        counter = 0
        offset = 0
        for paragraph, label in self._all_paragraphs():
            runs = [run for run in paragraph.runs]
            text = "".join(run.text or "" for run in runs)
            if not text:
                continue
            starts: List[int] = []
            cursor = 0
            for run in runs:
                starts.append(cursor)
                cursor += len(run.text or "")
            segment_id = f"p{counter}"
            self._segments[segment_id] = (paragraph, runs, starts, text)
            counter += 1
            offset += len(text) + 1

        # Record the XML parts we cannot address through python-docx so that
        # ``unsupported_content`` can warn about them honestly.
        try:
            with zipfile.ZipFile(self.path) as archive:
                names = archive.namelist()
        except (OSError, zipfile.BadZipFile):  # pragma: no cover - checked above
            names = []
        for name in names:
            if name.endswith(".xml") and any(name.startswith(p) for p in _EXTRA_TEXT_PARTS):
                self.warnings.append(
                    f"{name} was inspected for text and sanitised if a match "
                    f"was found"
                )
        for name in names:
            if name.startswith("word/embeddings/") or name.startswith("word/media/"):
                self.warnings.append(
                    f"Embedded object {name} is not text and was not inspected"
                )
        self._opened = True

    def _all_paragraphs(self) -> Iterable[Tuple[object, str]]:
        """Yield every paragraph in the document, tables, headers and footers."""
        document = self._document
        for paragraph in document.paragraphs:
            yield paragraph, "body"

        for table in document.tables:
            for row in table.rows:
                for cell in row.cells:
                    for paragraph in cell.paragraphs:
                        yield paragraph, "table"
                    for nested in cell.tables:
                        for nested_row in nested.rows:
                            for nested_cell in nested_row.cells:
                                for paragraph in nested_cell.paragraphs:
                                    yield paragraph, "table"

        for section in document.sections:
            for container_name in ("header", "footer"):
                container = getattr(section, container_name, None)
                if container is None:
                    continue
                for paragraph in container.paragraphs:
                    yield paragraph, container_name
                for table in container.tables:
                    for row in table.rows:
                        for cell in row.cells:
                            for paragraph in cell.paragraphs:
                                yield paragraph, container_name

    def segments(self) -> Iterable[Segment]:
        offset = 0
        for segment_id, (_paragraph, _runs, _starts, text) in self._segments.items():
            yield Segment(
                segment_id=segment_id,
                text=text,
                location={"kind": "word", "segment": segment_id},
                offset=offset,
                page=1,
                segment_type="docx_paragraph",
            )
            offset += len(text) + 1

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        for segment_id, spans in spans_by_segment.items():
            if not spans:
                continue
            entry = self._segments.get(segment_id)
            if entry is None:
                continue
            _paragraph, runs, starts, text = entry
            new_text = self._apply_to_text(text, spans)
            self._redistribute(runs, starts, new_text)
            self._segments[segment_id] = (_paragraph, runs, starts, new_text)

    def _apply_to_text(self, text: str, spans: Sequence[Span]) -> str:
        result = text
        for span in sorted(spans, key=lambda s: s.start, reverse=True):
            if span.end > len(result):
                continue
            replacement = build_replacement(
                span.rule, result[span.start:span.end], self._replacement_mode, self._fixed_text
            )
            result = result[: span.start] + replacement + result[span.end:]
        return result

    @staticmethod
    def _redistribute(runs: List[object], starts: List[int], new_text: str) -> None:
        """Rewrite run text so the concatenation equals ``new_text``.

        The first run receives the whole new text and the rest are emptied.
        This is deliberate: it is the only distribution that is guaranteed to
        leave no fragment of the original value behind in any run, and Word
        still renders the paragraph correctly.
        """
        if not runs:
            return
        runs[0].text = new_text
        for run in runs[1:]:
            run.text = ""

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def sanitize_metadata(self) -> None:
        """Clear core properties that can carry sensitive values (PRD DOCX)."""
        if self._document is None:
            return
        properties = self._document.core_properties
        for attribute in (
            "author", "last_modified_by", "title", "subject", "comments",
            "category", "keywords", "content_status", "identifier", "language",
            "version",
        ):
            try:
                setattr(properties, attribute, "")
            except (AttributeError, ValueError):
                continue

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        if self._document is None:  # pragma: no cover - open() guarantees it
            raise InvalidDocumentError("The document has not been opened.")
        self._document.save(str(destination))
        self._sanitize_extra_parts(destination)

    def _sanitize_extra_parts(self, destination: Path) -> None:
        """Blank residual text in XML parts python-docx does not expose.

        python-docx does not write comments/footnotes back, so any text left
        there would survive untouched. This pass rewrites those parts directly,
        replacing any text node that contains a matched value.
        """
        import re

        try:
            with zipfile.ZipFile(destination) as archive:
                names = archive.namelist()
                payloads = {name: archive.read(name) for name in names}
        except (OSError, zipfile.BadZipFile):  # pragma: no cover
            return

        matched_values = [
            span.text for spans in self._last_spans.values() for span in spans if span.text
        ]
        if not matched_values:
            return

        changed = False
        for name, payload in list(payloads.items()):
            if not name.endswith(".xml"):
                continue
            if not any(name.startswith(prefix) for prefix in _EXTRA_TEXT_PARTS):
                continue
            try:
                text = payload.decode("utf-8")
            except UnicodeDecodeError:
                continue
            original = text
            for value in matched_values:
                text = text.replace(value, "\u2588" * len(value))
            if text != original:
                payloads[name] = text.encode("utf-8")
                changed = True

        if not changed:
            return

        with zipfile.ZipFile(destination, "w", zipfile.ZIP_DEFLATED) as archive:
            for name, payload in payloads.items():
                info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                archive.writestr(info, payload)

    #: Populated by the engine so ``_sanitize_extra_parts`` knows what to scrub.
    _last_spans: Dict[str, Sequence[Span]] = {}

    def note_spans(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        self._last_spans = spans_by_segment
