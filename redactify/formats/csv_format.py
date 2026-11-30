"""CSV adapter (TRD section 24).

CSV must be parsed structurally; naive string replacement on the raw document is
forbidden. Each cell is a segment, so a match can never span a field boundary
and the quoting/delimiter structure is preserved by re-serialising with the
``csv`` module using the dialect that was detected on read.
"""

from __future__ import annotations

import csv
import io
from pathlib import Path
from typing import Dict, Iterable, List, Sequence

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span, apply_spans
from .base import DocumentAdapter, Segment, is_windows_reserved_name

_DELIMITERS = (",", "\t", ";", "|")


class CsvAdapter(DocumentAdapter):
    """Adapter for ``.csv`` / ``.tsv`` files."""

    format_name = "csv"
    extensions = (".csv", ".tsv")

    def __init__(self, path: Path) -> None:
        super().__init__(path)
        self._rows: List[List[str]] = []
        self._delimiter = ","
        self._quoting = csv.QUOTE_MINIMAL
        self._newline = "\n"
        self._had_bom = False
        self._replacement_mode = "char"
        self._fixed_text = None

    @classmethod
    def can_open(cls, path: Path) -> bool:
        """Accept ``.csv``/``.tsv`` files that decode as text and look tabular.

        The extension is required. Content sniffing alone cannot distinguish a
        one-line text file containing a pipe from a real pipe-delimited CSV, so
        claiming a ``.txt`` file here would mis-parse ordinary prose. This is
        the one place where the extension is load-bearing, and the signature
        check in the registry has already rejected any file whose content
        contradicts its extension.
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
            text = raw.decode("utf-8-sig")
        except UnicodeDecodeError:
            return False
        lines = text.splitlines()
        if not lines:
            return True
        first_line = lines[0]
        return any(first_line.count(delim) >= 1 for delim in _DELIMITERS)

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
            text = raw.decode("utf-8-sig")
        except UnicodeDecodeError as exc:
            raise CorruptedDocumentError(
                "The CSV file is not valid UTF-8 text."
            ) from exc

        self._newline = "\r\n" if "\r\n" in text else "\n"

        sample = text[:8192]
        try:
            dialect = csv.Sniffer().sniff(sample, delimiters="".join(_DELIMITERS))
            self._delimiter = dialect.delimiter
            self._quoting = dialect.quoting
        except csv.Error:
            # Fall back to the delimiter with the most occurrences on line one.
            first_line = text.splitlines()[0] if text.splitlines() else ""
            counts = {d: first_line.count(d) for d in _DELIMITERS}
            self._delimiter = max(counts, key=counts.get) if any(counts.values()) else ","

        try:
            reader = csv.reader(io.StringIO(text, newline=""), delimiter=self._delimiter)
            self._rows = [list(row) for row in reader]
        except csv.Error as exc:
            raise CorruptedDocumentError(
                f"The CSV file could not be parsed: {exc}"
            ) from exc

        # Python's csv reader silently absorbs an unterminated quoted field by
        # consuming the rest of the file. That is not a recoverable parse: the
        # row and column structure is gone, so redacting "cells" would produce
        # a document whose structure does not match the input. Reject it.
        if self._has_unterminated_quote(text):
            raise CorruptedDocumentError(
                "The CSV file contains an unterminated quoted field, so its "
                "row and column structure cannot be determined. Repair the "
                "file before redacting it."
            )

        if not self._rows:
            self._rows = [[]]
        self._opened = True

    def _has_unterminated_quote(self, text: str) -> bool:
        """Return True if a quoted field is opened and never closed.

        Tracks quote state across the whole document so a quoted field
        containing embedded newlines (which is valid) is not mistaken for an
        error.
        """
        if self._delimiter not in text and '"' not in text:
            return False
        in_quotes = False
        index = 0
        length = len(text)
        while index < length:
            char = text[index]
            if in_quotes:
                if char == '"':
                    if index + 1 < length and text[index + 1] == '"':
                        index += 2  # escaped quote
                        continue
                    in_quotes = False
            elif char == '"':
                in_quotes = True
            index += 1
        return in_quotes

    def segments(self) -> Iterable[Segment]:
        offset = 0
        for row_index, row in enumerate(self._rows):
            for column_index, value in enumerate(row):
                if not value:
                    offset += 1
                    continue
                yield Segment(
                    segment_id=f"r{row_index}c{column_index}",
                    text=value,
                    location={
                        "kind": "spreadsheet",
                        "row": row_index,
                        "column": column_index,
                        "sheet": self.path.stem,
                    },
                    offset=offset,
                    page=1,
                    segment_type="csv_cell",
                )
                offset += len(value) + 1

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        for segment_id, spans in spans_by_segment.items():
            if not spans:
                continue
            row_index, column_index = self._parse_id(segment_id)
            original = self._rows[row_index][column_index]
            self._rows[row_index][column_index], _ = apply_spans(
                original, spans, self._replacement_mode, self._fixed_text
            )

    @staticmethod
    def _parse_id(segment_id: str):
        row_part, column_part = segment_id[1:].split("c", 1)
        return int(row_part), int(column_part)

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        buffer = io.StringIO(newline="")
        writer = csv.writer(
            buffer, delimiter=self._delimiter, quoting=self._quoting, lineterminator="\n"
        )
        writer.writerows(self._rows)
        text = buffer.getvalue()
        if self._newline == "\r\n":
            text = text.replace("\n", "\r\n")
        encoding = "utf-8-sig" if self._had_bom else "utf-8"
        destination.write_text(text, encoding=encoding, newline="")

    @property
    def delimiter(self) -> str:
        return self._delimiter

    @property
    def rows(self) -> List[List[str]]:
        return self._rows
