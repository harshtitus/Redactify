"""JSON adapter (TRD section 25).

JSON is parsed into a structured representation, never string-replaced. Both
keys and string values are searchable, because JSON-004 requires sensitive
information used as a key to be handled according to the configured rules.

The output is re-serialised with the ``json`` module, so it is always valid.
The original indentation style is remembered and reproduced so unrelated
formatting changes do not appear in the diff.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Dict, Iterable, List, Sequence, Tuple

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span, apply_spans
from .base import DocumentAdapter, Segment, is_windows_reserved_name


class JsonAdapter(DocumentAdapter):
    """Adapter for ``.json`` files."""

    format_name = "json"
    extensions = (".json",)

    def __init__(self, path: Path) -> None:
        super().__init__(path)
        self._data: Any = None
        self._indent = 2
        self._newline = "\n"
        self._had_bom = False
        self._trailing_newline = False
        self._replacement_mode = "char"
        self._fixed_text = None

    @classmethod
    def can_open(cls, path: Path) -> bool:
        if is_windows_reserved_name(path):
            return False
        try:
            raw = Path(path).read_bytes()
        except OSError:
            return False
        if b"\x00" in raw[:4096]:
            return False
        try:
            json.loads(raw.decode("utf-8-sig"))
        except (UnicodeDecodeError, json.JSONDecodeError):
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
            text = raw.decode("utf-8-sig")
        except UnicodeDecodeError as exc:
            raise CorruptedDocumentError(
                "The JSON file is not valid UTF-8 text."
            ) from exc

        try:
            self._data = json.loads(text)
        except json.JSONDecodeError as exc:
            raise CorruptedDocumentError(
                f"The JSON file is not valid JSON: {exc.msg} "
                f"(line {exc.lineno}, column {exc.colno})."
            ) from exc

        self._indent = self._detect_indent(text)
        self._newline = "\r\n" if "\r\n" in text else "\n"
        self._trailing_newline = text.endswith("\n")
        self._opened = True

    @staticmethod
    def _detect_indent(text: str) -> int:
        for line in text.splitlines():
            stripped = line.lstrip(" ")
            if stripped and stripped != line:
                return len(line) - len(stripped)
        return 2

    def segments(self) -> Iterable[Segment]:
        """Walk the parsed document, yielding every key and string value."""
        counter = 0
        offset = 0
        stack: List[Tuple[str, Any]] = [("$", self._data)]

        while stack:
            json_path, node = stack.pop()
            if isinstance(node, dict):
                for key, value in node.items():
                    segment = Segment(
                        segment_id=f"k{counter}",
                        text=str(key),
                        location={"kind": "json_key", "path": json_path, "key": key},
                        offset=offset,
                        page=1,
                        segment_type="json_key",
                    )
                    yield segment
                    offset += len(str(key)) + 1
                    counter += 1
                    stack.append((f"{json_path}.{key}", value))
            elif isinstance(node, list):
                for index, value in enumerate(node):
                    stack.append((f"{json_path}[{index}]", value))
            elif isinstance(node, str):
                yield Segment(
                    segment_id=f"v{counter}",
                    text=node,
                    location={"kind": "json_value", "path": json_path},
                    offset=offset,
                    page=1,
                    segment_type="json_value",
                )
                offset += len(node) + 1
                counter += 1

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        # Key spans are resolved against the key text, value spans against the
        # value text. Both are located by their JSON path so a value that
        # appears twice is only changed where the match occurred.
        replacements: Dict[Tuple[str, str], str] = {}

        for segment_id, spans in spans_by_segment.items():
            if not spans:
                continue
            # Re-walk to find this segment's current text and location.
            for segment in self.segments():
                if segment.segment_id != segment_id:
                    continue
                new_text, _ = apply_spans(
                    segment.text, spans, self._replacement_mode, self._fixed_text
                )
                replacements[
                    (segment.segment_type, json.dumps(segment.location, sort_keys=True))
                ] = new_text
                break

        if not replacements:
            return
        self._data = self._rebuild(self._data, "$", replacements)

    def _rebuild(self, node: Any, json_path: str, replacements: Dict[Tuple[str, str], str]) -> Any:
        if isinstance(node, dict):
            rebuilt = {}
            for key, value in node.items():
                key_location = json.dumps(
                    {"kind": "json_key", "path": json_path, "key": key}, sort_keys=True
                )
                new_key = replacements.get(("json_key", key_location), str(key))
                rebuilt[new_key] = self._rebuild(value, f"{json_path}.{key}", replacements)
            return rebuilt
        if isinstance(node, list):
            return [
                self._rebuild(item, f"{json_path}[{index}]", replacements)
                for index, item in enumerate(node)
            ]
        if isinstance(node, str):
            value_location = json.dumps(
                {"kind": "json_value", "path": json_path}, sort_keys=True
            )
            return replacements.get(("json_value", value_location), node)
        return node

    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def sanitize_metadata(self) -> None:
        return None

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        text = json.dumps(self._data, indent=self._indent, ensure_ascii=False)
        if self._trailing_newline:
            text += "\n"
        if self._newline == "\r\n":
            text = text.replace("\n", "\r\n")
        encoding = "utf-8-sig" if self._had_bom else "utf-8"
        destination.write_text(text, encoding=encoding, newline="")

    @property
    def data(self) -> Any:
        return self._data
