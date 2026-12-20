"""Rule matching: literal keywords, regular expressions, rule limits.

Level: unit.  Engine: the real implementation through the ``redaction_engine``
adapter (function-scoped, so no rule state leaks between tests).

DRAFT consolidation of the rule-matching tests, which exist in FOUR copies today:

    unit/custom_keyword/test_red_001 .. test_red_011    (11 files, 17 tests)
    unit/regex/test_red_regex_001 .. test_red_regex_003  (16 files, 16 tests)
    unit/test_custom_keyword_redaction.py                (16 tests, third copy of the RED set)
    unit/test_regex_redaction.py + _fixed.py             (19 + 15 tests, fourth copy of the regex set;
                                                          3 of the 19 were unique and are ported below)

What changed relative to those files, and why (spec section references are to
REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md):

* One parametrised test per partition set, with readable ``ids=`` (6, 11, 18.1)
  instead of one file per case and ``for`` loops inside test bodies (6).
* Expected values are full, hand-derived output strings. The originals mostly
  asserted ``"x" not in output``, which passes if the engine deletes the
  whole document.
* ``test_red_004_case_insensitive.py`` contained a copy of the RED-006 phrase
  test, so case-insensitive literal matching had no test. It has one here.
* The five ReDoS tests asserted ``result.success or result.error is not None``
  (always true) and never measured time. They are replaced by a bounded run in
  a killable worker process.
* No access to private engine state (``engine._rules.clear()``).
* Markers carry ONE ``requirement`` marker whose argument is a list.
  ``pytest_collection_modifyitems`` in conftest reads ``get_closest_marker``
  and takes ``args[0]``, so stacked ``requirement`` markers silently lose all
  but one ID.

Requirement IDs: the legacy IDs (RED-0xx, RED-REGEX-0xx) are kept because
``tests/requirements.json`` still uses them; the TRD 1.4 section is listed
beside each. The mapping needs owner confirmation.
"""

import multiprocessing

import pytest

from redactify.engine import redact
from redactify.matcher import MAX_MATCH_BUDGET_SECONDS

pytestmark = [pytest.mark.unit]

B = "\u2588"  # the length-preserving replacement character (TRD 73, ``char`` mode)


# ---------------------------------------------------------------------------
# Helpers (no loops or branching in any test body; they live here)
# ---------------------------------------------------------------------------


def _rule(pattern, *, rule_id="rule-1", **fields):
    return {
        "id": rule_id,
        "pattern": pattern,
        "case_sensitive": True,
        "is_regex": False,
        **fields,
    }


def _run_rules(engine, tmp_path, text, rules):
    source = tmp_path / "input.txt"
    target = tmp_path / "output.txt"
    source.write_text(text, encoding="utf-8", newline="")
    for rule in rules:
        engine.add_rule(rule)
    result = engine.redact(source, target)
    return result, source, target


# ---------------------------------------------------------------------------
# Literal keywords: RED-001/002/003/005/006/007  (TRD 14, 16)
# Technique: equivalence partitioning + decision table
#            (case_sensitive x word_boundary) + BVA (adjacent matches)
# ---------------------------------------------------------------------------

