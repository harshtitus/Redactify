# Redactify Test Suite Generation Specification

**Version:** 1.2
**Status:** Draft for owner approval
**Applies to:** the Redactify repository (Tauri desktop application: Rust backend, React/TypeScript frontend, Python reference engine)

### Revision history

| Version | Change |
|---|---|
| 1.1 | Project-specific baseline (sections 1 to 13): inputs, classification, TDD principles, structure, fixtures, traceability, security-critical testing, generation rules, execution. |
| 1.2 | Aligns the specification with published test-design practice. **New:** 3A (standards and conventions, precedence, paste-ready block), 14 (requirements quality audit before test generation), 15 (test design techniques), 16 (test levels and the test pyramid), 17 (security test design), 18 (stack conventions), 19 (supporting artefacts and golden examples), 20 (test quality gates), 21 (brief template). **Changed, numbering preserved:** 1, 2, 4, 6, 9, 10, 11, 12, 13. Sections 1 to 13 keep their numbers, so existing references (for example to 7.3.3 and 7.3.4) remain valid. Section 7.1 remains a dated snapshot (2026-10-17) and is not refreshed here. |

> The standards named in this document are used as sources of test-design technique and vocabulary. Using them does not make the project, the suite or the application "compliant with" or "certified to" any of them, and no document or report may claim that.

## 1. Goal

Generate and maintain a comprehensive, TDD-oriented verification suite for the implemented Redactify application. The current repository snapshot contains `tests/requirements.json` as the normalized requirement source. The separately named `REDACTIFY_TEST_REQUIREMENTS_FIXED.md` was not present in the supplied repository archive; do not assume it exists. If the canonical requirements file is later supplied, reconcile it explicitly against `tests/requirements.json` and record differences rather than silently replacing either source.

The test suite must:

- Be executable.
- Fail meaningfully against unimplemented or incorrect code.
- Pass only when the implementation genuinely satisfies the requirements.
- Provide traceability from tests back to requirement IDs.
- Be self-contained and reusable as a standing verification tool.
- Derive tests with documented test design techniques (section 15) and record which technique justifies each test.
- Sit at an explicit test level (section 16), keeping the proportions of the test pyramid visible in every report.
- Be generated only from requirements that have passed, or been flagged by, the quality audit in section 14.
- Include negative security tests derived as described in section 17.

### Marker Partition

| Marker | Count | Description |
|---|---|---|
| `unit` | 439 | Unit tests exercising individual components |
| `integration` | 87 | Integration tests exercising end-to-end flows |
| `security` | 63 | Security-focused tests (recovery, crypto, resource limits) |
| `source_review` | 38 | Source code review checks |
| `ZIPBOMB` | 3 | ZIP bomb rejection tests (`test_zz_001`..`test_zz_003`) |

Counted with `pytest --collect-only -m <marker>` on 2027-01-02: 618 Python tests, each with a level marker. Nine tests in `tests/unit/test_rules.py` are marked both `unit` and `security`, so the level rows add up to 627.

---

## 2. Inputs

The agent will receive:

1. The current Redactify repository, including `tests/requirements.json`, `tests/traceability.json`, `tests/ambiguities.md`, `tests/test_assumptions.md`, and existing source/tests.
2. The implementation and status documents, especially `docs/FINAL_IMPLEMENTATION_REPORT.md`, `docs/FORMAT_SUPPORT.md`, `docs/SECURITY_MODEL.md`, `docs/THREAT_MODEL.md`, `docs/RELEASE_CHECKLIST.md`, `docs/DEPENDENCIES.md`, `docs/REDACTIFY_TRD_1_4.md`; see 3A.4 for how its version is recorded).
3. Any separately supplied canonical requirements document. The agent must report if it is absent and must not invent its contents.
4. **Contracts and schemas** that fix exact data shapes: `docs/IPC_SPEC.md` and the typed models (`src-tauri/src/models.rs`, `src/types/`), the preset, custom-rule and settings JSON schemas, and `docs/RECOVERY_FORMAT.md`. Tests assert exact payloads, field names, error codes and versions from these artefacts, never from guesses (section 19).
5. **Decision records**: `docs/IMPLEMENTATION_DECISIONS.md` (the D-n log) and any architecture decision notes. Mocks, error conventions and test boundaries follow the recorded decisions.
6. **One or two golden example tests per stack**, designated by the project owner (section 19.3). The agent matches their folder layout, naming, fixtures and mocking patterns.
7. **Acceptance scenarios** in Given-When-Then form where the PRD or CONOPS provides them (section 18.4).

The agent states, in `assessment_report.md`, which of items 4 to 7 were supplied and which were absent. It does not invent a missing artefact.

---

## 3. Language and Framework

Default:

- Language: Python 3.10+
- Test framework: pytest
- Additional tools:
  - `pytest` markers for categorization (`unit`, `integration`, `security`, `slow`, `manual_review`).
  - Independent libraries for verification (e.g., PDF text extraction, JSON parsing, OCR) where practical.

If the repository already uses a different primary test framework (e.g., Rust `cargo test`, Jest for React), adapt the generated tests to that framework while preserving the structure and principles described here.

---

## 3A. Standards and Conventions

### 3A.1 Normative references

