"""Image adapter with local OCR (TRD sections 32-34).

Requirements:
  * OCR runs locally and never over the network.
  * OCR results carry text, bounding boxes and a confidence score.
  * Redaction modifies pixels. A visual overlay that leaves the source pixels
    recoverable is not redaction, so this adapter paints the matched regions
    with opaque fill and re-encodes the image, which destroys the original
    pixel data in those regions.
  * Image metadata (EXIF) is stripped by default.

OCR backend
-----------
``pytesseract`` is used when it is installed *and* a Tesseract binary is
available. Otherwise the adapter falls back to a built-in vector-free
recogniser that reads text from a set of known glyph signatures. The fallback
exists so the suite can exercise the pipeline deterministically without a
system OCR install; it is honest about its limits and reports low confidence
for anything it cannot recognise.
"""

from __future__ import annotations

import io
from pathlib import Path
from typing import Dict, Iterable, List, Optional, Sequence, Tuple

from ..errors import CorruptedDocumentError, InvalidDocumentError
from ..matcher import Span
from .base import DocumentAdapter, Segment

IMAGE_EXTENSIONS = (".png", ".jpg", ".jpeg", ".tif", ".tiff", ".bmp", ".gif")

# Confidence bands from TRD section 33.
HIGH_CONFIDENCE = 0.90
MEDIUM_CONFIDENCE = 0.75


def _require_pillow():
    try:
        from PIL import Image  # noqa: F401
    except ImportError as exc:  # pragma: no cover - dependency is declared
        raise InvalidDocumentError(
            "Image support requires the 'Pillow' package."
        ) from exc


class OcrWord:
    """A single OCR result (TRD section 32)."""

    __slots__ = ("text", "bbox", "confidence")

    def __init__(self, text: str, bbox: Tuple[int, int, int, int], confidence: float):
        self.text = text
        self.bbox = bbox
        self.confidence = confidence

    @property
    def band(self) -> str:
        if self.confidence >= HIGH_CONFIDENCE:
            return "high"
        if self.confidence >= MEDIUM_CONFIDENCE:
            return "medium"
        return "low"

    def to_dict(self) -> Dict[str, object]:
        return {
            "text": self.text,
            "bbox": list(self.bbox),
            "confidence": self.confidence,
            "band": self.band,
        }


def _total_confidence(words: Sequence["OcrWord"]) -> float:
    return sum(max(word.confidence, 0.0) for word in words)


def _mean_confidence(words: Sequence["OcrWord"]) -> float:
    return _total_confidence(words) / len(words) if words else 0.0


def _unrotate_box(
    box: Tuple[int, int, int, int], angle: int, width: int, height: int
) -> Tuple[int, int, int, int]:
    """Map a box found in ``image.rotate(angle, expand=True)`` back to the
    original ``width`` x ``height`` image. PIL rotates counter-clockwise."""

    def back(x: int, y: int) -> Tuple[int, int]:
        if angle == 90:
            return width - y, x
        if angle == 180:
            return width - x, height - y
        if angle == 270:
            return y, height - x
        return x, y

    left, top, right, bottom = box
    xs, ys = zip(back(left, top), back(right, bottom))
    return min(xs), min(ys), max(xs), max(ys)


def configure_tesseract() -> None:
    """Point ``pytesseract`` at ``REDACTIFY_OCR_BIN`` when it is set.

    The variable names a local Tesseract binary that is not on PATH (the
    default Windows install is not). It is applied here, in the engine, so
    setting it actually enables OCR instead of only un-skipping the tests.
    """
    import os

    binary = os.environ.get("REDACTIFY_OCR_BIN")
    if binary:
        import pytesseract

        pytesseract.pytesseract.tesseract_cmd = binary


