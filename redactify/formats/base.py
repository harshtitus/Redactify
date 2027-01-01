"""Format adapter interface (TRD section 10).

Each supported format implements the same five operations so that the engine,
the recovery layer and the verifier never need format-specific knowledge:

``open``             validate the file and build an in-memory representation
``segments``         yield the searchable text segments with their locations
``apply``            write the redacted spans back into the representation
``sanitize_metadata``strip metadata that could carry sensitive values
``save``             write the output document

``verify`` lives in ``verification.py`` because it re-opens the *saved* output
rather than the in-memory representation.
"""

from __future__ import annotations

import abc
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, Iterable, List, Optional, Sequence, Tuple

from ..matcher import Span


# Windows reserves these base names for legacy devices. A final path
# component using one of them (any casing, any extension) resolves to the
# device itself, not a file, and reading it can block indefinitely. Detection
# must therefore be pure name analysis: no filesystem call is safe on such a
# path. This mirrors the Win32 rule that the stem *before the first dot* is
# matched, case-insensitively.
_WINDOWS_RESERVED_STEMS = frozenset(
    {"CON", "PRN", "AUX", "NUL"}
    | {f"COM{i}" for i in range(1, 10)}
    | {f"LPT{i}" for i in range(1, 10)}
)


MAX_MEMBER_BYTES = 256 * 1024 * 1024
MAX_ARCHIVE_MEMBERS = 8_192


def check_archive_limits(path) -> None:
    """Refuse an OOXML package that would expand past the member limits.

    Mirrors the Rust engine (formats/mod.rs). ``zipfile`` never yields more
    than a member's declared ``file_size`` (it fails the CRC check instead), so
    checking the declared sizes bounds what python-docx, python-pptx and
    openpyxl can decompress later.
    """
    import zipfile

    from ..errors import CorruptedDocumentError

    try:
        with zipfile.ZipFile(path) as archive:
            members = archive.infolist()
    except (OSError, zipfile.BadZipFile) as exc:
        raise CorruptedDocumentError("The file is not a readable ZIP container.") from exc
    if len(members) > MAX_ARCHIVE_MEMBERS or any(
        member.file_size > MAX_MEMBER_BYTES for member in members
    ):
        raise CorruptedDocumentError(
            "The package exceeds the archive size limits (possible decompression bomb)."
        )


def is_windows_reserved_name(path) -> bool:
    """True when the final path component names a Windows device.

    ``con.txt``, ``NUL.`` and ``COM1.txt:ads`` are all reserved; Windows
    ignores alternate-data-stream suffixes and trailing dots/spaces, and
    matches the stem before the first dot case-insensitively.
    """
    name = Path(path).name
    name = name.split(":", 1)[0].rstrip(" .")
    stem = name.split(".", 1)[0]
    return stem.upper() in _WINDOWS_RESERVED_STEMS


@dataclass
class Segment:
    """One searchable unit of a document.

    ``location`` is opaque to the engine; only the owning adapter interprets
    it. ``offset`` is the segment's start position in the document's flattened
    text, which is what ``Detection.start``/``end`` are relative to.
    """

    segment_id: str
    text: str
    location: Dict[str, Any] = field(default_factory=dict)
    offset: int = 0
    page: Optional[int] = None
    segment_type: str = "text"


class DocumentAdapter(abc.ABC):
    """Common interface for every format adapter."""

    #: Canonical format name used in ``Detection`` records and error messages.
    format_name: str = "unknown"

    #: File extensions this adapter claims.
    extensions: tuple = ()

    def __init__(self, path: Path) -> None:
        self.path = Path(path)
        self._opened = False
        self.warnings: List[str] = []

    # -- lifecycle ---------------------------------------------------------

    @classmethod
    @abc.abstractmethod
    def can_open(cls, path: Path) -> bool:
        """Return True if this adapter can handle the file's real content."""

    @abc.abstractmethod
    def open(self) -> None:
        """Parse the document. Raises on malformed input."""

    @abc.abstractmethod
    def segments(self) -> Iterable[Segment]:
        """Yield the searchable segments of the document."""

    @abc.abstractmethod
    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        """Write resolved spans back into the document representation."""

    def joined_views(self) -> Dict[str, Tuple[str, List[int]]]:
        """Per segment id, its text without breaks between back-to-back pieces,
        and each character's index in the segment text (F38, D-184). Default:
        none."""
        return {}

    def sanitize_metadata(self) -> None:
        """Strip metadata. Default: nothing to strip."""
        return None

    @abc.abstractmethod
    def save(self, destination: Path) -> None:
        """Write the (possibly redacted) document to ``destination``."""

    # -- helpers -----------------------------------------------------------

    def unsupported_content(self) -> List[str]:
        """Return warnings about content that could not be inspected.

        PRD section 5.2: the application must not silently skip unsupported
        document elements. Adapters append to ``self.warnings`` as they parse.
        """
        return list(self.warnings)