| Reference | Used for | Where applied |
|---|---|---|
| ISO/IEC/IEEE 29119-4:2021, Software testing, Part 4: Test techniques | Test design techniques and coverage measures: equivalence partitioning, boundary value analysis, syntax testing, combinatorial techniques, metamorphic testing, requirements-based testing, structure-based and experience-based techniques | Sections 15 and 20 |
| ISTQB Foundation Level syllabus (use the edition the project names) | Vocabulary (test basis, test condition, test case, test oracle, coverage), test levels and types, traceability | Sections 9, 16 and 20 |
| ISO/IEC/IEEE 29148 (requirements engineering) | Quality criteria for individual requirements; supersedes the older IEEE 830 practice | Section 14 |
| OWASP Application Security Verification Standard 5.0.0 (May 2025) | Verification areas for encoding and sanitisation, validation, file handling, cryptography, configuration and data protection | Section 17 |
| OWASP Thick Client Application Security Verification Standard (TCASVS) | Verification areas specific to desktop applications: architecture and threat modelling, hardening, data storage, code quality, cryptography, network communication | Section 17 |
| Martin Fowler, "The Practical Test Pyramid" and "Given When Then" | Balance of test levels; scenario wording | Sections 16 and 18 |
| pytest documentation; the Rust Book chapter on testing and Cargo's test documentation; Vitest documentation; Testing Library guiding principles | Framework features and idiomatic structure, so the tests avoid deprecated APIs and brittle patterns | Section 18 |

The agent does not need these documents pasted in. It applies the named techniques and states, in `technique_matrix.md` and `security_test_matrix.md`, how each was applied. Where a clause number or a requirement identifier matters, the agent cites it only after opening the official text; it never quotes an identifier from memory.

### 3A.2 Precedence

1. A repository requirement, the project's own rules (`AGENTS.md`) and a recorded owner decision always outrank this section.
2. This section outranks the agent's general preferences.
3. A standard never justifies inventing an interface, a name, a threshold or an error code. If a standard suggests a test that needs a missing detail, the agent records the gap in `ambiguities.md` (section 4).
4. A standard suggests what to test and how to choose cases. It does not define what the application must do.

### 3A.3 Brief block

Add the block in section 21.1 to the generation brief. It is the whole of the standards instruction for a test-generation run.

### 3A.4 Recording the requirement source version

Requirement records (section 4) carry a `source_version` field holding the document and version the requirement came from, for example `TRD 1.3`. Section numbers differ between TRD versions. When a version carries a section migration map, the agent maps old numbers through it and never matches sections by number alone.
## 4. Requirements Interpretation

The agent MUST:

1. Parse `REDACTIFY_TEST_REQUIREMENTS_FIXED.md` to extract all testable requirements.
2. Recognize requirements from:
   - Section headings and IDs (e.g., `RED-001`, `PDF-002`, `REC-005`, `CRY-001`).
   - Normative language: `SHALL`, `MUST`, `SHOULD`, `MAY`.
   - “Expected”, “Verify”, “The test must”, and “must not” statements.
3. For each requirement, create a normalized record containing:
   - Requirement ID
   - Title
   - Source location (section/heading)
   - Normative level
   - Category (functional, security, UI, etc.)
   - Severity (CRITICAL, HIGH, MEDIUM, LOW)
   - Preconditions
   - Inputs
   - Expected behavior
   - Forbidden behavior
   - Verification method
   - Testability classification (EXECUTABLE, EXECUTABLE_WITH_PROJECT_ADAPTER, ASSESSMENT_ONLY, AMBIGUOUS, NOT_TESTABLE)
   - Ambiguities (if any)
   - Assumptions (if any)
   - Source document and version (`source_version`)
   - Quality audit result and defects found (section 14)
   - Test level (section 16)
   - Test design technique or techniques selected (section 15)
   - Standard or verification area for security items (section 17)

Do not silently invent:

- APIs
- Function or class names
- Command names
- Output schemas
- Replacement strings
- Supported formats
- Confidence thresholds
- Cryptographic parameters
- Timeout limits
- Acceptance thresholds
- UI labels
- Project commands

If a required detail is absent, classify the requirement accordingly and record the missing detail in an `ambiguities.md` or `untestable.md` file.

---

## 5. Testability Classification

Classify each requirement as one of:

- **EXECUTABLE** — enough information exists to write a meaningful test.
- **EXECUTABLE_WITH_PROJECT_ADAPTER** — behavior is clear, but APIs/commands must be discovered from the repository.
- **ASSESSMENT_ONLY** — requires source inspection, dependency analysis, or manual review rather than a normal unit test.
- **AMBIGUOUS** — several materially different interpretations are possible.
- **NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT** — necessary implementation or environment support is absent.
- **NOT_APPLICABLE** — requirement does not apply to the current implementation.

Do not force every requirement into a unit test. Generate structured assessment checks and report their evidence separately for ASSESSMENT_ONLY requirements.

---

## 6. TDD Principles

Tests must be written against observable contracts and public interfaces.

Tests must:

- Fail meaningfully against an unimplemented application (e.g., `NotImplementedError`, `ModuleNotFoundError`, or clear assertion failures).
- Contain substantive assertions (not just `assert result is not None`).
- Verify outputs, not merely object existence.
- Verify negative behavior and error conditions.
- Verify preservation of unrelated content.
- Use independent verification for security-critical output where practical.
- Be deterministic and isolated.
- Avoid testing private implementation details unnecessarily.
- Avoid excessive mocking of the code under test.
- Use real integration tests for security-critical paths.
- Use synthetic fake sensitive data only.

Tests must not pass solely because:

- A function returns `None`.
- An output file exists.
- A result object is non-null.
- An exception was swallowed.
- The application returned an unchanged input.
- A visual overlay hides content.
- The application’s own detector says that redaction succeeded.
- The test mocks away the component being verified.

Test structure and style:

- Arrange, act, assert in that order, visibly separated. Acceptance scenarios may use Given, When, Then wording (section 18.4).
- One behaviour per test. A name states the unit, the condition and the expected outcome.
- No loops or conditionals in a test body. Variation comes from parametrised cases with readable identifiers.
- The expected result comes from the requirement or a contract, never from running the code under test (test oracle). Known-answer values, independent parsers and hand-derived expectations are preferred.
- Tests are independent: no order dependence, no shared mutable state, no reliance on a previous test's output.
- A test controls its own time, randomness, environment variables and temporary directory.
- Mock only at a boundary the test does not own (the Tauri bridge, the operating-system theme query, the clock). Do not mock the component being verified.
- Do not assert on implementation details: private functions, CSS class names, internal call counts or log wording.