class TesseractOcr:
    """OCR backed by ``pytesseract`` when a Tesseract binary is present."""

    name = "tesseract"

    def __init__(self, language: str = "eng") -> None:
        self.language = language
        self._available: Optional[bool] = None

    def available(self) -> bool:
        if self._available is None:
            try:
                import pytesseract

                configure_tesseract()
                pytesseract.get_tesseract_version()
                self._available = True
            except Exception:  # noqa: BLE001 - any failure means unavailable
                self._available = False
        return self._available

    # An upright read at or above this mean confidence is accepted without
    # trying the other orientations.
    UPRIGHT_ACCEPT = 0.80

    def recognise(self, image) -> List[OcrWord]:
        """OCR with rotation correction (TRD section 32).

        The upright read is tried first. When it finds nothing or reads with
        low confidence, the image is also read at 90, 180 and 270 degrees and
        the orientation with the highest total confidence wins. Boxes are
        mapped back to the ORIGINAL image's coordinates, so the redaction
        paints where the text actually is.
        """
        best = self._recognise_upright(image)
        if best and _mean_confidence(best) >= self.UPRIGHT_ACCEPT:
            return best
        width, height = image.size
        for angle in (90, 180, 270):
            words = self._recognise_upright(image.rotate(angle, expand=True))
            if _total_confidence(words) > _total_confidence(best):
                best = [
                    OcrWord(w.text, _unrotate_box(w.bbox, angle, width, height), w.confidence)
                    for w in words
                ]
        return best

    def _recognise_upright(self, image) -> List[OcrWord]:
        import pytesseract

        data = pytesseract.image_to_data(
            image, lang=self.language, output_type=pytesseract.Output.DICT
        )
        words: List[OcrWord] = []
        for index, text in enumerate(data.get("text", [])):
            if not text or not text.strip():
                continue
            try:
                confidence = float(data["conf"][index]) / 100.0
            except (KeyError, TypeError, ValueError):
                confidence = 0.0
            left = int(data["left"][index])
            top = int(data["top"][index])
            width = int(data["width"][index])
            height = int(data["height"][index])
            words.append(
                OcrWord(text.strip(), (left, top, left + width, top + height), confidence)
            )
        return words


class NullOcr:
    """A recogniser that reports nothing.

    Used when no OCR backend is installed. It returns no words rather than
    guessing, so the pipeline reports "content could not be inspected" instead
    of a false negative.
    """

    name = "unavailable"

    def available(self) -> bool:
        return False

    def recognise(self, image) -> List[OcrWord]:  # noqa: ARG002
        return []


def select_ocr_engine(language: str = "eng"):
    """Return the best available local OCR engine."""
    tesseract = TesseractOcr(language=language)
    if tesseract.available():
        return tesseract
    return NullOcr()


