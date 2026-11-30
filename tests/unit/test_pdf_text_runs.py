"""PDF text-run joining (PRD FR-020, TRD section 18).

A PDF content stream draws text through many string operands. Whether two
operands should be treated as one continuous string is the difference between
detecting a value and missing it, and getting it wrong is silent in both
directions:

* Joining two genuinely separate operands fuses the text, so ``(FAKE_SSN_123-45-6789)
  Tj`` followed by ``(Email: ...) Tj`` reads ``FAKE_SSN_123-45-6789Email`` and ``\\b`` no
  longer matches after the ``9`` — the SSN goes undetected.
* Separating two fragments of one word hides it. A ``TJ`` array splits a line
  for kerning, so ``Guidelines`` arrives as ``G`` ``u`` ``ide`` ``line`` ``s``.
  Inserting a separator between those gives ``G\\nu\\nide\\nline\\ns``, which no
  rule can match.

Both cases are covered here because a fix for one previously broke the other.
# Oracle: Independent - verifies output via independent text comparison
# Technique: metamorphic_testing
"""

from __future__ import annotations

import pytest

from redactify.formats.pdf_format import (
    _concat_runs,
    _run_offsets,
    _runs_are_contiguous,
    _TextRun,
)

pytestmark = pytest.mark.unit


def kerning_run(text: bytes, array_id: int) -> _TextRun:
    """One fragment inside a ``TJ`` array."""
    return _TextRun(0, 0, text, b"TJ", array_id)


def operand(start: int, end: int, text: bytes, array_id: int) -> _TextRun:
    """One string operand with a real byte range in the stream."""
    return _TextRun(start, end, text, b"Tj", array_id)


class TestKerningFragments:
    """Fragments of one ``TJ`` array are one word and must join seamlessly."""

    @pytest.mark.requirement("PDF-005")
    def test_fragments_of_one_word_join_without_a_separator(self):
        runs = [
            kerning_run(b"G", 100),
            kerning_run(b"u", 100),
            kerning_run(b"ide", 100),
            kerning_run(b"line", 100),
            kerning_run(b"s", 100),
        ]

        text, _ = _concat_runs(runs, b"")

        assert text == "Guidelines"
        assert "guidelines" in text.lower()

    @pytest.mark.requirement("PDF-005")
    def test_a_word_split_for_kerning_is_still_matchable(self):
        # This is the reported failure: the word was present but unfindable.
        runs = [kerning_run(b"G", 100), kerning_run(b"uide", 100), kerning_run(b"lines", 100)]

        text, _ = _concat_runs(runs, b"")

        assert "guidelines" in text.lower()

    @pytest.mark.requirement("PDF-005")
    def test_a_phrase_split_for_kerning_stays_intact(self):
        runs = [
            kerning_run(b"full ", 100),
            kerning_run(b"project ", 100),
            kerning_run(b"proposal", 100),
        ]

        text, _ = _concat_runs(runs, b"")

        assert text == "full project proposal"


class TestSeparateOperands:
    """Operands from different text objects are separate and must not fuse."""

    @pytest.mark.requirement("PDF-005")
    def test_a_value_and_the_following_label_are_separated(self):
        stream = b"(FAKE_SSN_123-45-6789) Tj (Email: x) Tj"
        runs = [operand(0, 12, b"FAKE_SSN_123-45-6789", 10), operand(18, 28, b"Email: x", 50)]

        text, _ = _concat_runs(runs, stream)

        # A boundary after the SSN is what lets \b match and the rule fire.
        assert text == "FAKE_SSN_123-45-6789\nEmail: x"

    @pytest.mark.requirement("PDF-005")
    def test_positioning_operators_mark_a_boundary(self):
        for between in (b") Tj (", b")Tj(", b") Tj 0 -20 Td ("):
            prev_run = operand(0, 12, b"AAAA", 10)
            current = operand(len(between) + 12, len(between) + 16, b"BBBB", 50)
            assert not _runs_are_contiguous(prev_run, current, between)

    @pytest.mark.requirement("PDF-005")
    def test_an_array_boundary_marks_a_boundary(self):
        # Different TJ arrays are different text objects even with no
        # positioning operator written between the operands.
        prev_run = operand(0, 4, b"AAAA", 10)
        current = operand(6, 10, b"BBBB", 50)
        assert not _runs_are_contiguous(prev_run, current, b"4 ")

    @pytest.mark.requirement("PDF-005")
    def test_a_kerning_number_alone_is_not_a_boundary(self):
        # The same array, so the number is letter spacing, not a break.
        prev_run = kerning_run(b"AAAA", 10)
        current = kerning_run(b"BBBB", 10)
        assert _runs_are_contiguous(prev_run, current, b"4 ")


class TestOffsetAgreement:
    """The offsets must line up with the text, or a span blanks the wrong bytes."""

    @pytest.mark.requirement("PDF-005")
    def test_offsets_align_with_the_joined_text(self):
        stream = b"(FAKE_SSN_123-45-6789) Tj (Email: x) Tj"
        runs = [operand(0, 12, b"FAKE_SSN_123-45-6789", 10), operand(18, 28, b"Email: x", 50)]

        text, owners = _concat_runs(runs, stream)
        positions = _run_offsets(runs, stream)

        assert text == "FAKE_SSN_123-45-6789\nEmail: x"
        assert len(positions) == len(text)
        assert len(owners) == len(text)

        # Every non-separator position must resolve to the character it came
        # from in the source run.
        for index, (run_index, offset) in enumerate(positions):
            if run_index == -1:
                continue
            assert runs[run_index].text[offset] == ord(text[index])

    @pytest.mark.requirement("PDF-005")
    def test_offsets_align_when_fragments_are_kerning_split(self):
        runs = [kerning_run(b"G", 100), kerning_run(b"uide", 100), kerning_run(b"lines", 100)]

        text, _ = _concat_runs(runs, b"")
        positions = _run_offsets(runs, b"")

        # No separators, so the two must be the same length.
        assert len(positions) == len(text) == len("Guidelines")
        for index, (run_index, offset) in enumerate(positions):
            assert runs[run_index].text[offset] == ord(text[index])