If the public API cannot be determined, do not guess. Create an interface-gap record and, where useful, create an adapter placeholder that fails with a clear diagnostic.

---

## 7. Test Project Structure

Generate or adapt the following structure (adjusting to the existing project):

```text
tests/
├── conftest.py
├── unit/
│   ├── test_custom_rules.py
│   ├── test_detection.py
│   ├── test_replacement.py
│   └── test_validation.py
├── integration/
│   ├── test_txt.py
│   ├── test_csv.py
│   ├── test_json.py
│   ├── test_pdf.py
│   ├── test_pdf_ocr.py            (OCR of scanned pages and placed images)
│   ├── test_pdf_text_reading.py   (text drawn as pieces, hex strings, font encodings, forms)
│   ├── test_docx.py
│   ├── test_xlsx.py
│   └── test_pptx.py
├── security/
│   ├── test_residual_data.py
│   ├── test_path_traversal.py
│   ├── test_recovery_integrity.py
│   ├── test_crypto_properties.py
│   ├── test_network_isolation.py
│   └── test_resource_limits.py
├── source_review/
│   ├── test_forbidden_patterns.py
│   └── test_tauri_capabilities.py
├── fixtures/
│   ├── text/
│   ├── pdf/
│   ├── office/
│   └── malicious/
└── requirements/
    ├── requirements.json
    └── traceability.json
```

Do not unnecessarily restructure the application merely to match this document.

### 7.1 Implementation status

Current status is in `docs/STATUS.md`. Measure it against the checkout being assessed with `.\tools\verify_all.ps1` and `.\tools\audit_test_coverage.py`; never copy counts into this specification. (The dated snapshot of 2026-10-17 that stood here is in git history.)

### 7.2 Frontend (GUI) status

See 7.1: frontend status is in `docs/STATUS.md` and is measured, not recorded here.

### 7.3 Theme and appearance

The application shall support a user-selectable GUI theme with three
preferences:

| Preference | Meaning |
|---|---|
| `light` | Always render the light theme |
| `dark` | Always render the dark theme |
| `system` | Follow the operating system's light/dark preference |

The default preference shall be `system`.

The selected preference shall persist in the existing application settings and
shall be restored on application startup. A missing or invalid `theme` value
shall be treated as `system`; it shall not prevent the application from
starting.

The theme shall affect only the application interface. It shall not alter
document parsing, rule matching, redaction output, recovery containers,
verification reports, saved files or any backend command result.

The frontend shall expose:

- A theme selector in `SettingsDialog` offering `Light`, `Dark` and
  `Use system setting`.
- A quick light/dark toggle in the main interface, preferably in `Header` or
  `FileToolbar`.
- Immediate visual application of the selected theme, without restarting the
  application.

When the quick toggle is used:

- A light effective theme changes the preference to `dark`.
- A dark effective theme changes the preference to `light`.
- A `system` preference changes to the opposite of the currently effective
  system theme.

The quick toggle must not make it impossible for the user to return to
`system`; the Settings dialog remains the explicit control for that preference.

The effective theme shall be applied through a stable root-level attribute or
class, for example `data-theme="dark"` or `theme-dark`. Application styles must
derive from that root state rather than hard-coding colours in individual
components.

When `system` is selected, the frontend shall use the
`prefers-color-scheme: dark` media query and shall respond to operating-system
theme changes without an application restart. If the system preference cannot
be determined, the application shall fall back to `light`.

#### 7.3.1 Requirement IDs

| Requirement ID | Requirement |
|---|---|
| `THEME-001` | The application shall provide `light`, `dark` and `system` theme preferences |
| `THEME-002` | The default theme preference shall be `system` |
| `THEME-003` | The selected theme preference shall persist across application restarts |
| `THEME-004` | A missing or invalid persisted theme value shall fall back to `system` |
| `THEME-005` | Selecting a theme shall update the rendered interface immediately |
| `THEME-006` | The application shall provide a quick toggle between light and dark themes |
| `THEME-007` | When `system` is selected, the application shall follow the operating system preference |
| `THEME-008` | When `system` is selected, an operating-system preference change shall update the interface without a restart |
| `THEME-009` | Both themes shall preserve readable text, visible controls, focus indicators and status colours |
| `THEME-010` | Changing the theme shall not change document-processing, recovery or verification behaviour |

#### 7.3.2 Testability

| Requirement ID | Classification | Primary verification |
|---|---|---|
| `THEME-001` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest component/store test |
| `THEME-002` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest store test |
| `THEME-003` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest store/service test |
| `THEME-004` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest store/service test |
| `THEME-005` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest component test |
| `THEME-006` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest component test |
| `THEME-007` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest component test with mocked `matchMedia` |
| `THEME-008` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest component test with mocked `matchMedia` listener |
| `THEME-009` | `ASSESSMENT_ONLY` | Design/style review plus targeted rendering assertions |
| `THEME-010` | `EXECUTABLE_WITH_PROJECT_ADAPTER` | Vitest integration test asserting backend calls/results are unchanged |

#### 7.3.3 Frontend test files

Create or extend the following Vitest files:

```text
src/
├── components/
│   ├── SettingsDialog.test.tsx
│   ├── Header.test.tsx
│   └── FileToolbar.test.tsx
├── stores/
│   └── settingsStore.test.ts
├── services/
│   └── settingsService.test.ts
└── theme/
    ├── themeStore.test.ts
    └── themeProvider.test.tsx
```

