"""
Consolidated unit tests for UNICODE (req 143)

Requirement: UNICODE — Encoding handling must not corrupt content.
Test UTF-8, accented characters, Unicode punctuation, non-ASCII text.

Source: REDACTIFY_TEST_REQUIREMENTS.json
Test Design Technique: Equivalence Partitioning (Unicode script classes)
Test Level: Unit
Audit Finding: DEFECT - NFC/NFD preservation policy ambiguous (ambiguities.md §UNICODE)
"""
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

import pytest

pytestmark = [pytest.mark.unit, pytest.mark.requirement("UNICODE"), pytest.mark.critical]


@pytest.mark.parametrize(
"sample_key",
["bom_utf8", "nfc", "nfd", "zero_width", "rtl", "cjk", "surrogate_pair", "combining"],
)

def test_unicode_round_trip_preserves_surrounding_content(validation_engine, unicode_content_samples, sample_key, tmp_path):
    """
    UNICODE (req 143) - Sensitive matching and output integrity must hold for non-ASCII content.

    Technique: Equivalence Partitioning - Unicode script classes
    Oracle: Independent text comparison + UTF-8 validity check
    Audit Note: Normalization form preservation policy ambiguous per ambiguities.md §UNICODE
    """
    content = unicode_content_samples[sample_key]
    input_file = tmp_path / f"unicode_{sample_key}.txt"
    input_file.write_text(content, encoding="utf-8")
    output = tmp_path / f"unicode_{sample_key}_out.txt"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(input_file, output)

    assert result.success, f"Redaction failed for {sample_key}: {result.error}"
    output_content = output.read_text(encoding="utf-8")

    assert "TEST_SECRET_ALPHA" not in output_content, f"{sample_key}: sensitive value survived redaction"
    assert "\ufffd" not in output_content, f"{sample_key}: output contains U+FFFD, indicating encoding corruption"

    expected = content.replace("TEST_SECRET_ALPHA", "")
    actual = output_content.replace("\u2588" * len("TEST_SECRET_ALPHA"), "")
    assert actual == expected, (
    f"{sample_key}: surrounding content was modified.\n"
    f" expected: {expected!r}\n"
    f" actual: {actual!r}"
    )


def test_unicode_output_reencodes_to_original_encoding(validation_engine, temp_dir):
    """
    UNICODE (req 143) - A UTF-8 input must produce a UTF-8 output.
    """
    content = "Caf\u00e9 TEST_SECRET_ALPHA \u4e2d\u6587\n"
    input_file = temp_dir / "encoding_input.txt"
    input_file.write_text(content, encoding="utf-8")
    output = temp_dir / "encoding_output.txt"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(input_file, output)

    assert result.success, f"Redaction failed: {result.error}"
    raw = output.read_bytes()
    decoded = raw.decode("utf-8")
    assert "Caf\u00e9" in decoded, "Accented character was lost"
    assert "\u4e2d\u6587" in decoded, "CJK characters were lost"


def test_unicode_no_bom_injected_when_absent_from_input(validation_engine, temp_dir):
    """
    UNICODE (req 143) - A UTF-8 BOM must not be injected into output when the input had none.
    """
    input_file = temp_dir / "nobom_input.txt"
    input_file.write_text("plain TEST_SECRET_ALPHA text\n", encoding="utf-8")
    assert not input_file.read_bytes().startswith(b"\xef\xbb\xbf")
    output = temp_dir / "nobom_output.txt"
    validation_engine.add_rule({"id": "secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})

    result = validation_engine.redact(input_file, output)

    assert result.success, f"Redaction failed: {result.error}"
    assert not output.read_bytes().startswith(b"\xef\xbb\xbf"), "A UTF-8 BOM was injected into the output"