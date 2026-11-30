# Test Assumptions

**Generated**: 2026-09-26
**Source**: `tests/requirements.json` (`assumptions` fields), `tests/ambiguities.md`, `tests/untestable.md`, and the module docstrings of the delivered suite.

Spec §9 item 5 requires this document. It collects, in one reviewable place,
every assumption the suite makes that is **not** stated in
`Archive/REDACTIFY_TEST_REQUIREMENTS.md`. Each entry records what is assumed,
where the assumption came from, what breaks if it is wrong, and how to resolve
it.

An assumption is not a defect. It is a gap in the requirements that a test had
to close in order to be writable. The point of this list is that a reviewer can
disagree with any of them deliberately rather than discovering them through a
confusing test failure.

## How to read this document

| Column | Meaning |
|---|---|
| **ID** | Stable identifier for cross-referencing |
| **Assumption** | What the suite takes to be true |
| **Origin** | Where it came from: `requirements.json`, a fixture, or an adapter decision |
| **If wrong** | The observable consequence in the suite |
| **Resolve by** | The clarification or implementation change that would remove the assumption |

---

## A. Functional behaviour assumptions

### A-01 — Exact string matching is supported

- **Assumption**: The engine supports matching a literal substring, not only regex patterns.
- **Origin**: `requirements.json` → `RED-001` assumptions.
- **If wrong**: Every `RED-001`…`RED-011` test fails at the adapter, because rules are submitted as `{"pattern": "...", "is_regex": false}`.
- **Resolve by**: Documenting whether literal matching is a first-class mode or sugar over an escaped regex.

### A-02 — Multiple and absent matches are handled without error

- **Assumption**: A rule that matches several times replaces all of them, and a rule that matches nothing is a no-op rather than an error.
- **Origin**: `requirements.json` → `RED-002`, `RED-003`.
- **If wrong**: `test_red_002_*` and `test_red_003_keyword_not_present` fail; a zero-match error would also break every negative-case fixture.
- **Resolve by**: Confirming that a zero-match rule is not surfaced as a failure.

### A-03 — Case sensitivity is per-rule and configurable

- **Assumption**: Case-sensitive and case-insensitive matching are both supported and selected per rule via a `case_sensitive` flag.
- **Origin**: `requirements.json` → `RED-004`, `RED-005`.
- **If wrong**: The `fixtures/text/case_mixed.txt` fixture and four tests fail; there is no documented default, so the suite cannot fall back.
- **Resolve by**: Documenting the flag name and the default value.

### A-04 — Phrase matching treats a space as a literal character

- **Assumption**: A multi-word pattern matches the exact character sequence, including whitespace, rather than tokenising on word boundaries.
- **Origin**: `requirements.json` → `RED-006`.
- **If wrong**: `test_red_006_phrase_matching` fails on input containing a newline or multiple spaces between the words.
- **Resolve by**: Stating whether whitespace in a phrase is literal or normalised.

### A-05 — Word-boundary matching is configurable

- **Assumption**: A `word_boundary` flag exists and, when set, prevents `cat` from matching inside `category`.
- **Origin**: `requirements.json` → `RED-007`; also `ambiguities.md` § RED-007.
- **If wrong**: `test_red_007_word_boundary` and `test_red_002_only_intended_occurrences` fail.
- **Resolve by**: Documenting the flag name **and its default**. The default is the unresolved half — see B-01.

### A-06 — Literal and regex modes are explicitly selected

- **Assumption**: The caller marks a rule as regex rather than the engine inferring it from the pattern text.
- **Origin**: `requirements.json` → `RED-008`.
- **If wrong**: `fixtures/text/special_chars.txt` (containing `. * ? + [ ] { } ( ) ^ $ | \ /`) is misinterpreted, and `test_red_008_special_characters` fails.
- **Resolve by**: Confirming the mode selector is explicit. Inference would make `a.b` ambiguous.

### A-07 — The implementation is UTF-8 internally

