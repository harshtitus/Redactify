"""TRD section 33 — OCR confidence bands.

The engine reports a per-word confidence (Tesseract's own score) and must
classify every word into the three bands the TRD names:

    high   >= 0.90
    medium >= 0.75
    low    <  0.75

and a low-confidence match must be highlighted for user review rather than
silently treated as reliable.
"""
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

import pytest

from redactify.formats.image_format import OcrWord

pytestmark = [pytest.mark.unit]


def _word(confidence: float) -> OcrWord:
    return OcrWord("secret", (0, 0, 6, 6), confidence)


@pytest.mark.parametrize(
    "confidence,expected",
    [
        (1.0, "high"),
        (0.90, "high"),  # exactly at the boundary is high
        (0.8999, "medium"),
        (0.80, "medium"),
        (0.75, "medium"),  # exactly at the boundary is medium
        (0.7499, "low"),
        (0.0, "low"),
    ],
)
@pytest.mark.requirement("OCR-004")
def test_confidence_bands_match_trd_section_33(confidence, expected):
    assert _word(confidence).band == expected


@pytest.mark.requirement("OCR-004")
def test_to_dict_reports_the_band():
    data = _word(0.95).to_dict()
    assert data["band"] == "high"
    assert _word(0.80).to_dict()["band"] == "medium"
    assert _word(0.50).to_dict()["band"] == "low"


@pytest.mark.requirement("OCR-004")
def test_image_segments_report_the_band():
    from pathlib import Path

    from redactify.formats.image_format import ImageAdapter

    adapter = ImageAdapter(Path("unused.png"))
    adapter._words = [_word(0.95), _word(0.50)]

    locations = [segment.location for segment in adapter.segments()]

    assert locations[0]["band"] == "high"
    assert locations[1]["band"] == "low"


@pytest.mark.requirement("OCR-004")
def test_a_low_confidence_match_is_flagged_for_review():
    """TRD section 33: low-confidence matches are highlighted, not silent."""
    import io
    from pathlib import Path

    from PIL import Image

    from redactify.formats.image_format import ImageAdapter
    from redactify.matcher import Span
    from redactify.models import RedactionRule

    adapter = ImageAdapter(Path("unused.png"))
    adapter._image = Image.new("RGB", (40, 20), "white")
    low = _word(0.50)
    high = _word(0.95)
    adapter._words = [low, high]
    rule = RedactionRule(id="r1", pattern="secret")

    def span(word):
        return Span(start=0, end=6, rule=rule, text="secret", replacement="[REDACTED]", confidence=1.0)

    adapter.apply({"w0": [span(low)], "w1": [span(high)]})

    warnings = adapter.unsupported_content()
    assert any("low OCR confidence" in warning for warning in warnings), warnings
