"""Format detection and adapter selection (PRD section 5.2, TRD section 51).

The rule is: extension + signature + parser validation. Extension alone is
never trusted, because a text file renamed to ``.pdf`` must be rejected rather
than parsed as a PDF.

Signature checks are content-based, and the adapter's ``can_open`` is the final
authority: it performs the parser validation step. When the declared extension
and the real content disagree, the content wins and a warning is recorded.
"""

from __future__ import annotations

import zipfile
from pathlib import Path
from typing import Dict, List, Optional, Tuple, Type

from ..errors import (
    CorruptedDocumentError,
    InvalidDocumentError,
    UnsupportedFileTypeError,
)
from .base import DocumentAdapter
from .csv_format import CsvAdapter
from .docx_format import DocxAdapter
from .html_format import HtmlAdapter
from .image_format import ImageAdapter
from .json_format import JsonAdapter
from .markdown_format import MarkdownAdapter
from .pdf_format import PdfAdapter
from .pptx_format import PptxAdapter
from .text import TextAdapter
from .xlsx_format import XlsxAdapter

# Ordered most-specific first. ZIP containers must be tried before the generic
# text adapter, because an OOXML file also decodes as bytes.
_ADAPTERS: Tuple[Type[DocumentAdapter], ...] = (
    PdfAdapter,
    DocxAdapter,
    XlsxAdapter,
    PptxAdapter,
    ImageAdapter,
    JsonAdapter,
    HtmlAdapter,
    CsvAdapter,
    MarkdownAdapter,
    TextAdapter,
)