- **Assumption**: Text is decoded to UTF-8 before matching and re-encoded as UTF-8 on output, unless the input declared otherwise.
- **Origin**: `requirements.json` → `RED-009`; `fixtures/text/encoding_latin1.txt` fixture.
- **If wrong**: The latin-1 fixture either fails to decode or is silently mangled into replacement characters.
- **Resolve by**: Documenting the decoding policy for non-UTF-8 input.

### A-08 — Rule configuration arrives externally

- **Assumption**: Rules are supplied by the caller (a job file or API argument), not hard-coded in the engine.
- **Origin**: `requirements.json` → `RED-010`.
- **If wrong**: The adapter's job-file contract is wrong and every rule-driven test fails.
- **Resolve by**: Documenting the rule submission format.

### A-09 — Replacement is length-preserving by default

- **Assumption**: A match of *n* characters is replaced by *n* replacement characters, so byte offsets in the output align with the input.
- **Origin**: `requirements.json` → `CORRUPTION`, `UNICODE`; `test_corruption_output_length_matches_input_for_length_preserving_mode`.
- **If wrong**: `test_unicode_round_trip_preserves_surrounding_content` (which compares the non-target remainder by position) produces false failures, and the length assertion fails.
- **Resolve by**: Documenting the default replacement mode. If it is *not* length-preserving, those two tests need rewriting to compare content rather than offsets.

---

## B. Ambiguity-derived assumptions

These are assumptions the suite had to make *because* a requirement is
ambiguous. Each corresponds to an entry in `ambiguities.md`.

### B-01 — Word boundary defaults to off

- **Assumption**: With no `word_boundary` key present, substring matching applies.
- **Origin**: `ambiguities.md` § RED-007; `requirements.json` → `RED-007` ambiguities.
- **If wrong**: `test_red_002_only_intended_occurrences` passes a rule that omits the flag in some fixtures, so results differ.
- **Resolve by**: Stating the default in the requirements. This is the highest-risk assumption in the suite because it silently changes match counts.

### B-02 — "Extremely long" means 10 000 characters

- **Assumption**: 10 000 characters is a reasonable interpretation of the `RED-011` phrase "very long pattern".
- **Origin**: `ambiguities.md` § RED-011; `fixtures/malicious/resource_limits.json` declares 100 000.
- **If wrong**: The two documents disagree, so the test and the fixture exercise different magnitudes.
- **Resolve by**: Publishing the actual maximum pattern length.

### B-03 — ReDoS protection has a ~2-second budget

- **Assumption**: A pathological regex is either rejected or bounded by a timeout on the order of 2 seconds.
- **Origin**: `ambiguities.md` § RED-REGEX-003; `fixtures/malicious/resource_limits.json` → `regex_backtracking`.
- **If wrong**: The timeout assertion is arbitrary and may pass or fail for reasons unrelated to ReDoS protection.
- **Resolve by**: Documenting the timeout, backtrack limit, or match-count cap.

### B-04 — Format detection uses strict signature matching

- **Assumption**: The leading bytes must match a known magic number; content sniffing that tolerates a mismatch is not required.
- **Origin**: `requirements.json` → `INPUT_VALIDATION` ambiguities.
- **If wrong**: `test_input_validation_rejects_pdf_extension_with_text_content` expects rejection, but a lenient sniffer might legitimately accept.
- **Resolve by**: Stating whether detection is strict or heuristic.

### B-05 — A zero-byte file is malformed, not an empty document

- **Assumption**: Zero-byte input is treated as an error or produces a well-formed empty output, but is never reported as a successful redaction of valid content.
- **Origin**: `requirements.json` → `MALFORMED_DOCUMENT` ambiguities.
- **If wrong**: `test_malformed_document_empty_input_is_not_a_success` may reject a legitimate empty-file case.
- **Resolve by**: Deciding whether an empty document is valid input.

### B-06 — Polyglot trailing payloads must be stripped

- **Assumption**: A PDF with an appended ZIP must not carry that payload into the sanitised output.
- **Origin**: `requirements.json` → `POLYGLOT` ambiguities.
- **If wrong**: `test_polyglot_pdf_with_trailing_zip_payload` is stricter than the requirement intends, which may only require that the payload be *ignored*.
- **Resolve by**: Stating whether embedded non-text payloads must be removed or merely not processed.