LITERAL_CASES = [
    pytest.param("The SECRET code is 12345.", "SECRET", True, False,
                 f"The {B * 6} code is 12345.", 1, id="exact_keyword_mid_sentence"),
    pytest.param("SECRET and SECRET and SECRET", "SECRET", True, False,
                 f"{B * 6} and {B * 6} and {B * 6}", 3, id="multiple_occurrences"),
    pytest.param("SECRET SECRET", "SECRET", True, False,
                 f"{B * 6} {B * 6}", 2, id="separated_matches"),
    pytest.param("SECRETSECRET", "SECRET", True, False,
                 B * 12, 2, id="touching_matches_boundary"),
    pytest.param("This document has no sensitive data.", "SECRET", True, False,
                 "This document has no sensitive data.", 0, id="keyword_absent"),
    pytest.param("Secret SECRET secret", "SECRET", True, False,
                 f"Secret {B * 6} secret", 1, id="case_sensitive_exact_case_only"),
    pytest.param("Secret SECRET secret", "SECRET", False, False,
                 f"{B * 6} {B * 6} {B * 6}", 3, id="case_insensitive_all_variants"),
    pytest.param("The secret code is 12345", "secret code", False, False,
                 f"The {B * 11} is 12345", 1, id="phrase_with_space"),
    pytest.param("cat category cat", "cat", True, True,
                 f"{B * 3} category {B * 3}", 2, id="word_boundary_on_skips_substring"),
    pytest.param("SECRET SECRETLY SECRET", "SECRET", True, True,
                 f"{B * 6} SECRETLY {B * 6}", 2, id="word_boundary_on_skips_longer_word"),
    pytest.param("cat category cat", "cat", True, False,
                 f"{B * 3} {B * 3}egory {B * 3}", 3, id="word_boundary_off_matches_substring"),
]


