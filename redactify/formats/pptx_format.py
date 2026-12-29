"""PPTX adapter (TRD section 30).

Supports slide text, text shapes, tables, speaker notes, comments where
supported, hidden slides and document properties. Text is split across XML
elements by PowerPoint, so each text frame is treated as one logical segment and
the run redistribution mirrors the DOCX approach: the first run receives the
whole new text and the others are emptied, which guarantees no fragment of the
original value survives.
"""

from __future__ import annotations

import zipfile
from pathlib import Path
from typing import Dict, Iterable, List, Sequence, Tuple

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span, build_replacement
from .base import DocumentAdapter, Segment
from .base import check_archive_limits


def _require_python_pptx():
    try:
        import pptx  # noqa: F401
    except ImportError as exc:  # pragma: no cover - dependency is declared
        raise InvalidDocumentError(
            "PPTX support requires the 'python-pptx' package."
        ) from exc
    return pptx


class PptxAdapter(DocumentAdapter):
    """Adapter for ``.pptx`` files."""

    format_name = "pptx"
    extensions = (".pptx",)

    def __init__(self, path: Path) -> None:
        super().__init__(path)
        self._presentation = None
        self._replacement_mode = "char"
        self._fixed_text = None
        # segment_id -> (text_frame, [paragraph, ...], [run, ...], text)
        self._segments: Dict[str, Tuple[object, List[object], List[object], str]] = {}
        self._slide_index: Dict[str, int] = {}

    @classmethod
    def can_open(cls, path: Path) -> bool:
        path = Path(path)
        if path.suffix.lower() != ".pptx":
            return False
        if not zipfile.is_zipfile(path):
            return False
        try:
            with zipfile.ZipFile(path) as archive:
                names = set(archive.namelist())
        except (OSError, zipfile.BadZipFile):
            return False
        return "ppt/presentation.xml" in names

    def open(self) -> None:
        if not self.can_open(self.path):
            raise CorruptedDocumentError(
                "The file is not a valid PPTX package (missing "
                "ppt/presentation.xml or not a ZIP container)."
            )
        check_archive_limits(self.path)
        pptx = _require_python_pptx()
        try:
            self._presentation = pptx.Presentation(str(self.path))
        except Exception as exc:
            raise CorruptedDocumentError(
                f"The PPTX package could not be parsed: {type(exc).__name__}."
            ) from exc

        self._segments = {}
        self._slide_index = {}
        counter = 0
        for slide_number, slide in enumerate(self._presentation.slides, start=1):
            for text_frame in self._text_frames(slide):
                paragraphs: List[object] = []
                runs: List[object] = []
                for paragraph in text_frame.paragraphs:
                    paragraphs.append(paragraph)
                    runs.extend(paragraph.runs)
                text = "".join(run.text or "" for run in runs)
                if not text:
                    continue
                segment_id = f"t{counter}"
                self._segments[segment_id] = (text_frame, paragraphs, runs, text)
                self._slide_index[segment_id] = slide_number
                counter += 1

            if getattr(slide, "has_notes_slide", False) and slide.notes_slide is not None:
                notes_frame = getattr(slide.notes_slide, "notes_text_frame", None)
                if notes_frame is not None:
                    paragraphs = list(notes_frame.paragraphs)
                    runs = [run for p in paragraphs for run in p.runs]
                    text = "".join(run.text or "" for run in runs)
                    if text:
                        segment_id = f"n{counter}"
                        self._segments[segment_id] = (
                            notes_frame, paragraphs, runs, text,
                        )
                        self._slide_index[segment_id] = slide_number
                        counter += 1

        try:
            with zipfile.ZipFile(self.path) as archive:
                names = archive.namelist()
        except (OSError, zipfile.BadZipFile):  # pragma: no cover
            names = []
        for name in names:
            if name.startswith("ppt/embeddings/") or name.startswith("ppt/media/"):
                self.warnings.append(
                    f"Embedded object {name} is not text and was not inspected"
                )
            if name.startswith("ppt/charts/"):
                self.warnings.append(
                    f"Chart part {name} holds no scannable text frames and "
                    "was not inspected"
                )
        self._opened = True

    def _text_frames(self, slide) -> Iterable[object]:
        """Yield every text frame on a slide, including tables and group shapes."""
        for shape in slide.shapes:
            frame = getattr(shape, "text_frame", None)
            if frame is not None and getattr(frame, "paragraphs", None) is not None:
                yield frame
            # A graphic frame that is not a table (an embedded worksheet,
            # chart or OLE object) makes python-pptx's `.table` RAISE
            # ValueError - `getattr` with a default does not protect against
            # that, and one such shape used to abort the whole document.
            # `has_table` is the documented guard.
            if getattr(shape, "has_table", False):
                table = shape.table
                for row in table.rows:
                    for cell in row.cells:
                        cell_frame = getattr(cell, "text_frame", None)
                        if cell_frame is not None:
                            yield cell_frame
            if getattr(shape, "shape_type", None) is not None and hasattr(shape, "shapes"):
                for child in shape.shapes:  # group shape
                    child_frame = getattr(child, "text_frame", None)
                    if child_frame is not None:
                        yield child_frame

    def segments(self) -> Iterable[Segment]:
        offset = 0
        for segment_id, (_frame, _paragraphs, _runs, text) in self._segments.items():
            yield Segment(
                segment_id=segment_id,
                text=text,
                location={
                    "kind": "powerpoint",
                    "slide": self._slide_index.get(segment_id, 1),
                    "segment": segment_id,
                },
                offset=offset,
                page=self._slide_index.get(segment_id, 1),
                segment_type="pptx_text_frame",
            )
            offset += len(text) + 1

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        for segment_id, spans in spans_by_segment.items():
            if not spans:
                continue
            entry = self._segments.get(segment_id)
            if entry is None:
                continue
            frame, paragraphs, runs, text = entry
            new_text = self._apply_to_text(text, spans)
            self._redistribute(runs, new_text)
            self._segments[segment_id] = (frame, paragraphs, runs, new_text)

    def _apply_to_text(self, text: str, spans: Sequence[Span]) -> str:
        result = text
        for span in sorted(spans, key=lambda s: s.start, reverse=True):
            if span.end > len(result):
                continue
            replacement = build_replacement(
                span.rule,
                result[span.start:span.end],
                self._replacement_mode,
                self._fixed_text,
            )
            result = result[: span.start] + replacement + result[span.end:]
        return result

    @staticmethod
    def _redistribute(runs: List[object], new_text: str) -> None:
        if not runs:
            return
        runs[0].text = new_text
        for run in runs[1:]:
            run.text = ""

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def sanitize_metadata(self) -> None:
        if self._presentation is None:
            return
        properties = self._presentation.core_properties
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
        if self._presentation is None:  # pragma: no cover
            raise InvalidDocumentError("The presentation has not been opened.")
        self._presentation.save(str(destination))

    @property
    def presentation(self):
        return self._presentation