### B-07 — Normalisation form is preserved exactly

- **Assumption**: NFC input stays NFC and NFD input stays NFD; the engine does not normalise.
- **Origin**: `requirements.json` → `UNICODE` ambiguities.
- **If wrong**: The NFD fixture's byte comparison fails even though the text is semantically identical.
- **Resolve by**: Stating whether normalisation form must be preserved or only semantic equality.

### B-08 — No non-length-preserving replacement mode is required

- **Assumption**: The suite only needs to verify the length-preserving mode.
- **Origin**: `requirements.json` → `CORRUPTION` ambiguities.
- **If wrong**: Coverage is incomplete for a fixed-string or hash-based replacement mode.
- **Resolve by**: Listing the supported replacement modes.

### B-09 — No specific KDF iteration count is mandated

- **Assumption**: The suite verifies the *structure* of the recovery package (salt, nonce, ciphertext, tag lengths) and the AES-GCM primitive against a NIST vector, but does not assert an iteration count.
- **Origin**: `requirements.json` → `CRYPTO-KAT` ambiguities; `ambiguities.md` § REC-002.
- **If wrong**: A weak iteration count would pass the suite.
- **Resolve by**: Publishing the mandated KDF parameters so a floor can be asserted.

### B-10 — Tauri capability least-privilege is judged against a deny-list

- **Assumption**: `shell:*`, `process:allow-exec`, `http:*`, `websocket:*`, wildcard CORS, world-writable permissions and unbounded `fs` scope are unnecessary for this application; all other grants are reported rather than failed.
- **Origin**: `ambiguities.md` § TAURI_CAPABILITY; `source_review/test_tauri_capabilities.py`.
- **If wrong**: A legitimate need for a deny-listed grant would make the test fail on a correct implementation.
- **Resolve by**: Documenting the required capability matrix per feature.

### B-11 — ZIP-bomb protection has specific limits

- **Assumption**: The declared expectations in `fixtures/malicious/resource_limits.json` (1 000× ratio, 100 000 entries, 512 MB file) are reasonable.
- **Origin**: `ambiguities.md` § ZIPBOMB.
- **If wrong**: Tests assert against limits the implementation never claimed.
- **Resolve by**: Publishing the actual decompression caps.

---

## C. Test-harness assumptions

These are assumptions about the test environment and the adapter, not about the
application's behaviour.

### C-01 — The engine is reachable only through the adapter

- **Assumption**: `RedactionEngine` in `tests/conftest.py` is the sole path from a test to the application.
- **Origin**: `requirements.json` → `ENV`; spec §6 (no mock backend).
- **If wrong**: A test could bypass the adapter and the "no stand-in" guarantee is void.
- **Resolve by**: Nothing — this is enforced by `test_validation_engine_adapter_has_no_mock_backend`.

### C-02 — An unreachable engine is a failure, not a skip

- **Assumption**: With no `REDACTIFY_BIN` or importable module, tests raise `EngineUnavailable` and fail.
- **Origin**: Adapter design decision, spec §6 and §11.
- **If wrong**: The suite would report green while testing nothing — the exact failure mode this suite was built to avoid.
- **Resolve by**: Nothing. This is deliberate.

### C-03 — Independent parsers are available

- **Assumption**: `pypdf`, `python-docx`, `openpyxl`, `python-pptx` and `Pillow` are installed and used for output validation.
- **Origin**: `requirements.json` → `OUTPUT_VALIDATION`; `requirements.txt`.
- **If wrong**: `file_is_well_formed` returns a "no validator" failure and the output-validation tests cannot distinguish a corrupt export from a missing library.
- **Resolve by**: Pinning these in `requirements.txt` and CI.

### C-04 — Failures surface as exceptions or an explicit error field

- **Assumption**: A failing operation either raises or returns `success=False` with a non-empty `error`.
- **Origin**: `requirements.json` → `MALFORMED_DOCUMENT`.
- **If wrong**: A silent failure would be read as success, producing a false sanitisation-success result.
- **Resolve by**: Documenting the error contract.

### C-05 — Fixtures are synthetic and integrity-checked