@pytest.mark.requirement(["RED-001", "RED-002", "RED-003", "RED-004", "RED-005", "RED-006", "RED-007", "TRD 14", "TRD 16"])
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.technique("decision_table")
@pytest.mark.parametrize(
    "text, pattern, case_sensitive, word_boundary, expected, count", LITERAL_CASES
)
def test_literal_rule_replaces_each_match_with_one_block_per_character(
    redaction_engine, tmp_path, text, pattern, case_sensitive, word_boundary, expected, count
):
    """REQ: RED-001..007 / TRD 16. Level: unit. Technique: EP + decision table."""
    # Arrange
    rule = _rule(pattern, case_sensitive=case_sensitive, word_boundary=word_boundary)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, text, [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == count
    assert target.read_text(encoding="utf-8") == expected


# RED-008: regex metacharacters in a literal rule must be matched as text.
SPECIAL_CHARACTER_CASES = [
    pytest.param("price: $100.00", "$100.00", f"price: {B * 7}", id="dollar_and_dot"),
    pytest.param("file: test.txt", "test.txt", f"file: {B * 8}", id="dot"),
    pytest.param("pattern: a*b", "a*b", f"pattern: {B * 3}", id="star"),
    pytest.param("regex: [abc]", "[abc]", f"regex: {B * 5}", id="square_brackets"),
    pytest.param("group: (test)", "(test)", f"group: {B * 6}", id="parentheses"),
    pytest.param("alt: a|b", "a|b", f"alt: {B * 3}", id="pipe"),
    pytest.param(r"path: C:\\Users\\", r"C:\\Users\\", f"path: {B * 11}", id="backslashes"),
]


@pytest.mark.requirement(["RED-008", "TRD 16"])
@pytest.mark.technique("syntax_testing")
@pytest.mark.parametrize("text, pattern, expected", SPECIAL_CHARACTER_CASES)
def test_literal_rule_treats_regex_metacharacters_as_plain_text(
    redaction_engine, tmp_path, text, pattern, expected
):
    """REQ: RED-008 / TRD 16. Level: unit. Technique: syntax testing (metacharacter grammar)."""
    # Arrange
    rule = _rule(pattern)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, text, [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == 1
    assert target.read_text(encoding="utf-8") == expected


# RED-009: the pattern's case equals the document's case in every row, so each
# row tests the script, not case folding. (The original used pattern "café"
# against text "Café" and passed only because of the folding decision below.)
UNICODE_CASES = [
    pytest.param("Café résumé naïve", "Café", f"{B * 4} résumé naïve", id="accented_latin"),
    pytest.param("Hello\u2014world\u2026test", "\u2014world\u2026", f"Hello{B * 7}test", id="unicode_punctuation"),
    pytest.param("こんにちは 世界", "こんにちは", f"{B * 5} 世界", id="japanese"),
    pytest.param("Привет мир", "Привет", f"{B * 6} мир", id="cyrillic"),
    pytest.param("Hello \U0001F30D world", "\U0001F30D", f"Hello {B} world", id="emoji_astral_plane"),
    pytest.param("用户: synthetic@example.invalid", "用户", f"{B * 2}: synthetic@example.invalid", id="cjk_before_ascii"),
]


@pytest.mark.requirement(["RED-009", "TRD 16"])
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.parametrize("text, pattern, expected", UNICODE_CASES)
def test_literal_rule_preserves_surrounding_unicode_text(
    redaction_engine, tmp_path, text, pattern, expected
):
    """REQ: RED-009 / TRD 16. Level: unit. Technique: EP (Unicode script classes)."""
    # Arrange
    rule = _rule(pattern)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, text, [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == 1
    assert target.read_text(encoding="utf-8") == expected


@pytest.mark.requirement(["RED-009", "TRD 16"])
@pytest.mark.technique("error_guessing")
def test_nfc_pattern_matches_nfd_document_text(redaction_engine, tmp_path):
    """REQ: RED-009 / TRD 16. Level: unit. Technique: error guessing (NFC vs NFD)."""
    # Arrange: document holds "e" + combining acute; the rule is the composed form
    text = "cafe\u0301 au lait"
    rule = _rule("caf\u00e9")

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, text, [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == 1
    assert "cafe" not in target.read_text(encoding="utf-8")


@pytest.mark.requirement(["RED-009", "TRD 16"])
@pytest.mark.technique("decision_table")
def test_non_ascii_literal_ignores_case_sensitive_flag_by_design(redaction_engine, tmp_path):
    """REQ: RED-009 / TRD 16. Level: unit. Technique: decision table.

    CHARACTERISATION, not a requirement. matcher.py (_needs_unicode_case_folding)
    deliberately makes a non-ASCII literal case-insensitive even when the rule
    says ``case_sensitive=True``, while ASCII literals honour the flag exactly
    (see ``case_sensitive_exact_case_only`` above). That silently overrides an
    explicit user setting. Owner decision needed: keep, or honour the flag. If
    the flag is to be honoured, this test is the one to invert.
    """
    # Arrange
    rule = _rule("café", case_sensitive=True)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, "Café", [rule])

    # Assert
    assert result.replacement_count == 1
    assert target.read_text(encoding="utf-8") == B * 4


# ---------------------------------------------------------------------------
# Empty, whitespace and very long rules: RED-010 / RED-011  (TRD 13, 19)
# Technique: boundary value analysis
# ---------------------------------------------------------------------------


@pytest.mark.requirement(["RED-010", "TRD 13"])
@pytest.mark.technique("boundary_value_analysis")
@pytest.mark.parametrize("pattern", ["", " "], ids=["empty_string", "single_space"])
def test_empty_or_blank_literal_rule_is_ignored_and_input_is_preserved(
    redaction_engine, tmp_path, pattern
):
    """REQ: RED-010 / TRD 13. Level: unit. Technique: BVA (empty and blank pattern).

    The originals asserted only ``result.success`` for the blank case ("may or
    may not match"), which cannot fail. matcher.py documents the behaviour as
    "silently skipped", so the oracle here is: zero replacements, text intact.
    """
    # Arrange
    rule = _rule(pattern)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, "Some content", [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == 0
    assert target.read_text(encoding="utf-8") == "Some content"


@pytest.mark.requirement(["RED-011", "TRD 19"])
@pytest.mark.technique("boundary_value_analysis")
def test_ten_thousand_character_literal_rule_is_matched_exactly(redaction_engine, tmp_path):
    """REQ: RED-011 / TRD 19. Level: unit. Technique: BVA (very long literal)."""
    # Arrange
    long_literal = "A" * 10_000
    rule = _rule(long_literal)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, f"Start {long_literal} End", [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == 1
    assert target.read_text(encoding="utf-8") == f"Start {B * 10_000} End"


@pytest.mark.requirement(["RED-011", "TRD 19"])
@pytest.mark.technique("boundary_value_analysis")
@pytest.mark.parametrize(
    "length, accepted",
    [pytest.param(4096, True, id="at_limit_4096"), pytest.param(4097, False, id="limit_plus_one_4097")],
)
def test_regex_pattern_length_limit_is_enforced_at_the_boundary(
    redaction_engine, tmp_path, length, accepted
):
    """REQ: TRD 19 (practical pattern size limits). Level: unit. Technique: BVA (upper boundary, +1).

    The 4096 figure is matcher.MAX_PATTERN_LENGTH, which is not stated in the
    TRD. Confirm it with the owner and record it in the TRD (ambiguity).
    """
    # Arrange
    rule = _rule("a" * length, is_regex=True)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, "x" + "a" * length, [rule])

    # Assert
    assert result.success is accepted
    assert target.exists() is accepted


# ---------------------------------------------------------------------------
# Regular expressions: valid (RED-REGEX-001)  TRD 16
# ---------------------------------------------------------------------------

VALID_REGEX_CASES = [
    pytest.param("SSN: 123-45-6789 and 987-65-4321", r"\d{3}-\d{2}-\d{4}", True,
                 f"SSN: {B * 11} and {B * 11}", 2, id="ssn_shape"),
    pytest.param("Card: 5555 5555 5555 5555 ref 1234", r"\b\d{4}[- ]?\d{4}[- ]?\d{4}[- ]?\d{4}\b", True,
                 f"Card: {B * 19} ref 1234", 1, id="card_number_with_spaces"),
    pytest.param("Contact: a.b@example.invalid or c@example.invalid", r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", False,
                 f"Contact: {B * 19} or {B * 17}", 2, id="email_shape"),
    pytest.param("Server 192.168.1.1 and 10.0.0.1", r"\b(?:\d{1,3}\.){3}\d{1,3}\b", True,
                 f"Server {B * 11} and {B * 8}", 2, id="ipv4_shape"),
    pytest.param("Phone: (555) 123-4567 and 555-123-4567", r"\(?\d{3}\)?[-.\s]?\d{3}[-.\s]?\d{4}", True,
                 f"Phone: {B * 14} and {B * 12}", 2, id="phone_with_optional_groups"),
    pytest.param("API_KEY: abc123 and API_KEY: ABC123 and Api_Key: AbC123", r"api_key:\s*[a-z0-9]+", False,
                 f"{B * 15} and {B * 15} and {B * 15}", 3, id="case_insensitive_flag"),
    pytest.param("API_KEY: a and api_key: b", r"API_KEY:\s*[a-z]", True,
                 f"{B * 10} and api_key: b", 1, id="case_sensitive_flag_skips_other_case"),
    pytest.param("Line 1: SECRET\nLine 2: secret\nLine 3: Secret", r"^.*secret.*$", False,
                 f"{B * 14}\n{B * 14}\n{B * 14}", 3, id="multiline_anchors_one_match_per_line"),
    pytest.param("用户: 张三, Email: synthetic@example.invalid", r"用户:\s*[\u4e00-\u9fff]+", True,
                 f"{B * 6}, Email: synthetic@example.invalid", 1, id="cjk_character_class"),
]


@pytest.mark.requirement(["RED-REGEX-001", "TRD 16"])
@pytest.mark.technique("equivalence_partitioning")
@pytest.mark.parametrize("text, pattern, case_sensitive, expected, count", VALID_REGEX_CASES)
def test_valid_regex_rule_replaces_exactly_the_matched_text(
    redaction_engine, tmp_path, text, pattern, case_sensitive, expected, count
):
    """REQ: RED-REGEX-001 / TRD 16. Level: unit. Technique: EP (valid pattern classes)."""
    # Arrange
    rule = _rule(pattern, is_regex=True, case_sensitive=case_sensitive)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, text, [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == count
    assert target.read_text(encoding="utf-8") == expected


@pytest.mark.slow
@pytest.mark.requirement(["RED-REGEX-003", "TRD 19"])
@pytest.mark.technique("boundary_value_analysis")
def test_single_match_spanning_a_very_large_input_is_replaced_completely(
    redaction_engine, tmp_path, test_settings
):
    """REQ: RED-REGEX-003 / TRD 19. Level: unit. Technique: BVA (input size).

    Ported from unit/test_regex_redaction.py. Expected output is derived from
    the input size, not read back from the engine.
    """
    # Arrange
    size = test_settings.fixtures.huge_input_chars
    rule = _rule("x+", is_regex=True)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, "x" * size, [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == 1
    assert target.read_text(encoding="utf-8") == B * size


# ---------------------------------------------------------------------------
# Regular expressions: invalid (RED-REGEX-002)  TRD 19
# ---------------------------------------------------------------------------


@pytest.mark.requirement(["RED-REGEX-002", "TRD 19"])
@pytest.mark.technique("syntax_testing")
@pytest.mark.parametrize(
    "pattern",
    [
        pytest.param("*abc", id="quantifier_with_nothing_to_repeat"),
        pytest.param("[abc", id="unclosed_bracket"),
        pytest.param("(abc", id="unclosed_parenthesis"),
        pytest.param(r"\z", id="bad_escape"),
        pytest.param("", id="empty_regex"),
    ],
)
def test_invalid_regex_rule_fails_with_an_error_and_writes_no_output(
    redaction_engine, tmp_path, pattern
):
    """REQ: RED-REGEX-002 / TRD 19. Level: unit. Technique: syntax testing (regex grammar).

    Spec 17.3: a negative test states the expected outcome explicitly, including
    that no partial output remains and the source is untouched. The originals
    also had a dead ``output_content = ...`` line with no assertion after it.
    """
    # Arrange
    rule = _rule(pattern, is_regex=True)

    # Act
    result, source, target = _run_rules(redaction_engine, tmp_path, "Test (abc [abc content", [rule])

    # Assert
    assert result.success is False
    assert result.error
    assert not target.exists()
    assert source.read_text(encoding="utf-8") == "Test (abc [abc content"


# ---------------------------------------------------------------------------
# Regular expressions: resource exhaustion (RED-REGEX-003)  TRD 19
# "Prevent unbounded execution."
# Technique: error guessing (known pathological shapes) + time boundary
#
# The engine runs in a worker process that is killed at the ceiling, because
# Python's ``re`` cannot be interrupted and a hang would take the whole suite
# with it. Importing ``redact`` directly bypasses the adapter on purpose: the
# adapter has no way to terminate a stuck call.
# ---------------------------------------------------------------------------

def _redact_within(source, target, rule, ceiling):
    """Run ``redact`` in a warm worker; return its result dict, or None on timeout."""
    context = multiprocessing.get_context("spawn")
    pool = context.Pool(1)
    try:
        warm_source = source.parent / "warm_input.txt"
        warm_source.write_text("warm-up", encoding="utf-8")
        pool.apply(
            redact,
            (warm_source, source.parent / "warm_output.txt",
             {"rules": [_rule("zzz")], "replacement_mode": "char"}),
        )
        pending = pool.apply_async(
            redact, (source, target, {"rules": [rule], "replacement_mode": "char"})
        )
        try:
            return pending.get(timeout=ceiling)
        except multiprocessing.TimeoutError:
            return None
    finally:
        pool.terminate()
        pool.join()


REDOS_CASES = [
    pytest.param("a" * 40 + "!", "(a+)+", id="nested_plus_matches_whole_input"),
    pytest.param("a" * 100 + "@", r"^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$", id="anchored_email_no_match"),
    pytest.param("a" * 600 + "!", "(a+)+b", id="nested_plus_then_b_long_input"),
    pytest.param("a" * 30 + "!", "(a+)+b", id="nested_plus_then_b_short_input"),
    pytest.param("a" * 30 + "!", "(a|a?)+b", id="empty_branch_alternation_short_input"),
    pytest.param("a" * 30 + "!", "(a*)*b", id="star_star_then_b_short_input"),
    pytest.param("a" * 30 + "!", "(.*a){12}x", id="repeated_dot_star_group_short_input"),
]


@pytest.mark.slow
@pytest.mark.security
@pytest.mark.requirement(["RED-REGEX-003", "TRD 19"])
@pytest.mark.technique("error_guessing")
@pytest.mark.technique("boundary_value_analysis")
@pytest.mark.parametrize("text, pattern", REDOS_CASES)
def test_pathological_regex_returns_within_the_time_ceiling(
    tmp_path, test_settings, text, pattern
):
    """REQ: RED-REGEX-003 / TRD 19. Level: unit. Technique: error guessing + BVA (time ceiling).

    Verification area: ASVS validation (resource exhaustion). The outcome may be
    a rejection or a completed run; what is not allowed is not returning, or
    modifying the source. The four ``short_input`` cases hung the engine before
    matcher.py ran regex rules under a timeout (see git history / report).
    """
    # Arrange
    source = tmp_path / "input.txt"
    target = tmp_path / "output.txt"
    source.write_text(text, encoding="utf-8", newline="")
    ceiling = test_settings.performance.redos_max_seconds

    # Act
    outcome = _redact_within(source, target, _rule(pattern, is_regex=True), ceiling)

    # Assert
    assert outcome is not None, f"redact() did not return within {ceiling}s for {pattern!r}"
    assert source.read_text(encoding="utf-8") == text


# A pattern that is genuinely exponential even for the ``regex`` module: it has
# no required literal to fail fast on, so only the timeout can stop it. The
# TRD gives no budget figure; matcher.MAX_MATCH_BUDGET_SECONDS is the engine's,
# and the ceiling here is that budget plus a fixed margin for process start-up.
FAIL_CLOSED_CASES = [
    pytest.param("a" * 40 + "!", "^(a|aa)+$", id="anchored_alternation_overlap"),
    pytest.param("a" * 40 + "!", "(a|a)+$", id="duplicate_alternation"),
]


@pytest.mark.slow
@pytest.mark.security
@pytest.mark.requirement(["RED-REGEX-003", "TRD 19"])
@pytest.mark.technique("error_guessing")
@pytest.mark.parametrize("text, pattern", FAIL_CLOSED_CASES)
def test_regex_that_exceeds_the_budget_fails_the_job_closed(tmp_path, text, pattern):
    """REQ: RED-REGEX-003 / TRD 19. Level: unit. Technique: error guessing (exponential shapes).

    A rule that cannot finish must stop the job, not be skipped: a skipped rule
    leaves the value it was written to remove in the document. Expected outcome
    is a failure result, no output file, source untouched.
    """
    # Arrange
    source = tmp_path / "input.txt"
    target = tmp_path / "output.txt"
    source.write_text(text, encoding="utf-8", newline="")
    ceiling = MAX_MATCH_BUDGET_SECONDS + 3.0

    # Act
    outcome = _redact_within(source, target, _rule(pattern, is_regex=True), ceiling)

    # Assert
    assert outcome is not None, f"redact() did not return within {ceiling}s for {pattern!r}"
    assert outcome["success"] is False
    assert not target.exists()
    assert source.read_text(encoding="utf-8") == text


@pytest.mark.requirement(["RED-REGEX-003", "TRD 19"])
@pytest.mark.technique("boundary_value_analysis")
def test_pattern_shape_flagged_as_backtracking_is_still_applied_to_long_input(
    redaction_engine, tmp_path
):
    """REQ: RED-REGEX-003 / TRD 19. Level: unit. Technique: BVA (old 512-character cutoff).

    Regression for a silent leak: the engine used to skip any rule whose shape
    looked catastrophic once the text passed 512 characters, with no warning,
    so ``(a+)+`` redacted nothing in a long document.
    """
    # Arrange
    text = "a" * 600
    rule = _rule("(a+)+", is_regex=True)

    # Act
    result, _, target = _run_rules(redaction_engine, tmp_path, text, [rule])

    # Assert
    assert result.success, result.error
    assert result.replacement_count == 1
    assert target.read_text(encoding="utf-8") == B * 600