The exact file names may follow the repository's existing conventions. Do not
restructure the application solely to match these paths.

#### 7.3.4 Required Vitest cases

| Test ID | Requirement | Test |
|---|---|---|
| `FE-THEME-001` | `THEME-001` | The Settings dialog renders all three theme options: `Light`, `Dark` and `Use system setting` |
| `FE-THEME-002` | `THEME-002` | With no persisted theme setting, the effective theme is derived from `system` |
| `FE-THEME-003` | `THEME-003` | Selecting `dark` persists `"theme": "dark"` through the settings service and restores it on a new store instance |
| `FE-THEME-004` | `THEME-003` | Selecting `light` persists `"theme": "light"` and restores it on a new store instance |
| `FE-THEME-005` | `THEME-003` | Selecting `system` persists `"theme": "system"` and restores it on a new store instance |
| `FE-THEME-006` | `THEME-004` | A missing `theme` field resolves to `system` |
| `FE-THEME-007` | `THEME-004` | An invalid `theme` value, such as `"blue"`, resolves to `system` without throwing |
| `FE-THEME-008` | `THEME-005` | Selecting `light` applies the light root attribute/class immediately |
| `FE-THEME-009` | `THEME-005` | Selecting `dark` applies the dark root attribute/class immediately |
| `FE-THEME-010` | `THEME-006` | The quick toggle changes a light effective theme to `dark` |
| `FE-THEME-011` | `THEME-006` | The quick toggle changes a dark effective theme to `light` |
| `FE-THEME-012` | `THEME-006` | With `system` selected and a light system theme, the quick toggle selects `dark` |
| `FE-THEME-013` | `THEME-006` | With `system` selected and a dark system theme, the quick toggle selects `light` |
| `FE-THEME-014` | `THEME-007` | With `system` selected, a light OS preference renders the light theme |
| `FE-THEME-015` | `THEME-007` | With `system` selected, a dark OS preference renders the dark theme |
| `FE-THEME-016` | `THEME-008` | Changing the mocked OS preference while `system` is selected updates the rendered theme without restarting |
| `FE-THEME-017` | `THEME-009` | Both themes render the primary controls, dialogs and status messages with the expected theme tokens |
| `FE-THEME-018` | `THEME-010` | Changing the theme does not invoke document, rule, redaction, recovery or verification commands |
| `FE-THEME-019` | `THEME-010` | A redaction job requested before and after a theme change produces the same backend request payload |
---
## 8. Fixture Requirements

Generate synthetic fixtures that cover:

- Ordinary positive cases.
- Negative cases and false positives.
- Empty inputs.
- Unicode and encoding variations.
- CRLF and LF.
- Multiple occurrences.
- Overlapping and adjacent matches.
- Invalid regular expressions.
- Pathological regular expressions (where safe to test).
- Malformed documents.
- Hidden document structures.
- Metadata.
- Annotations and forms.
- Embedded content.
- Path traversal attempts.
- Malicious filenames.
- Symlink behavior where supported.
- Resource-limit cases.
- Cross-document isolation.

Fixtures must contain fake values such as:

- `TEST_SECRET_ALPHA`
- `FAKE-ACCOUNT-0001`
- `synthetic@example.invalid`

Never use real personal information, passwords, API keys, bank details, or government identifiers.

---

## 9. Traceability

Create:

1. `requirements.json` — normalized extracted requirements.
2. `traceability.json` — requirement-to-test mapping.
3. `ambiguities.md` — unresolved questions and why they matter.
4. `untestable.md` — requirements requiring manual review, unavailable tooling, or missing application support.
5. `test_assumptions.md` — assumptions derived from the repository.
6. `assessment_report.md` — execution results, source review findings, and limitations.
7. `requirements_audit.md` — the result of the quality audit in section 14.
8. `technique_matrix.md` — the techniques chosen per requirement and the partitions, boundaries, states and scenarios derived (section 15).
9. `security_test_matrix.md` — security tests mapped to the verification areas in section 17.

Every major requirement must map to one or more tests or to an explicit assessment item.

Each traceability entry must include:

- Requirement ID
- Test ID or assessment ID
- Test path
- Verification type
- Severity
- Implementation status
- Evidence
- Limitations
- Test level (section 16)
- Test design technique or techniques (section 15)
- Verification area for security tests (section 17)
- Source document and version (section 3A.4)

Flag every requirement with no test or assessment mapping.

Traceability runs in both directions. Every test maps to at least one requirement or assessment item (an orphan test is flagged and justified or removed), and every requirement maps forward to tests. A change of requirement version marks the affected tests for re-review; it does not silently retarget them.

---

## 10. Security-Critical Testing

For redaction and sanitisation, verify actual output contents.

Where applicable, independently verify that sensitive values cannot be:

- Extracted
- Searched
- Copied
- Selected
- Recovered from hidden structures
- Recovered from metadata
- Recovered from annotations
- Recovered from form fields
- Recovered from embedded files
- Recovered from package XML
- Recovered by OCR after image/PDF redaction

A black rectangle or success message is not evidence of true redaction.

For recovery and cryptography, test:

- Wrong password
- Wrong key
- Tampered ciphertext
- Tampered authentication tag
- Tampered salt
- Tampered metadata
- Tampered document hash
- Recovery-package replay
- Cross-document recovery
- Nonce uniqueness
- Salt uniqueness
- Authentication failure
- Plaintext absence
- Key and password non-disclosure

Do not claim AES-256-GCM, secure deletion, formal compliance, or complete sanitisation based only on configuration strings or a round-trip test.

Negative security tests are designed as set out in section 17. In particular, every external input boundary (file import, preset import, settings, IPC command arguments, recovery container) receives malformed, oversized, wrong-type, boundary and hostile inputs, and the expected outcome is a structured error with no partial output and no sensitive value in an error message or log.

