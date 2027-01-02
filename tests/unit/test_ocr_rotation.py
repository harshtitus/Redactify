"""Rotation correction maps OCR boxes back to the original image (TRD section 32).

No OCR engine is needed: the mapping is checked against PIL's own rotation by
marking one pixel, rotating, and mapping the rotated pixel's box back.
"""

import pytest
from PIL import Image

from redactify.formats.image_format import _unrotate_box

pytestmark = pytest.mark.unit


# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

@pytest.mark.parametrize("angle", [90, 180, 270])
@pytest.mark.requirement("OCR-004")
def test_a_box_found_in_the_rotated_image_maps_back_to_the_original(angle):
    width, height = 40, 20
    original = Image.new("L", (width, height), 0)
    x, y = 30, 5
    original.putpixel((x, y), 255)

    rotated = original.rotate(angle, expand=True)
    left, top, right, bottom = rotated.getbbox()  # the marked pixel, rotated

    mapped = _unrotate_box((left, top, right, bottom), angle, width, height)
    assert mapped == (x, y, x + 1, y + 1)


@pytest.mark.requirement("OCR-004")
def test_the_upright_box_is_unchanged():
    assert _unrotate_box((1, 2, 3, 4), 0, 10, 10) == (1, 2, 3, 4)
