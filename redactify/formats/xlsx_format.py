"""XLSX adapter (TRD section 29).

Supports worksheets, shared strings, inline strings, comments, hidden sheets and
workbook metadata. Hidden sheets are processed like visible ones: "hidden" is a
view setting, not a protection, and XLSX-001 requires hidden content to be
detected.

Formulas are treated as text. The user is warned when a redaction changes a
formula, because that can change workbook behaviour (PRD XLSX section).
"""

from __future__ import annotations

import zipfile
from pathlib import Path
from typing import Dict, Iterable, Sequence, Tuple

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span, apply_spans
from .base import DocumentAdapter, Segment
from .base import check_archive_limits


def _require_openpyxl():
    try:
        import openpyxl  # noqa: F401
    except ImportError as exc:  # pragma: no cover - dependency is declared
        raise InvalidDocumentError(
            "XLSX support requires the 'openpyxl' package."
        ) from exc
    return openpyxl


class XlsxAdapter(DocumentAdapter):
    """Adapter for ``.xlsx`` / ``.xlsm`` files."""

    format_name = "xlsx"
    extensions = (".xlsx", ".xlsm")

    def __init__(self, path: Path) -> None:
        super().__init__(path)
        self._workbook = None
        self._replacement_mode = "char"
        self._fixed_text = None
        # segment_id -> (worksheet, coordinate, attribute, original_text)
        self._cells: Dict[str, Tuple[object, str, str, str]] = {}
        self._comments: Dict[str, Tuple[object, str, str]] = {}

    @classmethod
    def can_open(cls, path: Path) -> bool:
        path = Path(path)
        if path.suffix.lower() not in {".xlsx", ".xlsm"}:
            return False
        if not zipfile.is_zipfile(path):
            return False
        try:
            with zipfile.ZipFile(path) as archive:
                names = set(archive.namelist())
        except (OSError, zipfile.BadZipFile):
            return False
        return "xl/workbook.xml" in names

    def open(self) -> None:
        if not self.can_open(self.path):
            raise CorruptedDocumentError(
                "The file is not a valid XLSX package (missing xl/workbook.xml "
                "or not a ZIP container)."
            )
        check_archive_limits(self.path)
        openpyxl = _require_openpyxl()
        try:
            self._workbook = openpyxl.load_workbook(
                str(self.path), data_only=False, keep_links=False
            )
        except Exception as exc:
            raise CorruptedDocumentError(
                f"The XLSX package could not be parsed: {type(exc).__name__}."
            ) from exc

        self._cells = {}
        self._comments = {}
        counter = 0
        for worksheet in self._workbook.worksheets:
            for row in worksheet.iter_rows():
                for cell in row:
                    value = cell.value
                    if isinstance(value, str) and value:
                        segment_id = f"s{counter}"
                        self._cells[segment_id] = (worksheet, cell.coordinate, "value", value)
                        counter += 1
                    comment = getattr(cell, "comment", None)
                    comment_text = getattr(comment, "text", None) if comment else None
                    if isinstance(comment_text, str) and comment_text:
                        comment_id = f"c{counter}"
                        self._comments[comment_id] = (comment, worksheet.title, comment_text)
                        counter += 1
            if worksheet.sheet_state != "visible":
                self.warnings.append(
                    f"Worksheet {worksheet.title!r} is {worksheet.sheet_state} "
                    f"but was processed"
                )
        self._opened = True

    def segments(self) -> Iterable[Segment]:
        offset = 0
        for segment_id, (worksheet, coordinate, _attribute, text) in self._cells.items():
            yield Segment(
                segment_id=segment_id,
                text=text,
                location={
                    "kind": "spreadsheet",
                    "sheet": worksheet.title,
                    "cell": coordinate,
                },
                offset=offset,
                page=1,
                segment_type="xlsx_cell",
            )
            offset += len(text) + 1
        for comment_id, (_comment, sheet_title, text) in self._comments.items():
            yield Segment(
                segment_id=comment_id,
                text=text,
                location={"kind": "spreadsheet", "sheet": sheet_title, "comment": True},
                offset=offset,
                page=1,
                segment_type="xlsx_comment",
            )
            offset += len(text) + 1

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        for segment_id, spans in spans_by_segment.items():
            if not spans:
                continue
            if segment_id in self._cells:
                worksheet, coordinate, attribute, text = self._cells[segment_id]
                new_text, _ = apply_spans(
                    text, spans, self._replacement_mode, self._fixed_text
                )
                if new_text != text and text.startswith("="):
                    self.warnings.append(
                        f"Formula in {worksheet.title}!{coordinate} was modified; "
                        f"this may change workbook behaviour"
                    )
                setattr(worksheet[coordinate], attribute, new_text)
                self._cells[segment_id] = (worksheet, coordinate, attribute, new_text)
            elif segment_id in self._comments:
                comment, sheet_title, text = self._comments[segment_id]
                new_text, _ = apply_spans(
                    text, spans, self._replacement_mode, self._fixed_text
                )
                if hasattr(comment, "text"):
                    comment.text = new_text
                self._comments[segment_id] = (comment, sheet_title, new_text)

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def sanitize_metadata(self) -> None:
        if self._workbook is None:
            return
        properties = self._workbook.properties
        for attribute in (
            "creator", "lastModifiedBy", "title", "subject", "description",
            "keywords", "category", "identifier", "contentStatus", "language",
        ):
            try:
                setattr(properties, attribute, "")
            except (AttributeError, ValueError):
                continue

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        if self._workbook is None:  # pragma: no cover - open() guarantees it
            raise InvalidDocumentError("The workbook has not been opened.")
        self._workbook.save(str(destination))

    @property
    def workbook(self):
        return self._workbook