---

## 11. Test Generation Rules

Generate tests in the existing project framework.

If pytest is appropriate, use:

- `pathlib`
- `tempfile` or `pytest`’s `tmp_path`
- `pytest` fixtures
- Parametrization
- `subprocess` only when required to test the real executable or CLI
- Independent parsers/extractors for output validation
- Bounded timeouts for potentially hostile inputs
- Controlled environment variables
- Explicit cleanup

Use independent libraries for verification where practical. Do not use the application’s own detector as the only residual-data check.

Every test must have:

- A descriptive test name.
- A requirement ID marker (e.g., via docstring or marker).
- A clear arrange/act/assert structure.
- Meaningful failure messages.
- No real personal data or credentials.
- No writes outside controlled temporary directories.

Use markers such as:

- `unit`
- `integration`
- `security`
- `source_review`
- `slow`
- `requires_ocr`
- `requires_external_tool`
- `manual_review`

Each test also records, in its docstring or a marker, the requirement ID, the test level, and the technique used. Example:

```python
def test_label_of_33_characters_is_rejected():
    """REQ: TRD 13.0.1. Level: unit. Technique: BVA (upper boundary + 1)."""
```

Parametrised boundary and partition tests use readable `ids=` so a failure names the case.

Do not silently skip a test. If an environment dependency is unavailable, mark the test with an explicit reason and include it in the report.


### 11.1 Theme test rules

Theme tests shall assert observable user-facing contracts, not CSS class names
alone.

At minimum, tests shall verify:

- The persisted preference value.
- The effective rendered theme.
- The root attribute or class used to drive styles.
- The visible selected state of the Settings control.
- The effect of the quick toggle.
- System-preference fallback and live-update behaviour.
- Persistence through the existing settings service/command path.
- That theme changes do not trigger document-processing commands.

Tests shall mock `window.matchMedia` rather than assuming a particular host
operating-system theme. A mocked media-query listener must be invoked to verify
live `system` theme changes.

Tests shall not:

- Treat the presence of a CSS file as proof that theming works.
- Assume that `dark` is the default.
- Assume that the quick toggle preserves `system` as the persisted preference.
- Use real operating-system appearance settings in an automated test.
- Claim accessibility compliance from a single contrast calculation without
  reviewing the complete theme palette.

The `FE-THEME-018` and `FE-THEME-019` tests must use the existing faked Tauri
bridge pattern: add `window.__TAURI_INTERNALS__.invoke` to the existing jsdom
window rather than replacing the `window` object.

---

## 12. Execution and Reporting

After generating tests:

1. Run the repository’s existing test command.
2. Run the newly generated tests.
3. Run relevant static analysis and dependency checks already configured.
4. Run security-critical tests separately.
5. Record exact commands and results.
6. Capture failures without changing production code.
7. Determine whether each failure is:
   - Test defect
   - Implementation defect
   - Missing implementation
   - Environment limitation
   - Ambiguous requirement
   - Unsupported feature
8. Generate the final report (`assessment_report.md`).
9. Report the level distribution (section 16), technique coverage (section 15) and the security matrix (section 17), with the commit and environment in which they were produced (section 20).

Do not weaken, delete, skip, or rewrite a test merely because the implementation fails it.

Do not change production code unless the user explicitly authorizes implementation fixes.

---

## 13. Final Output

At the end, provide:

1. Files created or modified.
2. Commands used.
3. Test counts by category.
4. Requirement coverage summary.
5. Unresolved ambiguities.
6. Requirements without executable tests.
7. Critical and high findings.
8. Assumptions made.
9. Recommended next clarifications.
10. Theme coverage summary: number of executable theme tests, assessment items, persisted-preference cases, system-theme cases and isolation cases.
11. Whether the suite is ready to act as a release gate.
12. The requirements audit summary: requirements checked, defects found by type, requirements excluded from executable tests and why (section 14).
13. Technique coverage: partitions identified and tested, boundaries identified and tested, states and transitions covered, metamorphic relations checked (section 15).
14. The test-level distribution and any inversion of the pyramid (section 16).
15. The security matrix: verification areas covered, areas recorded as not applicable with the reason, and areas with no test (section 17).
16. A conformance statement limited to what was done: which techniques and verification areas were used as sources, and an explicit statement that no certification or compliance is claimed.

---

## 14. Requirements Quality Audit

Before writing a test, the agent audits each requirement record. A test written against a vague requirement hides the ambiguity inside an assertion, so the audit comes first. The audit uses the quality characteristics in ISO/IEC/IEEE 29148 for an individual requirement (verify the exact wording against the licensed text): necessary, appropriate, unambiguous, complete, singular, feasible, verifiable, correct and conforming.

### 14.1 Checks

| Check | Question | Typical defect in this project |
|---|---|---|
| Unambiguous | Can two engineers read it and expect different behaviour? | Words such as "reasonable", "sufficient", "where practical", "should" without a stated fallback |
| Verifiable | Is there an observable result and a pass or fail criterion? | A requirement with no threshold, no tolerance or no named output |
| Complete | Are inputs, outputs, error behaviour and limits stated? | A limit named without a value; an error case with no stated outcome |
| Singular | Does it state one thing? | One sentence that combines detection, replacement and verification |
| Consistent | Does it agree with the rest of the baseline? | Two sections that give different defaults, or a cross-reference to a renumbered section |
| Feasible | Can it be tested in the available environment? | A requirement that needs a tool or platform the suite cannot reach |
| Traceable | Does it have a stable ID and a source version? | A requirement with no ID, or a section number that changed between versions |

### 14.2 Examples of defects to look for

