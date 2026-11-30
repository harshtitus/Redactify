"""Document format adapters."""

from __future__ import annotations

from .base import DocumentAdapter, Segment
from .csv_format import CsvAdapter
from .docx_format import DocxAdapter
from .html_format import HtmlAdapter
from .image_format import ImageAdapter, NullOcr, OcrWord, TesseractOcr, select_ocr_engine
from .json_format import JsonAdapter
from .markdown_format import MarkdownAdapter
from .pdf_format import PdfAdapter
from .pptx_format import PptxAdapter
from .registry import (
    SUPPORTED_EXTENSIONS,
    describe_mismatch,
    select_adapter,
    signature_format,
    supported_formats,
)
from .text import TextAdapter
from .xlsx_format import XlsxAdapter

__all__ = [
    "DocumentAdapter",
    "Segment",
    "TextAdapter",
    "CsvAdapter",
    "JsonAdapter",
    "MarkdownAdapter",
    "HtmlAdapter",
    "DocxAdapter",
    "XlsxAdapter",
    "PptxAdapter",
    "PdfAdapter",
    "ImageAdapter",
    "OcrWord",
    "TesseractOcr",
    "NullOcr",
    "select_ocr_engine",
    "select_adapter",
    "signature_format",
    "describe_mismatch",
    "supported_formats",
    "SUPPORTED_EXTENSIONS",
]