- **Assumption**: All 96 fixtures contain only synthetic values, are deterministic, and match their recorded SHA-256.
- **Origin**: Spec §8; `tests/fixtures/manifest.json`.
- **If wrong**: A real value in a fixture is a disclosure; a drifted fixture silently changes what a test exercises.
- **Resolve by**: Nothing — enforced by `unit/test_fixtures.py` and `tools/generate_fixtures.py --check`.

### C-06 — Source-review tests read the real tree or fail

- **Assumption**: `source_review` tests resolve the application tree from `--source-root` / `$REDACTIFY_SOURCE_ROOT`, defaulting to the repository root, and raise `SourceUnavailable` when a required subtree is absent.
- **Origin**: `tests/conftest.py`; spec §5.
- **If wrong**: A missing `src-tauri/` would report a vacuous pass on zero files.
- **Resolve by**: Nothing. The 12 current NOT_APPLICABLE results are this working as intended.

### C-07 — A malformed fixture carries its claimed format signature

- **Assumption**: A corrupt PDF still begins with `%PDF-`, so it exercises the malformed-body path rather than the wrong-format path.
- **Origin**: `test_malformed_fixtures_carry_the_signature_of_their_claimed_format`.
- **If wrong**: A malformed-document test would actually be testing input validation, and prove nothing about robustness.
- **Resolve by**: Nothing — enforced by the fixture tests.

---

## D. Assumptions that were tested and rejected

Recorded so they are not re-adopted.

### D-01 — "The mock engines are acceptable scaffolding"

**Rejected.** The original suite subclassed `RedactionEngine` with per-module mock
implementations. Tests passed against the mocks and would have passed with the
application deleted. Replaced by the adapter plus `EngineUnavailable`.

### D-02 — "A round-trip test proves the cryptography"

**Rejected.** Spec §10 and requirement 150 both warn that a round-trip can pass
with an incorrect implementation. Replaced by a pinned NIST AES-256-GCM vector,
independently confirmed to reject a wrong key size and dropped AAD.

### D-03 — "A success flag proves redaction"

**Rejected.** Every security-critical assertion reads the output with an
independent parser. A `success=True` result is never sufficient evidence.

### D-04 — "A missing log file means no leak"

**Rejected.** `check_sensitive_data_in_logs` originally returned `[]` for a
nonexistent file, making log-leak tests pass vacuously. It now raises.

### D-05 — "The fixture corpus can contain real-format sample values"

**Rejected.** An earlier revision embedded a PEM private key block, a
live-format Stripe key, a complete JWT, a real person's name and address, and
real bank routing numbers. All were replaced with mandated synthetic markers.

---

## E. Assumptions still needing a decision

Ranked by risk. These are the entries where a wrong assumption produces a
silently incorrect result rather than a visible failure.

| Rank | ID | Why it matters |
|---|---|---|
| 1 | B-01 | Changes match counts across many tests; no default is documented |
| 2 | A-09 | If replacement is not length-preserving, positional comparison is invalid |
| 3 | B-09 | A weak KDF iteration count would pass unnoticed |
| 4 | B-03 | The 2-second ReDoS budget is invented, not derived |
| 5 | B-02 | Two documents disagree on the "long pattern" magnitude |
| 6 | B-06 | Stricter than the requirement may intend |
| 7 | B-11 | Limits asserted against an undocumented implementation |
| 8 | B-10 | Deny-list could reject a legitimate capability need |
| 9 | B-04 | Strict vs heuristic detection is unspecified |
| 10 | B-05 | Empty-file semantics are unspecified |
| 11 | B-07 | Normalisation policy is unspecified |
| 12 | B-08 | Non-length-preserving modes may be unverified |

---

## Cross-references

| Document | Relationship |
|---|---|
| `tests/requirements.json` | Machine-readable source of the `assumptions` and `ambiguities` fields |
| `tests/ambiguities.md` | The underlying unresolved questions |
| `tests/untestable.md` | Requirements needing manual review or unavailable tooling |
| `tests/assessment_report.md` | Execution results and limitations |
| `REDACTIFY_TEST_SUITE_GENERATION_SPEC.md` §7.1 | Implementation status and remaining gaps |