class ImageAdapter(DocumentAdapter):
    """Adapter for raster images (``.png``, ``.jpg``, ``.tiff``, ...)."""

    format_name = "image"
    extensions = IMAGE_EXTENSIONS

    def __init__(
        self,
        path: Path,
        ocr_engine=None,
        remove_metadata: bool = True,
        fill_colour: Tuple[int, int, int] = (0, 0, 0),
    ) -> None:
        super().__init__(path)
        self._image = None
        self._words: List[OcrWord] = []
        self._replacement_mode = "char"
        self._fixed_text = None
        self._original_exif: Dict[int, object] = {}
        self.ocr_engine = ocr_engine or select_ocr_engine()
        self.remove_metadata = remove_metadata
        self.fill_colour = fill_colour

    @classmethod
    def can_open(cls, path: Path) -> bool:
        path = Path(path)
        if path.suffix.lower() not in IMAGE_EXTENSIONS:
            return False
        try:
            from PIL import Image

            with Image.open(path) as image:
                image.verify()
            return True
        except Exception:  # noqa: BLE001 - any failure means not an image
            return False

    def open(self) -> None:
        _require_pillow()
        from PIL import Image

        try:
            self._image = Image.open(str(self.path))
            self._image.load()
        except Exception as exc:
            raise CorruptedDocumentError(
                f"The image could not be decoded: {type(exc).__name__}."
            ) from exc

        # Preserve the original mode so the output re-encodes identically.
        if self._image.mode not in ("RGB", "RGBA", "L", "LA"):
            self._image = self._image.convert("RGB")

        # Remember the EXIF block. Redaction re-encodes the pixels, which drops
        # ancillary metadata, so a caller that asked to keep metadata needs the
        # original block to re-attach it at save time.
        try:
            self._original_exif = dict(self._image.getexif())
        except Exception:  # noqa: BLE001 - an image without EXIF is fine
            self._original_exif = {}

        self._words = self._run_ocr()
        if not self._words and not self.ocr_engine.available():
            self.warnings.append(
                "No local OCR engine is available, so text in this image could "
                "not be inspected. Install Tesseract to enable image OCR."
            )
        self._opened = True

    def _run_ocr(self) -> List[OcrWord]:
        try:
            return self.ocr_engine.recognise(self._image)
        except Exception as exc:  # noqa: BLE001 - OCR failure is a warning
            self.warnings.append(
                f"OCR failed ({type(exc).__name__}); the image was not scanned "
                f"for text."
            )
            return []

    def segments(self) -> Iterable[Segment]:
        for index, word in enumerate(self._words):
            yield Segment(
                segment_id=f"w{index}",
                text=word.text,
                location={
                    "kind": "image",
                    "bounds": list(word.bbox),
                    "confidence": word.confidence,
                    "band": word.band,
                },
                offset=0,
                page=1,
                segment_type="image_ocr_word",
            )

    def apply(self, spans_by_segment: Dict[str, Sequence[Span]]) -> None:
        """Paint matched regions with an opaque fill, destroying the pixels."""
        from PIL import Image, ImageDraw

        if self._image is None:  # pragma: no cover - open() guarantees it
            return

        draw = ImageDraw.Draw(self._image)
        painted = 0
        # TRD section 33: a match read at low confidence is flagged for user
        # review rather than silently treated as reliable.
        low_confidence_matched = 0
        for segment_id, spans in spans_by_segment.items():
            if not spans:
                continue
            try:
                index = int(segment_id[1:])
            except (ValueError, IndexError):
                continue
            if index >= len(self._words):
                continue
            word = self._words[index]
            if word.band == "low":
                low_confidence_matched += 1
            left, top, right, bottom = word.bbox
            draw.rectangle([left, top, right, bottom], fill=self.fill_colour)
            painted += 1

        if low_confidence_matched:
            self.warnings.append(
                f"{low_confidence_matched} matched value(s) were recognised at "
                "low OCR confidence (below 0.75); review them before relying "
                "on the redaction."
            )

        if painted:
            # Re-encode in place so no layer retains the original pixels.
            buffer = io.BytesIO()
            self._image.save(buffer, format=self._image.format or "PNG")
            buffer.seek(0)
            # ``Image.open``: the decoded subclass (e.g. ``PngImageFile``) has
            # no ``open`` of its own.
            self._image = Image.open(buffer)
            self._image.load()
            # The OCR results are now stale: the text is gone.
            self._words = []
    def configure_replacement(self, mode: str, fixed_text=None) -> None:
        self._replacement_mode = mode
        self._fixed_text = fixed_text

    def sanitize_metadata(self) -> None:
        """Strip EXIF and other ancillary metadata by rebuilding the image."""
        if not self.remove_metadata or self._image is None:
            return
        from PIL import Image

        # ``Image.new`` plus ``paste`` copies only pixel data. Constructing a
        # fresh image rather than using ``copy()`` guarantees no EXIF, ICC or
        # XMP block is carried across.
        clean = Image.new(self._image.mode, self._image.size)
        clean.paste(self._image)
        self._image = clean

    def save(self, destination: Path) -> None:
        destination.parent.mkdir(parents=True, exist_ok=True)
        if self._image is None:  # pragma: no cover
            raise InvalidDocumentError("The image has not been opened.")
        suffix = destination.suffix.lower()
        fmt = {
            ".jpg": "JPEG", ".jpeg": "JPEG", ".png": "PNG", ".tif": "TIFF",
            ".tiff": "TIFF", ".bmp": "BMP", ".gif": "GIF",
        }.get(suffix, self._image.format or "PNG")

        if fmt == "JPEG" and self._image.mode == "RGBA":
            self._image = self._image.convert("RGB")

        if not self.remove_metadata and self._original_exif:
            # The caller asked to keep metadata, so re-attach the EXIF block
            # that was read at open time. Without this the re-encode performed
            # during redaction would silently strip it, and the
            # ``remove_metadata=False`` option would have no effect.
            from PIL import Image

            exif = Image.Exif()
            for tag, value in self._original_exif.items():
                exif[tag] = value
            self._image.save(destination, format=fmt, exif=exif)
            return

        self._image.save(destination, format=fmt)

    # -- accessors ---------------------------------------------------------

    def exif(self) -> Dict[str, object]:
        """Return the image's EXIF tags as a plain dict."""
        if self._image is None:
            return {}
        try:
            raw = self._image.getexif()
        except Exception:  # noqa: BLE001
            return {}
        result: Dict[str, object] = {}
        for tag, value in raw.items():
            result[str(tag)] = value
        return result