- A requirement that says a returned document must be associated with its recovery package "with reasonable confidence" has no pass or fail criterion; classify it AMBIGUOUS and record the missing criterion.
- A requirement that says low OCR confidence "should be highlighted" and thresholds "should be configurable and validated during testing" fixes neither the defaults nor the way validation is judged; record the gap.
- A requirement phrased with SHOULD or MAY has a weaker obligation than SHALL or MUST; the test states which level it verifies.

### 14.3 Output and effect

The agent writes `requirements_audit.md` with one row per requirement: ID, source version, each check as pass, defect or not applicable, the defect text, and the resulting classification (section 5). A defect feeds `ambiguities.md`. A requirement that fails the audit does not receive an executable test whose expected value is an assumption: the assumption is recorded in `test_assumptions.md` and the test is marked accordingly, or the requirement is classified AMBIGUOUS. The agent does not edit the requirement document.

---

## 15. Test Design Techniques

Tests are derived with techniques from ISO/IEC/IEEE 29119-4:2021, not written ad hoc. The agent records the choice in `technique_matrix.md` and tags each test (section 11).

### 15.1 Rule

For every requirement the agent states which technique or techniques apply and why, derives the partitions, boundaries, states, rules or scenarios explicitly in a table, and only then writes tests. For a requirement where a technique does not apply, the agent says so in the table.

### 15.2 Technique selection for this project

| Technique | Use it for | Examples in this project |
|---|---|---|
| Equivalence partitioning | Inputs that fall into classes treated alike | Rule type (literal, phrase, regular expression, preset); replacement mode (fixed, labelled, blank); redaction mode (reversible, irreversible); file format; theme preference (`light`, `dark`, `system`, invalid, missing); a valid label versus each invalid class (empty, too long, forbidden character) |
| Boundary value analysis | Ordered values with limits | Label length 0, 1, 32, 33; tag number 9999 and 10000 (minimum four digits, uncapped); OCR confidence at the band edges (just below, at and just above 0.75 and 0.90); regular-expression and input size limits; the verification bounds (4 MiB per decoded object, 512 objects) at, below and above the limit |
| Decision table testing | Outcomes that depend on a combination of conditions | Replacement mode by redaction mode by format (TRD 38.1.2); overlap resolution by priority, length, specificity, start position and rule ID (TRD 18); numbering comparison by rule case sensitivity and label; reconciliation status by presence, count and exactness of a tag |
| State transition testing | Behaviour that depends on history | Job states (queued, running, cancelling, completed, failed, cancelled); the open, reconcile, decide, restore flow; the theme preference and the quick toggle, including that the toggle does not overwrite `system` unintentionally |
| Syntax testing and classification tree | Inputs defined by a grammar | The tag grammar `[PREFIX-LABEL-NNNN]` and its prefix and label rules; the recovery container header (magic, version, KDF fields, lengths); regular-expression syntax accepted by the rule editor; preset and settings JSON |
| Combinatorial (pairwise) | Many independent parameters | Format by replacement mode by OCR setting by metadata option; pairwise selection with the excluded combinations recorded |
| Metamorphic testing | Behaviour with no simple oracle but known relations | Redacting a document then appending unrelated text leaves the existing redactions unchanged; reordering rules does not change the output; the same input produces the same numbering on two runs; running detection on a redacted output finds no original value; CRLF and LF variants give equivalent redactions |
| Requirements-based and scenario testing | End-to-end behaviour stated by a requirement | Redact, save, verify; reversible round trip; wrong-password and tamper paths; scenarios written in Given-When-Then form |
| Structure-based measurement | Finding code no test reaches | Statement and branch coverage reported as a diagnostic (section 20); never as proof of adequacy |
| Experience-based (error guessing) | Known failure patterns | A tag split across document runs; zero-width and combining characters; NFC and NFD normalisation; right-to-left text; extremely long lines; symlinks; polyglot files; Windows reserved names; locale-dependent number formats |

### 15.3 Coverage measures

For each requirement where equivalence partitioning or boundary value analysis applies, `technique_matrix.md` records the number of partitions or boundaries identified and the number tested, and names each one not tested with the reason. For state transition testing it records the states and transitions covered. These counts are reported in the final output (section 13); they do not gate a release by themselves.

### 15.4 Test data

Boundary and partition values come from the requirement or contract, not from the implementation. Fixtures follow section 8. Pathological inputs are bounded by timeouts and size limits.

---

## 16. Test Levels and the Test Pyramid

### 16.1 Levels

| Level | Scope in this project | Typical home |
|---|---|---|
| Unit (component) | One function, module or component with its collaborators at the boundary faked | Rust `#[cfg(test)]` modules; Python `tests/unit`; Vitest component and store tests |
| Integration | Several real components together: a format adapter with a real file, a command with the service, the frontend with a faked Tauri bridge | Rust `src-tauri/tests`; Python `tests/integration`; Vitest tests with the bridge faked |
| System | The whole pipeline through a real entry point over real documents | The Python CLI and library adapter; Rust examples run through the command path; the release build |
| Acceptance | A user-visible scenario in the requirement's own words | Scenarios from the PRD and CONOPS written as Given-When-Then (section 18.4) |
| End-to-end UI | Click-level behaviour in the packaged application | Listed as not automated where a WebDriver is unavailable (section 7.1.4); never reported as covered |

Test types cut across levels: functional, non-functional (resource limits, performance bounds), security (section 17), regression (re-running tests after a change) and confirmation (re-running a test that failed once the defect is fixed).

### 16.2 The pyramid rule

- Most tests are fast, deterministic unit tests. There are fewer integration tests and fewest system and end-to-end tests.
- Each report states the distribution by level and by language (Python, Rust, Vitest) and flags an inverted pyramid. The report states the numbers; it does not impose a fixed percentage unless the owner sets one.
- Logic that can be tested at unit level is not tested only at system level. A system test checks that the parts work together and covers security-critical output end to end.
- Security-critical redaction and recovery behaviour is verified at integration or system level with real files and an independent reader, in addition to unit tests (sections 6 and 10).

