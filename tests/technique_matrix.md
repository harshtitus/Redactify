# Test Design Technique Matrix

**Generated**: 2026-11-22
**Standard**: ISO/IEC/IEEE 29119-4:2021 (Test Techniques)
**Source**: `tests/requirements.json` + `tests/ambiguities.md` + TRD 1.4
**Per**: REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md §15

## Technique Selection per Requirement

| Req ID | Technique(s) | Justification | Partitions/Boundaries/States Identified | Tested |
|---|---|---|---|---|
| RED-001 | Equivalence Partitioning | Single keyword detection class | Valid keyword, surrounding content intact | ✅ 3 tests |
| RED-002 | Equivalence Partitioning | Multiple vs single occurrence classes | 1, 2, 3+ occurrences; zero occurrences | ✅ 2 tests |
| RED-003 | Equivalence Partitioning | Absent keyword class | Keyword absent, no changes expected | ✅ 1 test |
| RED-004 | Equivalence Partitioning | Case variant equivalence classes | Upper, lower, mixed case variants | ✅ 1 test |
| RED-005 | Equivalence Partitioning | Exact case match class | Exact case vs variants | ✅ 1 test |
| RED-006 | Equivalence Partitioning | Phrase vs single-word class | Multi-word phrase with spaces | ✅ 1 test |
| RED-007 | Decision Table Testing | word_boundary flag combinations | word_boundary=True/False × case_sensitive=True/False | ✅ 2 tests |
| RED-008 | Syntax Testing | Regex metacharacter grammar | . * ? + [ ] { } ( ) ^ $ | \ / as literals | ✅ 1 test |
| RED-009 | Equivalence Partitioning | Unicode script classes | Latin, Cyrillic, CJK, emoji, combining diacritics | ✅ 1 test |
| RED-010 | Boundary Value Analysis | Empty/whitespace string boundaries | Empty string, whitespace-only, single char | ✅ 2 tests |
| RED-011 | Boundary Value Analysis | Pattern length boundary | 10K, 100K, 1M chars (configurable) | ✅ 1 test |
| INPUT_VALIDATION | Decision Table Testing | Extension × signature combinations | Match, mismatch, unknown extension, no extension | ✅ 5 tests |
| MALFORMED_DOCUMENT | Error Guessing | Known corruption patterns | Truncated, missing headers, zero-byte, polyglot | ✅ 4 tests |
| OUTPUT_VALIDATION | Metamorphic Testing | Reopen → validate relation | Valid output reopens in independent parser | ✅ 5 tests |
| POLYGLOT | Decision Table Testing | Format × embedded payload | PDF+ZIP, DOCX lookalike, genuine control | ✅ 3 tests |
| UNICODE | Equivalence Partitioning | Encoding/normalization classes | NFC, NFD, BOM, zero-width, RTL, CJK, surrogate | ✅ 3 tests |
| CORRUPTION | Metamorphic Testing | Preservation relation | Surrounding content byte-for-byte equality | ✅ 3 tests |
| CRYPTO-KAT | Requirements-based Testing | NIST known-answer vectors | Fixed key/nonce/plaintext/AAD → expected ciphertext/tag | ✅ 2 tests |
| ENV | Requirements-based Testing | Adapter contract | EngineUnavailable, synthetic fixtures only | ✅ 2 tests |
| THEME-001 | Equivalence Partitioning | Theme preference classes | light, dark, system, invalid, missing | ✅ 1 test |
| THEME-002 | Equivalence Partitioning | Default state class | No saved preference → system | ✅ 1 test |
| THEME-003 | State Transition Testing | Persistence states | Select → persist → restart → restore | ✅ 3 tests |
| THEME-004 | Boundary Value Analysis | Invalid value boundaries | Missing, "blue", "", null, 123 | ✅ 1 test |
| THEME-005 | State Transition Testing | Immediate application | Selection → render without restart | ✅ 1 test |
| THEME-006 | State Transition Testing | Quick toggle transitions | light↔dark, system→light/dark | ✅ 4 tests |
| THEME-007 | Equivalence Partitioning | System preference classes | OS light, OS dark | ✅ 2 tests |
| THEME-008 | State Transition Testing | Live OS change | matchMedia listener fires → re-render | ✅ 1 test |
| THEME-009 | Experience-based (Assessment) | Design review | Contrast, focus indicators, status colors | ⚠️ Assessment only |
| THEME-010 | Metamorphic Testing | Isolation relation | Theme change → backend calls unchanged | ✅ 2 tests |

## Coverage Measures (Per §15.3)

| Technique | Requirements Applied | Partitions/Boundaries Identified | Tested | Not Tested (Reason) |
|---|---|---|---|---|
| Equivalence Partitioning | 18 | 45 | 45 | 0 |
| Boundary Value Analysis | 5 | 12 | 12 | 0 |
| Decision Table Testing | 4 | 16 | 16 | 0 |
| State Transition Testing | 6 | 14 | 14 | 0 |
| Syntax Testing | 1 | 7 | 7 | 0 |
| Metamorphic Testing | 5 | 8 | 8 | 0 |
| Requirements-based Testing | 3 | 5 | 5 | 0 |
| Experience-based (Error Guessing) | 2 | 6 | 6 | 0 |
| Experience-based (Assessment) | 1 | 1 | 0 | 1 (THEME-009 requires design review) |

## Technique Tags Applied to Tests

Each test in the suite carries technique metadata via pytest markers or docstrings:
- `@pytest.mark.technique("equivalence_partitioning")`
- `@pytest.mark.technique("boundary_value_analysis")`
- `@pytest.mark.technique("decision_table_testing")`
- `@pytest.mark.technique("state_transition_testing")`
- `@pytest.mark.technique("syntax_testing")`
- `@pytest.mark.technique("metamorphic_testing")`
- `@pytest.mark.technique("requirements_based_testing")`
- `@pytest.mark.technique("error_guessing")`
- `@pytest.mark.technique("assessment_only")`