# Leading-byte signatures, used for the explicit mismatch report.
_SIGNATURES = {
    "pdf": (b"%PDF-",),
    "png": (b"\x89PNG\r\n\x1a\n",),
    "jpeg": (b"\xff\xd8\xff",),
    "gif": (b"GIF87a", b"GIF89a"),
    "bmp": (b"BM",),
    "tiff": (b"II*\x00", b"MM\x00*"),
    "zip": (b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08"),
}

# Extensions whose real container is a ZIP archive.
_OOXML_EXTENSIONS = {
    ".docx": "docx",
    ".xlsx": "xlsx",
    ".xlsm": "xlsx",
    ".pptx": "pptx",
}

SUPPORTED_EXTENSIONS = frozenset(
    {
        ".pdf", ".txt", ".csv", ".tsv", ".json", ".md", ".markdown",
        ".docx", ".xlsx", ".xlsm", ".pptx", ".html", ".htm",
        ".tif", ".tiff", ".jpg", ".jpeg", ".png", ".bmp", ".gif",
    }
)


def signature_format(path: Path) -> Optional[str]:
    """Return the format implied by the file's leading bytes, or ``None``."""
    try:
        with open(path, "rb") as handle:
            header = handle.read(16)
    except OSError:
        return None
    for name, signatures in _SIGNATURES.items():
        for signature in signatures:
            if header.startswith(signature):
                return name
    return None


def _ooxml_kind(path: Path) -> Optional[str]:
    """Return the OOXML flavour of a ZIP file, if it is one.

    A real OOXML package always contains ``[Content_Types].xml``. A ZIP that
    merely has a ``word/document.xml`` entry is a lookalike, not a DOCX, and
    must not be treated as one.
    """
    try:
        with zipfile.ZipFile(path) as archive:
            names = set(archive.namelist())
    except (OSError, zipfile.BadZipFile):
        return None
    if "[Content_Types].xml" not in names:
        return None
    if "word/document.xml" in names:
        return "docx"
    if "xl/workbook.xml" in names:
        return "xlsx"
    if "ppt/presentation.xml" in names:
        return "pptx"
    return None


def describe_mismatch(path: Path) -> Optional[str]:
    """Return a human-readable warning if extension and content disagree."""
    path = Path(path)
    suffix = path.suffix.lower()
    actual = signature_format(path)

    if suffix in _OOXML_EXTENSIONS:
        kind = _ooxml_kind(path)
        if kind is None:
            return (
                f"{path.name!r} has a {suffix} extension but is not a valid "
                f"Office Open XML package"
            )
        if kind != _OOXML_EXTENSIONS[suffix]:
            return (
                f"{path.name!r} has a {suffix} extension but its content is a "
                f"{kind} package"
            )
        return None

    expected = {
        ".pdf": "pdf",
        ".png": "png",
        ".jpg": "jpeg",
        ".jpeg": "jpeg",
        ".gif": "gif",
        ".bmp": "bmp",
        ".tif": "tiff",
        ".tiff": "tiff",
    }.get(suffix)

    if expected is None:
        # Text-family extension: a binary signature is the mismatch.
        if actual in {"pdf", "png", "jpeg", "gif", "bmp", "tiff", "zip"}:
            return (
                f"{path.name!r} has a {suffix} extension but its content is "
                f"{actual}"
            )
        return None

    if actual != expected:
        return (
            f"{path.name!r} has a {suffix} extension but its content is "
            f"{actual or 'unrecognised'}"
        )
    return None


def select_adapter(path: Path, **options) -> DocumentAdapter:
    """Choose and construct the adapter for ``path``.

    Selection is by *content*, with the extension used only to reject files
    whose signature disagrees. Raises ``UnsupportedFileTypeError`` when no
    adapter claims the file.
    """
    path = Path(path)

    if not path.exists():
        raise InvalidDocumentError(f"The document does not exist: {path.name}")
    if path.is_dir():
        raise InvalidDocumentError(f"The path is a directory, not a document: {path.name}")

    if path.suffix.lower() not in SUPPORTED_EXTENSIONS:
        # The extension is unknown, but the content may still be a format we
        # support. Detection is signature-based (PRD section 5.2: "Validate file
        # extensions and actual file signatures"), so a genuine PDF named
        # ``.dat`` is still a PDF. Only when the content is also unrecognised
        # is the file refused.
        if signature_format(path) is None and _ooxml_kind(path) is None:
            raise UnsupportedFileTypeError(
                f"Unsupported file extension {path.suffix!r} and the content "
                f"does not match any supported format signature. Supported "
                f"extensions: {', '.join(sorted(SUPPORTED_EXTENSIONS))}."
            )

    # An empty file is a legitimate, if trivial, document: TXT tests require an
    # empty file to redact to an empty file with zero replacements rather than
    # to error. Only a *declared* binary format is rejected for being empty,
    # because a zero-byte file cannot carry that format's signature.
    if path.stat().st_size == 0:
        if path.suffix.lower() in {".pdf", ".png", ".jpg", ".jpeg", ".gif", ".bmp",
                                   ".tif", ".tiff", ".docx", ".xlsx", ".xlsm", ".pptx"}:
            raise CorruptedDocumentError(
                f"The file is empty, so it cannot be a valid "
                f"{path.suffix.lstrip('.').upper()} document."
            )
        return TextAdapter(path)

    # A declared-extension/signature disagreement is a hard rejection, but only
    # when the extension is one we claim to support. An unknown extension such
    # as ``.dat`` makes no promise about the content, so the signature decides
    # (see the signature-based branch above).
    if path.suffix.lower() in SUPPORTED_EXTENSIONS:
        mismatch = describe_mismatch(path)
        if mismatch:
            raise InvalidDocumentError(
                f"File format validation failed: {mismatch}. The extension is "
                f"not trusted; rename the file to match its actual content."
            )

    # A structured extension is a promise about the content. If the parser for
    # that format cannot read the file, the file is malformed and must be
    # reported as such. Falling back to a plain-text parse would "succeed"
    # while silently leaving the structure uninspected, which is exactly the
    # false sanitisation success the requirements forbid.
    if path.suffix.lower() in SUPPORTED_EXTENSIONS:
        strict_error = _strict_parse_check(path)
        if strict_error is not None:
            raise CorruptedDocumentError(strict_error)

    # A ZIP archive must never reach a non-ZIP adapter.
    _zip_guard(path)

    adapter_options = _options_for(path, options)
    for adapter_class in _ADAPTERS:
        try:
            if adapter_class.can_open(path):
                return adapter_class(path, **adapter_options.get(adapter_class, {}))
        except Exception:  # noqa: BLE001 - a failing probe is simply not a match
            continue

    raise UnsupportedFileTypeError(
        f"The file {path.name!r} does not match any supported document format. "
        f"Its extension claims {path.suffix!r} but its content was not "
        f"recognised by any format parser."
    )


def _zip_guard(path: Path) -> None:
    """Refuse to let a ZIP container be handled by a non-ZIP adapter.

    If the file is a ZIP but none of the OOXML adapters claimed it, the archive
    is either a lookalike or an unsupported container. Falling through to the
    text adapter would "succeed" while the archive's real content went
    uninspected, and would also destroy the archive. Both outcomes are
    forbidden, so the file is rejected instead.
    """
    if signature_format(path) != "zip":
        return
    if _ooxml_kind(path) is not None:
        return
    raise UnsupportedFileTypeError(
        f"{path.name!r} is a ZIP archive but is not a supported Office Open XML "
        f"document (it has no [Content_Types].xml, or no recognised OOXML "
        f"part). Archive contents cannot be inspected, so the file is refused "
        f"rather than reported as sanitised."
    )


def _strict_parse_check(path: Path) -> Optional[str]:
    """Validate a structured file against its declared extension.

    Returns an error message when the content cannot be parsed as the format
    the extension promises, or ``None`` when the file is fine (or the
    extension makes no structural promise).
    """
    suffix = path.suffix.lower()

    if suffix == ".json":
        import json

        try:
            json.loads(path.read_text(encoding="utf-8-sig"))
        except UnicodeDecodeError:
            return "The file has a .json extension but is not valid UTF-8 text."
        except json.JSONDecodeError as exc:
            return (
                f"The file has a .json extension but is not valid JSON: "
                f"{exc.msg} (line {exc.lineno}, column {exc.colno}). It must be "
                f"repaired before it can be redacted safely."
            )
        return None

    if suffix in {".csv", ".tsv"}:
        if not CsvAdapter.can_open(path):
            return (
                f"The file has a {suffix} extension but could not be parsed as "
                f"delimited text, so its structure cannot be preserved."
            )
        return None

    if suffix in {".html", ".htm"}:
        if not HtmlAdapter.can_open(path):
            return (
                f"The file has a {suffix} extension but contains no HTML "
                f"structure, so it cannot be processed as HTML."
            )
        return None

    return None


def _options_for(path: Path, options: Dict[str, object]) -> Dict[type, Dict[str, object]]:
    """Route engine options to the adapters that accept them."""
    ocr_engine = options.get("ocr_engine")
    return {
        MarkdownAdapter: {
            "redact_code_blocks": bool(options.get("redact_code_blocks", False)),
            "redact_urls": bool(options.get("redact_urls", True)),
        },
        HtmlAdapter: {
            "sanitize_scripts": bool(options.get("sanitize_scripts", False)),
            "sanitize_comments": bool(options.get("sanitize_comments", False)),
        },
        ImageAdapter: {
            "ocr_engine": ocr_engine,
            "remove_metadata": bool(options.get("remove_metadata", True)),
        },
        PdfAdapter: {"ocr_engine": ocr_engine},
    }


def supported_formats() -> List[str]:
    """Return the canonical list of supported format names."""
    return [adapter.format_name for adapter in _ADAPTERS]