---

## 17. Security Test Design

### 17.1 Applicability

Redactify is an offline desktop application (a Tauri shell with a Rust backend and a webview frontend). It has no login, no session, no network API and no database. The following references apply, and the agent records every area that does not apply as NOT_APPLICABLE with the reason (section 5):

- OWASP ASVS 5.0.0: the chapters on encoding and sanitisation, validation and business logic, web frontend security (for the webview), file handling, cryptography, configuration and data protection. The chapters on authentication, session management, authorisation, tokens, OAuth and API services are recorded as not applicable unless a feature introduces them. Source: https://github.com/OWASP/ASVS
- OWASP Thick Client ASVS (TCASVS): architecture and threat modelling, build and environment hardening, data storage and protection, code quality and exploit mitigation, cryptography, and network communication. Source: https://github.com/owasp/TCASVS. The agent checks the current version and chapter list before citing it.

### 17.2 Mapping

| Project area | Verification area | Negative tests to derive |
|---|---|---|
| Rule, regular expression, preset and settings input | ASVS: encoding and sanitisation, validation; TCASVS: code quality | Invalid and oversized patterns; catastrophic-backtracking candidates (bounded by timeout); a label or prefix containing `]`, a newline, a space or non-ASCII; unknown fields; wrong types; duplicate identifiers |
| File import and output paths | ASVS: file handling | Extension and signature mismatch; polyglots; truncated and malformed documents; archive expansion bombs and entity expansion in package XML; symlinks; path traversal; Windows reserved names and UNC paths; a destination with no file type; output over the source |
| Recovery container and cryptography | ASVS: cryptography; TCASVS: cryptography | Known-answer vectors for AES-256-GCM, Argon2id and SHA-256; wrong password; tampered ciphertext, tag, salt, nonce, header and version; unbounded KDF parameters in a hostile container; authentication before parsing; nonce and salt uniqueness; replay; cross-document recovery |
| Logs, temporary files, settings | ASVS: data protection; TCASVS: data storage and protection | Plaintext absence of original values, passwords and keys in logs, temporary files, settings and error messages; temporary-file cleanup after success, failure and cancellation |
| Webview and document preview | ASVS: web frontend security | A document containing script or hostile markup rendered in the preview does not execute; the content-security policy and the capability set grant no more than required |
| Build and configuration | ASVS: configuration; TCASVS: build and environment hardening | Least-privilege Tauri capabilities; DevTools and shell access absent from the release; forbidden patterns; dependency and source review |
| Network behaviour | TCASVS: network communication | No outbound connection during detection, OCR, redaction, restoration or rehydration; the offline bundle check |
| Restoration and rehydration workflow | ASVS: validation and business logic | Replay of a recovery package; a package for another document; a tag copied from another job; an altered, unknown, missing or extra tag; a decision submitted by the frontend that the backend must reject |

### 17.3 Rules

- A security test names its verification area in a marker or docstring. It cites a requirement-level identifier of ASVS or TCASVS only after the agent has opened the official requirement list; otherwise it cites the chapter and section name.
- Every external input boundary gets at least: malformed, oversized, wrong-type, boundary-value, hostile-content and duplicate or replayed inputs.
- The expected outcome of a negative test is stated explicitly: the structured error code, that no partial output remains, and that no original value appears in the error or any log.
- The suite produces evidence against selected verification areas. It does not claim an ASVS level, a TCASVS level or any certification.
- `security_test_matrix.md` lists, for each verification area, the tests that cover it or the reason it is not applicable or not covered.

---

## 18. Stack Conventions

Follow the project's primary framework for each layer and the official documentation for it. Use current, non-deprecated APIs.

### 18.1 Python (pytest)

- Use fixtures for setup and `tmp_path` for files. Keep fixtures small and explicit; avoid autouse fixtures that hide setup.
- Use `pytest.mark.parametrize` with `ids=` for partitions and boundaries.
- Use `monkeypatch` for environment variables and attributes. Use `pytest.raises(..., match=...)` for expected errors, with a specific match.
- Register every marker in `pytest.ini` (strict markers) and do not skip silently (section 11).

### 18.2 Rust (cargo test)

- Unit tests live next to the code in `#[cfg(test)]` modules; cross-module tests live in `src-tauri/tests`.
- Tests are deterministic and use temporary directories. The project forbids `#[ignore]`: a probe that must not run by default is an example run explicitly, not an ignored test.
- Assert on typed errors and their stable codes, not on message text.

### 18.3 Frontend (Vitest and Testing Library)

- Follow the Testing Library guiding principle: tests resemble how users use the software. Query by role, label and visible text; avoid selecting by class names or internal state.
- Drive the interface with user events; wait with `findBy` or `waitFor` rather than fixed delays.
- Fake the Tauri bridge at the IPC boundary using the project's existing pattern (section 11.1). Mock `window.matchMedia` for theme tests.
- Do not rely on snapshot tests as the only assertion.

### 18.4 Scenarios in Given-When-Then form

Acceptance-level scenarios are written so a reader can follow them without the code. Two examples in this project's own terms:

```gherkin
Scenario: A labelled reversible redaction restores the original text
  Given a text document containing the same synthetic account number twice
  And a reversible job in labelled mode with a recovery password
  When the user redacts the document and then restores it with the correct password
  Then the redacted document contains the same tag at both positions
  And the restored document is identical to the original

Scenario: A wrong password never produces output
  Given a recovery container created with one password
  When the user attempts restoration with a different password
  Then the operation fails with the authentication-failed error
  And no restored file is written
```

### 18.5 Contract tests

The project has no consumer and provider services, so consumer-driven contract tooling does not apply. The equivalent is a set of contract tests against the artefacts in section 19: IPC request and response shapes and error codes, preset, rule and settings schemas, and the recovery container layout. A contract test fails when either side changes without the contract changing.

### 18.6 Anti-patterns

Do not: assert on logs or message wording; share mutable state between tests; depend on test order; use real sleeps; read the real clock or locale; use the code under test to compute the expected value; assert only that something is non-null; mock the thing being verified; or write a test that passes when the feature is deleted.

---

## 19. Supporting Artefacts and Golden Examples

### 19.1 Artefacts the agent uses

| Standard artefact | Redactify equivalent | Use |
|---|---|---|
| API contracts and schemas | `docs/IPC_SPEC.md`; typed models in `src-tauri/src/models.rs` and `src/types/`; command registration in `src-tauri/src/lib.rs` | Exact request and response shapes, error codes and permitted commands |
| Database schemas | There is no database. Equivalents: preset, custom-rule and settings JSON schemas (with `schema_version`); the recovery payload and container layout in `docs/RECOVERY_FORMAT.md` | Field names, types, required and optional fields, limits, versions, and the boundary and validation tests that follow from them |
| Architecture decision records | `docs/IMPLEMENTATION_DECISIONS.md` (D-n rows), `docs/ARCHITECTURE.md`, `docs/SECURITY_MODEL.md`, `docs/THREAT_MODEL.md` | Why a pattern was chosen, what must not be mocked, and which decisions are still open |
| Existing test examples | The golden examples in 19.3 | Layout, naming, fixtures and mocking style |
| User stories and acceptance criteria | PRD requirements and CONOPS scenarios | Given-When-Then acceptance scenarios |

### 19.2 Missing artefacts

If a contract, schema or decision record needed for a test is missing or stale, the agent records it in `ambiguities.md`, writes the test only as far as the artefact supports, and does not invent the shape.

### 19.3 Golden examples

The owner designates one or two existing tests per stack as golden examples, recorded here once chosen. Candidates the owner may confirm: an integration test that drives the real engine and verifies the output with an independent reader (for example `tests/integration/test_pdf_ocr.py`), a Vitest component test, and a Rust test that runs through the service layer. When a golden example and this specification disagree on style, the golden example wins; when they disagree on coverage, this specification wins.

---

## 20. Test Quality Gates

A generated test is accepted only if all of the following hold:

1. It traces to a requirement, contract or assessment item (section 9).
2. It names the technique that justifies it and its level (sections 15 and 16).
3. Its expected value comes from a requirement or contract, not from the implementation.
4. It fails meaningfully when the feature is removed or broken. The agent demonstrates this at least for security-critical tests by running the test against a deliberately broken or absent implementation on a scratch copy and recording the failure.
5. It is deterministic, isolated and bounded in time and resources.
6. It uses synthetic data only and writes only to controlled temporary locations.
7. It does not weaken or replace an existing test.

Further rules:

- **Coverage is a diagnostic.** Statement and branch coverage may be reported. A high figure never substitutes for the technique coverage in section 15.
- **Mutation testing is optional and report-only** until the owner sets a baseline (for example `mutmut` for Python, `cargo-mutants` for Rust, Stryker for TypeScript). Surviving mutants are reported as candidate test gaps.
- **Intermittent failures** are not skipped or retried silently. They are reported with the failure rate and the suspected cause (timing, ordering, environment) and fixed.
- **Evidence is dated.** A count, a pass or a failure is reported with the commit, operating system, language and tool versions (for example the Tesseract and Python versions), and is not carried forward from an earlier run (section 7.1.5.1).
- **Release-gate statement.** The suite is described as a release gate only when sections 9, 14, 15, 16 and 17 deliverables exist, unresolved high-severity ambiguities are recorded, and the independently observed failures are resolved or explained.

---

## 21. Brief Template

### 21.1 Standards and Conventions block

Paste this block into the generation brief:

```markdown
## Standards & Conventions
* Application type: offline desktop app (Tauri; Rust backend, React/TypeScript frontend, Python reference engine). No auth, sessions, network API or database.
* Audit each requirement first (ISO/IEC/IEEE 29148 quality characteristics) and write `requirements_audit.md`. Do not write a test whose expected value is an assumption without recording it.
* Derive tests with ISO/IEC/IEEE 29119-4:2021 techniques: equivalence partitioning, boundary value analysis, decision tables, state transition, syntax testing, pairwise combinations, metamorphic relations, and error guessing. Show the derived partitions, boundaries and states in `technique_matrix.md` before writing code.
* Place each test at an explicit level (unit, integration, system, acceptance) and report the distribution (test pyramid).
* Security: derive negative tests for every external input boundary from OWASP ASVS 5.0.0 areas that apply (encoding and sanitisation, validation, file handling, cryptography, configuration, data protection) and the OWASP Thick Client ASVS. Record non-applicable areas with a reason. Claim no certification.
* Follow pytest, cargo test, Vitest and Testing Library best practices and match the attached golden example tests. Use arrange-act-assert, one behaviour per test, parametrised cases with ids, no logic in test bodies, no order dependence, and fakes only at boundaries.
* Take exact shapes, error codes and limits from the attached contracts and schemas. Take the reasons for design choices from the decision log. If an artefact is missing, record the gap; do not invent it.
```

### 21.2 Per-requirement procedure

For each requirement the agent produces, in order:

1. The audit row (section 14).
2. The technique choice and the derived partitions, boundaries, states or scenarios as a table (section 15).
3. The test list: for each case the level, the input, the expected result and its source.
4. The tests, tagged with requirement ID, level and technique.
5. The traceability entry (section 9).
6. For a security-critical test, the evidence that it fails against a broken implementation (section 20).

---

Remember:

> The authoritative target is the actual output and its recoverability, not the application’s success message.
