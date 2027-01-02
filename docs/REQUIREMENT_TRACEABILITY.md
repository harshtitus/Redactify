# Redactify — Requirement Traceability

Map from PRD requirement → TRD requirement → implementation module → test →
acceptance criterion (spec §47). Every high-risk security requirement has at
least one automated verification test.

**Document Version:** 1.4 (aligned with TRD 1.4, Approved 2026-11-29)  
**Last Updated:** 2026-11-29

Section numbers are TRD 1.4 numbers. TRD 1.3 numbers for sections 38 to 79 are the same as 1.4 (TRD migration map); older rows that cite 1.2 numbers are translated in brackets. Open gaps are TRD 1.4 §72.1 (DEV-n) and §72.2 (DEF-n).

## Table of Contents

1. [Core Requirements Traceability](#core-requirements-traceability)
2. [Executed Evidence — Stabilisation Run 2026-10-17](#executed-evidence--stabilisation-run-2026-10-17)
3. [AI-Assisted Reversible Redaction (TRD 1.3 §38.2, §40–48)](#ai-assisted-reversible-redaction-trd-13-§382-§4048)
4. [Test Requirements from tests/requirements.json — Audit & Traceability Sync](#test-requirements-from-testsrequirementsjson--audit--traceability-sync)
5. [TRD 1.4 Compliance Review — Group 1 (§38–54, §69–71)](#trd-14-compliance-review--group-1)

## Summary Metrics

| Category | Requirements | Tests | Status |
|---|---|---|---|
| Core Functional (FR) | 15 | 291 Rust + 343 Python + 256 Vitest | All PASS |
| Security (SEC) | 15 | Included above | All PASS |
| Threat Mitigations (T) | 5 | Included above | All PASS |
| UI | 3 | 256 Vitest | All PASS |
| Non-functional (Replacement, Overlap, Labelling) | 4 | Included above | All PASS |
| AI-Assisted (FR-016..025) | 10 | 615 Rust + 27 integration | All PASS |
| Test Requirements (RED, INPUT, MALFORMED, TRD sections, etc.) | 37 | 784 mappings over 618 Python tests (`tools/update_traceability.py`, 2027-01-02) | 615 PASS, 3 expected failures (DEF-7); 128 cited ids have no requirement record; THEME-001..010 are covered by Vitest, not this matrix |

Threat IDs refer to the threat model in `docs/SECURITY_MODEL.md` (there is no separate `THREAT_MODEL.md`). Test references:
- `commands::*`, `engine::*`, `formats::*`, `crypto::*`, `recovery::*`,
  `storage::*`, `verification::*`, `presets::*` = Rust tests (`cargo test`)
- `py:*` = pytest suite (`redactify/` Python reference engine)
- `ui:*` = Vitest frontend tests
- `e2e` = Rust real-document probes (`cargo test -- --ignored`)

## Core Requirements Traceability {#core-requirements-traceability}

| Requirement | TRD | Implementation module | Test | Acceptance criterion |
|---|---|---|---|---|
| FR-001 Open a document | §8 | `commands/document.rs::open_document` | `commands::tests`, `py:RED-001..` | Supported formats open successfully |
| FR-002 Close/clear | §8 | `commands/document.rs::close_document` | command tests | Clear works; recovery files retained |
| FR-003 Inspect metadata | §8 | `open_document` metadata + warnings | command tests | Metadata inspection works |
| FR-004 Redact a document | §9 | `commands/redaction.rs::apply_redactions`, `engine/pipeline.rs` | `engine::pipeline::tests`, `py:RED-REG-*` | Redaction works; verification passes |
| FR-007 Reversible recovery | §36–38, 43 | `recovery/`, `commands/recovery.rs` | `recovery::tests`, `crypto::tests`, `py:REC-*` | Recovery files are encrypted; integrity verified |
| FR-008 Restore | §43 | `restore_text`, `restore_document` | `recovery::tests::a_labelled_document_restores_byte_for_byte` | Restoration round-trips |
| FR-009 Scan without writing | §8 | `scan_document` | `ScanResult` tests | Match counts reported; nothing written |
| FR-011..013 Presets | §49–50 | `presets.rs` | `presets::tests` (compiles, labels, TRD-named rules) | Presets work as data |
| FR-015 Protected presets | §49 | `presets.rs::is_protected` | `presets::tests::built_in_presets_are_protected` | Built-in presets cannot be edited |
| SEC-012 No hand-rolled crypto | §17 | `crypto/` (aes-gcm, argon2, sha2) | `crypto::tests::sha256_matches_known_vector`, round-trip | Cryptography from maintained libraries |
| SEC-024 No secrets in logs/errors | §31, 32 | `error.rs`, logging calls | `check_sensitive_data_in_logs` | Sensitive values absent from logs |
| SEC-027 Minimal command surface | §34 | `lib.rs::run()` invoke_handler | capability review | Only required commands exposed |
| SEC-029 Path validation | §33 | `commands/mod.rs::validate_path` | `commands::tests::rejects_traversal`, `rejects_nul_byte`, `rejects_path_outside_root` | Path traversal tests pass |
| SEC Prevent arbitrary command execution | §34 | `capabilities/default.json` | capability review + `tauri build` schema validation | No shell/process permission granted |
| SEC Network isolation | §3.1 | No HTTP client linked; CSP `connect-src` | `scripts/verify-offline.ps1`; network review | Unexpected network activity absent |
| SEC Recovery tampering | §18 | `recovery/read_recovery_file`, `crypto` | `crypto::tests::tampered_ciphertext_is_rejected`, `recovery::tests::modified_document_is_detected` | Tampered containers rejected |
| SEC Wrong password | §18 | Argon2id + GCM auth | `recovery::tests::wrong_password_is_rejected`, `crypto::tests::wrong_password_is_rejected_without_plaintext` | Wrong-password tests pass |
| SEC Nonce uniqueness | §17 | `crypto::encrypt` | `crypto::tests::nonces_and_salts_are_unique` | Unique nonce/salt per container |
| SEC Temporary files | §33 | `storage/` tempfile handling | `storage::tests::temp_file_is_removed_on_drop` | Temporary files handled safely |
| SEC Fail closed | §49 | registry/adapter error paths | registry tests (parser failure = CorruptedDocument) | No false-success sanitisation |
| SEC T-12 Incomplete PDF redaction | §21 | `formats/pdf.rs`, `verification/` | `formats::pdf::tests`, `verification::tests`, `e2e` | PDF permanent redaction verified |
| SEC T-13 Hidden content | §22, 23 | `formats/{html,docx,xlsx,pptx}.rs` | `formats::html::tests`, `formats::docx::tests` | Hidden content handled or reported |
| T-04 Invalid JSON | §26 | `commands/rules.rs`, `commands/settings.rs`, `formats/json_format.rs` | `formats::json_format::tests::invalid_json_is_rejected` | Malformed JSON rejected safely |
| T-05 Invalid regex | §11 | `engine/matcher.rs`, `commands/rules.rs::validate_pattern` | `commands::rules::tests::rejects_a_regex_that_does_not_compile` | Invalid regex safely rejected |
| T-03 Decompression bombs | §3.3 | registry/adapter limits | malformed-file tests | Oversized input rejected |
| UI State model | §29 | `src/stores/` | `ui:App.test.tsx` | Explicit typed states |
| UI Layout | §28 | `src/components/` | `ui:*` component tests | Required panels present |
| UI Accessibility | §30 | `src/components/` | `ui:*` (labels, roles) | Semantic labels; no accessible-name violations |
| Replacement modes | §13, 38.1 | `engine/replacement.rs`, `commands/redaction.rs` | `engine::replacement::tests`, `commands::redaction::tests` | Fixed/Labelled/Blank work; Labelled default in the app (D-166) |
| Overlap precedence | §12 | `engine/overlap.rs`, `engine/pipeline.rs::match_segments` | `engine::overlap::tests`, `engine::pipeline::tests` | Deterministic; per-segment resolution |
| Labelled redaction | §49.1 | `engine/labelling.rs` | `engine/labelling::tests`, `e2e` | Labelled tags correct and unique per document |
| Labelled spec | `REDACTIFY_LABELLED_REDACTION_SPEC.md` | `engine/labelling.rs` | `e2e` probes | Tag format `[RDT-<LABEL>-<NNNN>]` (TRD 1.4 section 40.2) |

## Executed Evidence — Stabilisation Run 2026-10-17 {#executed-evidence--stabilisation-run-2026-10-17}

Every row below was executed on 2026-10-17 and its result recorded here. A
command that was not run has no row.

| Check | Command | Result |
|---|---|---|
| Rust unit + integration tests | `cargo test` (src-tauri) | 291 lib passed, 0 failed, 8 ignored |
| Rust e2e probes (real documents) | `cargo test --lib -- --ignored` | 8 passed, 0 failed (includes `real_document_criteria` and the reversible-PDF round-trip in Fixed/Labelled/Blank) |
| Rust static analysis | `cargo clippy --all-targets -- -D warnings` | clean (exit 0) |
| Rust formatting | `cargo fmt --check` | clean (exit 0) |
| Frontend tests | `npx vitest run` | 138 passed, 0 failed (15 files) |
| Frontend typecheck | `npx tsc --noEmit` | clean (exit 0) |
| Frontend format | `npx prettier --check src` | clean (exit 0) |
| Release binary | `npx tauri build --no-bundle` | success, `src-tauri/target/release/redactify.exe` (6,767,616 bytes, rebuilt after the font-fallback work) |
| Independent output inspection | `tools/verify_redactify.py` | VERIFY PASSED (9/9 checks on `test-1.pdf`) |
| Independent justification check | `tools/check_justification.py test.pdf test-1.pdf` | 438/438 justified lines kept their right edge |
| Independent OCR-need check | `tools/check_ocr_detection.py --self-test` | PASSED; `test.pdf` verdict: no page requires OCR |
| Application-service integration (no GUI) | `cargo test --test service_api` | 2 passed: the full reversible workflow (open, rules, scan, preview, redact, verify, restore, cancel) driven through `redactify_lib::service` outside the crate, and the authorised-root permission refusal |

### Defects fixed in this run (with their regression tests)

| Defect | Evidence | Regression test |
|---|---|---|
| 8 frontend test failures: the `plugin-dialog` module mock did not reach the services, so every conversion aborted at the (faked) save dialog and `apply_redactions` was never called | `src/App.test.tsx` failed 8/30 before the fix | The bridge now answers `plugin:dialog|save`; 30/30 pass |
| Verification reported `passed: false` for every non-PDF output: adapters other than PDF used the trait defaults (`metadata_inspectable() == false`), so the report claimed uninspected input | `verification::tests::an_uninspected_input_is_not_verified` (old assertion) | `a_format_without_metadata_or_container_is_verified_when_clean`, `a_document_with_uninspected_content_is_not_verified`; DOCX/XLSX/PPTX now scan core properties + all ZIP members; HTML scans `<meta>` values; image scans the whole file |
| `crypto::decrypt` underflowed on a corrupted declared payload length (panic in debug builds) | new test panicked before the fix | `an_invalid_declared_length_is_refused`, plus garbage-magic, truncation-sweep and tampered-header tests |
| `apply_redactions` accepted an output path equal to the input path (would overwrite the original) | new test proved the overwrite | `a_job_whose_output_equals_its_input_is_refused` |
| A failed job (unparseable input) could leave a partial output | code inspection: `adapter.save` is the only write, after all checks | `a_failed_job_leaves_no_partial_output` |
| Version 1 recovery containers were refused; TRD 1.2 §38.2/§53 [1.4 §43.2/§64] promise they restore | `recovery::read_recovery_file` rejected `!= PAYLOAD_VERSION` | `a_version_one_container_still_opens` |
| Ignored e2e test expected case variants to get distinct tag numbers, contradicting TRD 1.2 §35.2.1 rule 4 [1.4 §38.1.1.1 rule 4] (case-insensitive rules fold) and the unit tests | `labelled_e2e::labelled_end_to_end` failed | Test re-derived from the TRD: 21 occurrences share one number |
| Tags were drawn in standard-14 look-alikes because embedded subset fonts (and unembedded fonts missing tag glyphs) cannot draw them. Fixed by resolving each page font to the matching installed system font (font-kit enumeration, per-font `/Widths` written into the tag's resource entry) and falling back to standard-14 only when no installed font matches | warning text on a real 19-page PDF named 4 fonts; after the fix the same run reports `ABCDEE+Calibri-Italic -> Calibri-Italic, ABCDEE+Cambria -> Cambria, TimesNewRomanPS-BoldMT -> TimesNewRomanPS-BoldMT, TimesNewRomanPSMT -> TimesNewRomanPSMT` (all real installed fonts; nothing to download) | `a_tag_the_font_cannot_draw_is_written_in_a_standard_font` (unmatchable name still falls back to standard-14), `a_fallback_tag_mid_line_keeps_the_surrounding_font`; independent `tools/verify_redactify.py` 3b check (tag font family vs line family) 0 mismatches |
| Shared `RdxSys` resource name: two system fonts on one page collapsed into one `/Font` entry, so every tag on the page rendered in whichever font was added last (a Calibri-Italic header's tag rendered in Times New Roman) | `tools/verify_redactify.py` 3b check: 15 mismatches on the real document | Fixed by deriving a unique, checksummed resource name per font (`system_fonts::resource_name`); 3b now 0 |
| A reflow relocated the `Tm` of a text object a tag write had CONSUMED (a value spanning two text objects covers the operators between them), writing a line coordinate into the middle of the rewritten operators — a real document gained `173.162TJ` glued into a kerning array, and the reversible Blank-mode round-trip lost text | `a_reversible_pdf_round_trips_in_a_tag_mode` (Blank mode) failed with `project` missing; the redacted stream showed the glued number | `TagWrite.edits` now carries `(from, to, delta)` and the reflow skips any `Tm` span a write consumed; round-trip passes in all three modes |
| `text_width_resolved` returned `None` for an EMPTY text operand whose font could not resolve, so a tag written in a fallback resource could never be located by its line's border checks | `real_document_criteria` reported 58 `cannot size` violations | Empty text now measures to `Some(0.0)` (zero-width in any font); criteria passes |
| `font_metrics_of` only read `/Widths` behind a reference, so the inline `/Widths` a fallback font carries made its resource unmeasurable on re-inspection | same 58-violation run | The reader accepts inline arrays and references |
| `enforce_allowed_root` canonicalised the OUTPUT path, which does not exist yet, so authorising a root refused every fresh destination — the restriction disabled itself exactly when switched on. Latent because production never set `allowed_root` (only tests did) | surfaced by the new service integration test, which authorises a root as the architecture intends | `a_fresh_output_inside_the_root_is_accepted`, `a_fresh_output_outside_the_root_is_refused` (pipeline.rs); the service test drives a full redaction with a root set |
| Settings validation was documented as "called before persisting" but `update_application_settings` never called it: a crafted IPC payload could persist a weakened control | `settings.rs` command body called `save_settings` directly | `an_invalid_setting_is_not_persisted`; the service function now runs `validate_settings` first |
| Rules/preset/settings logic lived inside `#[tauri::command]` bodies taking `State<'_, Session>`, so those operations were not callable without the Tauri runtime — the "one shared application service" only covered some commands | all `*_impl` service functions extracted and re-exported from `redactify_lib::service`; Tauri commands are thin wrappers | `src-tauri/tests/service_api.rs` proves the service drives the full workflow without Tauri; the command wrappers return identical results |

### Known limitations (documented, not silently skipped)

- OCR is not compiled in by default (`ocr` cargo feature off): text inside
  images is reported as uninspected via `unsupported_content`, never claimed.
- DOCX/XLSX/PPTX members that are neither XML nor relationships (images,
  charts, OLE objects) are enumerated and reported as uninspected when
  present; a package without them is verified in full.
- The Windows installer bundle (`npx tauri build` with bundling) was not
  produced in this run; the `--no-bundle` release binary was built, launched
  and inspected instead.

## AI-Assisted Reversible Redaction (TRD 1.3 §38.2, §40–48; PRD FR-016–FR-025) {#ai-assisted-reversible-redaction-trd-13-§382-§4048}

Added 2026-11-20 with the TRD 1.3 implementation. Rows map each new requirement
to its module, tests and acceptance criterion. The §78.3–5 classification is
recorded in the "Class" column: **existing** (already implemented before TRD 1.3),
**modified** (existing code changed), **new** (implemented this release).

| Requirement | TRD | Class | Implementation module | Test | Acceptance criterion |
|---|---|---|---|---|---|
| FR-016 Rehydration-capable reversible job (the 1.3 `AiAssistedReversible` mode is withdrawn; TRD 1.4 §38, §38.3) | §38.2, §38.3, §40.1 | modified | `models.rs::RedactionMode::{Reversible, Irreversible}`, `commands/redaction.rs` (`rehydration_capable` = reversible + explicit labelled), `engine/pipeline.rs` | `commands::redaction::tests`, `ai_assisted_end_to_end::a_standard_container_is_refused_by_the_ai_workflow` | Mode selectable; encrypted recovery; sanitised output; `.rcpt` written; source unchanged |
| FR-017 Placeholder generation | §40.2–40.3 | new | `placeholder/generator.rs`, `placeholder/identifier.rs`, `placeholder/validation.rs` | `placeholder::generator::tests` (7), `placeholder::identifier::tests` (7), `placeholder::validation::tests` (7) | Unique, deterministic, syntax-validated, length-capped, no value inside the identifier |
| FR-017a Entity/occurrence semantics | §40.4 | new | `engine/pipeline.rs::assign_placeholders` | `ai_assisted_end_to_end::the_full_ai_assisted_workflow_restores_approved_placeholders` | Same value key = one entity/placeholder (D-71; label precedence gap DEV-10); different values distinct; occurrences tracked with format-aware locations |
| FR-017b Collision detection | §40.5 | new | `placeholder/collision.rs`, `engine/pipeline.rs::assign_placeholders` | `placeholder::collision::tests` (8), `placeholder::generator::tests::a_document_occurrence_is_not_reused` | Document tokens pre-reserved across all adapter segments (visible and hidden); collisions skipped and reported |
| FR-018 Mapping | §41.1–41.3, §48.2 | new | `placeholder/mapping.rs`, `recovery/mod.rs` (v3 payload) | `recovery::tests::a_version_three_payload_round_trips_with_its_mapping` | Mapping only inside the authenticated encrypted payload; entities, occurrences, format-aware locations |
| FR-018a Frontend-safe summary | §41.4 | new | `placeholder/mapping.rs::PlaceholderSummary`, `commands/redaction.rs` response | `reconciliation::tests::the_report_carries_no_original_value`, e2e JSON leak assertions | Counts/categories only; no original value reaches the frontend |
| FR-019 Export | §75 phase 3 | existing+modified | existing adapters (tagged-replacement path), `recovery::create_recovery_file` | `ai_assisted_e2e::a_docx_redacted_for_ai_assistance_round_trips_through_the_adapters`, `tools/verify_ai_assisted.py` (47 checks) | Output re-opened and verified; values absent; placeholders preserved exactly; source unchanged |
| FR-020 Manual handoff | §76.4 | new (UI only) | `RedactionPanel` handoff notice, `AiAssistDialog` copy | `AiAssistDialog.test.tsx` | No automatic upload; user responsible for the external service; fully offline |
| FR-021 Import AI-modified doc | §44.2 step 4, §44.3 | new | `commands/ai_assisted.rs::reconcile_document`, `restoration/mod.rs` (format check) | e2e `RECOVERY_FORMAT_MISMATCH` path; `restoration` format refusal | Format validated; container authenticated; returned document never overwritten |
| FR-022 Reconciliation | §45.1–45.10 | new | `reconciliation/mod.rs::analyse` | `reconciliation::tests` (11), `ai_assisted_end_to_end` (4 reconciliation scenarios) | Exact/missing/unknown/altered/duplicate/ambiguous/unsupported-location reported; advisory candidates never auto-restored; report has no values |
| FR-023 AI-assisted restoration | §44.2, §46.1–46.3 | new | `restoration/mod.rs::ai_assisted_restore` | `ai_assisted_end_to_end` (6), `ai_assisted_e2e` (DOCX round trip) | Only approved mappings restored; AI modifications preserved; separate output; reopened and verified |
| FR-024 Conflict resolution | §46.4 | new | `restoration/mod.rs` (decisions validation) | `ai_assisted_end_to_end::a_decision_for_an_unknown_placeholder_is_refused`, `::an_ambiguous_placeholder_cannot_be_confirmed` | Decisions validated in Rust; unknown placeholder/repeat/invented candidate/ambiguous confirmation refused; unresolved left unchanged |
| FR-025 Restoration report | §46.5 | new | `restoration/mod.rs::RestorationReport` | e2e report assertions | Counts per PRD FR-025; verification status; every decision recorded; no values |
| Recovery container v3 | §47–48 | existing+modified | `recovery/mod.rs` (`RecoveryMode`, v3 fields, `validate_ai_payload`) | `recovery::tests` (7 new), e2e `a_standard_container_is_refused_by_the_ai_workflow` | Versioned; authenticated; older containers readable; v2-claiming-AI refused; mapping tied to document identity |
| User cancellation of restoration | §46.4–46.5 | existing+modified | `commands/ai_assisted.rs` (job registration), `engine::CancelToken` | `commands::redaction::tests` (cancel path) | A cancellation request during a restoration job stops it before anything is written |
| Association evidence | §44.3 | new | `recovery::validate_ai_payload`, `reconciliation::analyse` (low-confidence warning) | e2e association scenarios | Filename alone never sufficient; document identity + format + placeholder inventory checked |

## AI-assisted executed evidence — 2026-11-20

| Check | Command | Result |
|---|---|---|
| Rust unit + integration tests | `cargo test --no-fail-fast` (src-tauri) | 615 lib passed + 27 integration passed, 0 failed |
| Frontend tests | `npx vitest run` | 256 passed, 0 failed (27 files) |
| Python tests | `.\.venv\Scripts\python.exe -m pytest -q` | 343 passed, 0 failed |
| Whole gate | `tools/verify_all.ps1` | PASS (py-syntax, cargo-check, tsc, vitest, ocr-engine, cargo-test, pytest; protected-diff SKIP — not a git repository) |
| Independent AI workflow verification | `tools/verify_ai_assisted.py` | 47 checks, 0 failures (TXT + guarded reference DOCX) |

## Test Requirements from tests/requirements.json — Audit & Traceability Sync (2026-11-22) {#test-requirements-from-testsrequirementsjson--audit--traceability-sync}

This section maps the 29 test requirements from `tests/requirements.json` (19 functional + 10 theme) to TRD sections, implementation modules, tests, and acceptance criteria. Incorporates findings from the ISO/IEC/IEEE 29148 quality audit (11 ambiguity defects, 1 ASSESSMENT_ONLY) and syncs with `tests/traceability.json` (107 mappings).

### Test Requirements Traceability Matrix

| Requirement | TRD Section | Implementation Module | Test | Acceptance Criterion | Audit Status |
|---|---|---|---|---|---|
| RED-001 | §13, §16, §19 | `engine/matcher.rs`, `engine/overlap.rs`, `engine/pipeline.rs` | `tests/unit/test_rules.py::test_literal_rule_replaces_each_match_with_one_block_per_character` (case `exact_keyword_mid_sentence`) | Exact keyword detected and replaced; surrounding content intact | PASS all checks |
| RED-002 | §13, §16, §19 | `engine/matcher.rs`, `engine/overlap.rs` | `tests/unit/test_rules.py::test_literal_rule_replaces_each_match_with_one_block_per_character` (cases `multiple_occurrences`, `separated_matches`, `touching_matches_boundary`) | All occurrences redacted; no false positives | PASS all checks |
| RED-003 | §13 | `engine/matcher.rs` | `tests/unit/test_rules.py::test_literal_rule_replaces_each_match_with_one_block_per_character` (case `keyword_absent`) | No changes; no errors | PASS all checks |
| RED-004 | §13, §15 | `engine/matcher.rs`, `engine/normalize.rs` | `tests/unit/test_rules.py::test_literal_rule_replaces_each_match_with_one_block_per_character` (case `case_insensitive_all_variants`) | All case variants detected and replaced | PASS all checks |
| RED-005 | §13, §15 | `engine/matcher.rs`, `engine/normalize.rs` | `tests/unit/test_rules.py::test_literal_rule_replaces_each_match_with_one_block_per_character` (case `case_sensitive_exact_case_only`) | Only exact case match detected and replaced | PASS all checks |
| RED-006 | §13, §16 | `engine/matcher.rs`, `engine/overlap.rs` | `tests/unit/test_rules.py::test_literal_rule_replaces_each_match_with_one_block_per_character` (case `phrase_with_space`) | Exact phrase detected and replaced as unit | PASS all checks |
| RED-007 | §13, §15, §16 | `engine/matcher.rs`, `engine/normalize.rs`, `engine/overlap.rs` | `tests/unit/test_rules.py::test_literal_rule_replaces_each_match_with_one_block_per_character` (cases `word_boundary_on_*`, `word_boundary_off_matches_substring`) | Word boundary configurable; default documented | DEFECT — Default behavior ambiguous (ambiguities.md §RED-007) |
| RED-008 | §11, §13 | `engine/matcher.rs`, `commands/rules.rs::validate_pattern` | `tests/unit/test_rules.py::test_literal_rule_treats_regex_metacharacters_as_plain_text` | Special chars literal in non-regex mode; regex processed when marked | PASS all checks |
| RED-009 | §13, §15 | `engine/normalize.rs`, `encoding_rs` | `tests/unit/test_rules.py::test_literal_rule_preserves_surrounding_unicode_text`, `test_nfc_pattern_matches_nfd_document_text` | Unicode patterns detected; surrounding Unicode preserved | PASS all checks |
| RED-010 | §11, §13 | `commands/rules.rs::validate_rule_set` | `tests/unit/test_rules.py::test_empty_or_blank_literal_rule_is_ignored_and_input_is_preserved` | Empty pattern handled safely; no crash/loop | PASS all checks |
| RED-011 | §11, §13, §3.3 | `commands/rules.rs::validate_pattern`, `engine/matcher.rs` | `tests/unit/test_rules.py::test_ten_thousand_character_literal_rule_is_matched_exactly`, `test_regex_pattern_length_limit_is_enforced_at_the_boundary` | Pattern processed within resource limits; no crash | DEFECT — "Excessive memory" undefined (ambiguities.md §RED-011) |
| INPUT_VALIDATION | §8, §33, §51.3 | `commands/document.rs::open_document`, `formats/*/mod.rs` | `tests/integration/test_structured_formats.py::test_input_validation_*` (5 tests) | Actual signature inspected; mismatched rejected; genuine accepted | DEFECT — Strict vs heuristic detection ambiguous (ambiguities.md) |
| MALFORMED_DOCUMENT | §8, §21, §22, §26, §31 | `formats/*/mod.rs`, `engine/pipeline.rs` | `tests/integration/test_pdf.py`, `test_structured_formats.py::test_malformed_*` (4 tests) | Typed error raised; original unchanged; no partial output | DEFECT — Zero-byte file semantics ambiguous (ambiguities.md) |
| OUTPUT_VALIDATION | §27, §57, §58 | `verification/`, `formats/*/mod.rs` | `tests/integration/test_pdf.py`, `test_structured_formats.py::test_output_validation_*` (5 tests) | Output reopens in independent parser; non-sensitive structure intact | PASS all checks |
| POLYGLOT | §8, §33, §51.3 | `formats/*/mod.rs`, `engine/pipeline.rs` | `tests/integration/test_structured_formats.py::test_polyglot_*` (3 tests) | Leading signature determines format; trailing payload stripped | DEFECT — Strip vs ignore ambiguous (ambiguities.md §POLYGLOT) |
| UNICODE | §13, §15, §27 | `engine/normalize.rs`, `unicode-normalization`, `encoding_rs` | `tests/unit/test_rules.py::test_literal_rule_preserves_surrounding_unicode_text`, `test_nfc_pattern_matches_nfd_document_text`, `test_non_ascii_literal_ignores_case_sensitive_flag_by_design` | Target redacted; surrounding Unicode preserved byte-for-byte | DEFECT — NFC/NFD preservation policy ambiguous (ambiguities.md §UNICODE) |
| CORRUPTION | §13, §19, §38.1 | `engine/replacement.rs`, `engine/pipeline.rs` | `tests/unit/test_validation.py::test_corruption_*` (3 tests) | Non-sensitive content unchanged; length preserved in length-preserving mode | DEFECT — Non-length-preserving mode support ambiguous (ambiguities.md §CORRUPTION) |
| CRYPTO-KAT | §17, §18, §43 | `crypto/`, `recovery/` | `tests/unit/test_cryptography.py::test_crypto_kat_*` (2 tests) | Ciphertext/tag match NIST AES-256-GCM vectors; key 256-bit, nonce 96-bit | PASS all checks |
| ENV | §6, §8 | `tests/conftest.py` (RedactionEngine adapter) | `tests/unit/test_validation.py::test_env_*` (2 tests) | Adapter refuses unconfigured; fixtures synthetic only | PASS all checks |
| THEME-001 | §6.2.1 | `src/stores/settingsStore.ts`, `src/services/settingsService.ts` | `src/components/SettingsDialog/SettingsDialog.test.tsx`, `src/stores/settingsStore.test.ts` | Three theme options rendered: Light, Dark, Use system setting | PASS all checks |
| THEME-002 | §6.2.1 | `src/stores/settingsStore.ts` | `src/stores/settingsStore.test.ts::test_theme_default_system` | Effective theme follows OS preference when no saved preference | PASS all checks |
| THEME-003 | §6.2.4 | `src/stores/settingsStore.ts`, `src/services/settingsService.ts` | `src/stores/settingsStore.test.ts::test_theme_persist_*` (3 tests) | Selected preference persists and restores after restart | PASS all checks |
| THEME-004 | §6.2.4 | `src/stores/settingsStore.ts` | `src/stores/settingsStore.test.ts::test_theme_invalid_fallback` | Missing/invalid value falls back to system without error | PASS all checks |
| THEME-005 | §6.2.5 | `src/components/Header/Header.tsx`, `src/components/FileToolbar/FileToolbar.tsx` | `src/components/Header/Header.test.tsx`, `src/components/FileToolbar/FileToolbar.test.tsx` | Interface updates immediately on theme selection | PASS all checks |
| THEME-006 | §6.2.2 | `src/components/Header/Header.tsx`, `src/stores/settingsStore.ts` | `src/components/Header/Header.test.tsx::test_theme_quick_toggle_*` (4 tests) | Quick toggle switches light/dark; from system selects opposite | PASS all checks |
| THEME-007 | §6.2.5 | `src/stores/settingsStore.ts`, `window.matchMedia` | `src/components/Header/Header.test.tsx::test_theme_system_*` (2 tests) | Effective theme follows OS preference when system selected | PASS all checks |
| THEME-008 | §6.2.5 | `src/stores/settingsStore.ts`, `window.matchMedia` listener | `src/components/Header/Header.test.tsx::test_theme_live_update` | OS preference change updates interface without restart | PASS all checks |
| THEME-009 | §6.2.5 | `src/components/` (all) | Design review + targeted rendering assertions | Text, controls, focus indicators, status colours readable in both themes | ASSESSMENT_ONLY — Requires design review (§7.3.2) |
| THEME-010 | §6.2.1 | `src/services/tauriClient.ts`, `src/stores/ruleStore.ts` | `src/services/tauriClient.test.ts`, `src/stores/ruleStore.test.ts` | Theme change does not invoke document/rule/redaction/recovery/verification commands | PASS all checks |

### Requirements Quality Audit Summary (ISO/IEC/IEEE 29148)

| Check | Requirements Affected | Defects Found |
|---|---|---|
| Unambiguous | RED-007, RED-011, INPUT_VALIDATION, MALFORMED_DOCUMENT, POLYGLOT, UNICODE, CORRUPTION | 7 |
| Verifiable | INPUT_VALIDATION, POLYGLOT | 2 |
| Complete | — | 0 |
| Singular | — | 0 |
| Consistent | — | 0 |
| Feasible | — | 0 |
| Traceable | — | 0 |
| **Total Defects** | **11 requirements** | **11** |

**Classification Breakdown:**

- **OK (PASS all checks):** 17 requirements
- **DEFECT (ambiguity):** 11 requirements (RED-007, RED-011, INPUT_VALIDATION, MALFORMED_DOCUMENT, POLYGLOT, UNICODE, CORRUPTION)
- **ASSESSMENT_ONLY:** 1 requirement (THEME-009)
- **NOT_TESTABLE:** 0 requirements

### Traceability Sync with tests/traceability.json (2026-11-21)

| Requirement Group | Mappings | Status | Notes |
|---|---|---|---|
| RED (RED-001..011) | 32 | IMPLEMENTED | All traced to `tests/unit/test_rules.py` (consolidated from `tests/unit/custom_keyword/`) |
| DET (detection) | 7 | IMPLEMENTED | Traced to `tests/unit/test_detection_functionality.py` |
| INPUT_VALIDATION | 5 | IMPLEMENTED | Traced to `tests/integration/test_structured_formats.py` |
| MALFORMED_DOCUMENT | 4 | IMPLEMENTED | Traced to `tests/integration/test_pdf.py`, `test_structured_formats.py` |
| OUTPUT_VALIDATION | 5 | IMPLEMENTED | Traced to `tests/integration/test_pdf.py`, `test_structured_formats.py` |
| POLYGLOT | 3 | IMPLEMENTED | Traced to `tests/integration/test_structured_formats.py` |
| UNICODE | 3 | IMPLEMENTED | Traced to `tests/unit/test_rules.py` (Unicode literal tests) |
| CORRUPTION | 3 | IMPLEMENTED | Traced to `tests/unit/test_validation.py::test_corruption_*` |
| CRYPTO | 2 | IMPLEMENTED | Traced to `tests/unit/test_cryptography.py` |
| ENV | 2 | IMPLEMENTED | Traced to `tests/unit/test_validation.py` |
| HARDCODED | 5 | IMPLEMENTED | Source review: `tests/source_review/test_forbidden_patterns.py` |
| PATTERNS | 4 | IMPLEMENTED | Source review: `tests/source_review/test_forbidden_patterns.py` |
| UNSAFE | 2 | IMPLEMENTED | Source review: `tests/source_review/test_forbidden_patterns.py` |
| MEMORY | 2 | IMPLEMENTED | Source review: `tests/source_review/test_forbidden_patterns.py` |
| FFI | 1 | IMPLEMENTED | Source review: `tests/source_review/test_forbidden_patterns.py` |
| DEP | 2 | IMPLEMENTED | Source review: `tests/source_review/test_forbidden_patterns.py` |
| TAURI_CAPABILITY | 7 | IMPLEMENTED | Source review: `tests/source_review/test_tauri_capabilities.py` |
| THEME | 10 | IMPLEMENTED | Frontend: `src/components/*/test.tsx`, `src/stores/*/test.ts` |
| ZIPBOMB | 3 | IMPLEMENTED | Traced to `tests/security/test_security_comprehensive.py` (`test_fs_004_zip_bomb_rejected`, `test_zz_001_zip_bomb_rejected`, `test_zz_002_zip_bomb_timeout_enforced`, `test_zz_003_resource_limits_enforced`) |
| **Total** | **112** | **All IMPLEMENTED** | 0 FAILED, 0 NOT_IMPLEMENTED |

### Missing Mappings & Gaps

| Gap | Description | Action Required |
|---|---|---|
| Rust test mappings | `tests/traceability.json` covers Python (pytest) and frontend (Vitest) but not Rust cargo test mappings | Add Rust test mappings for RED, CRYPTO, RECOVERY, VERIFICATION requirements |
| AI-assisted requirements | FR-016..025 from TRD 1.3 not in `tests/requirements.json` | Add AI-assisted test requirements to `tests/requirements.json` |
| OCR requirements | OCR-specific requirements (OCR-001..004) not in `tests/requirements.json` | Add OCR requirements or document as NOT_TESTABLE |
| PDF-003/004 | Copy/paste and search tests require GUI PDF viewer | Document as NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT |
| Large document tests | LARGE-001 requires large PDF/Office generators | Document as PARTIALLY_TESTABLE |
| Fuzzing | FUZZ-001 requires fuzzing infrastructure | Document as NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT |
| Mutation testing | MUTATION-001 requires mutmut/cargo-mutants | Document as NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT |

### Recommended Next Steps

1. Resolve 11 ambiguities with requirements owner (highest priority: RED-007 word boundary default, RED-011 resource limits, INPUT_VALIDATION detection mode)
2. Add Rust test mappings to `tests/traceability.json` for full cross-stack traceability
3. Extend `tests/requirements.json` with AI-assisted and OCR requirements from TRD 1.3/1.4
4. Designate golden examples per §19.3 (candidates: `tests/integration/test_pdf.py`, `src/components/Header/Header.test.tsx`, `src-tauri/tests/docx_end_to_end.rs`)
5. Implement quality gates per §20 (technique tags, oracle independence, meaningful failure verification)

## TRD 1.4 Compliance Review — Group 1 (§38–54, §69–71) {#trd-14-compliance-review--group-1}

Owner and agent review of `docs/REDACTIFY_TRD_1_4.md`, started 2026-11-28, risk-first order.
Evidence standard (owner decision): a requirement is **verified** only when a named test that
exercises it passes in the gate (`tools/verify_all.ps1`). Code without a test is a test gap.

### Baseline mapping (before the fixes below)

Every normative statement in the group was mapped to code and tests by three read-only passes; each
cited test was then checked to exist (103 of 104 did; the missing one lives in the uncompiled
`src-tauri/tests/service/` folder and was dropped as evidence).

| Sections | Compliant + tested | Compliant, untested | Code gap | TRD stale | Unclear |
|---|---|---|---|---|---|
| §38–42 Redaction modes, placeholders | 41 | 22 | 14 | 6 | 5 |
| §43–48 Recovery, reconciliation, restoration, container | 59 | 31 | 22 | 5 | 5 |
| §49–54, §69–71 Crypto, secure memory, verification | 45 | 26 | 7 | 4 | 8 |

### Gaps closed, with their evidence

| TRD | Requirement | Change | Test(s) |
|---|---|---|---|
| §38.1, §56, §73 | Default fixed tag `[RDT]` | `DEFAULT_TAG`, settings, frontend and Python defaults; explicit older tags kept | `the_default_mode_is_the_fixed_tag`, `storage::settings_round_trip`, `test_fixed_mode_without_text_uses_the_engines_default_tag` |
| §40.2, §56 | Placeholder prefix is the user's, tag is bracketed | GUI sends the user prefix; `build_identifier` brackets; old unbracketed files still restore | `UI-002: a reversible labelled job sends the user prefix…`, `new_identifiers_are_bracketed_and_old_ones_still_validate`, `bracketed_tokens_keep_their_brackets_and_bare_ones_stay_bare` |
| §38.1.1.1, §40.4 (D-71) | One value key and one counter for reversible placeholders; empty prefix | Shared `labelling::value_key`; global counter; prefix limit 32 | `reversible_placeholders_follow_the_value_key_and_restore_each_case`, `categories_share_one_counter`, `an_empty_prefix_writes_bare_label_tags_that_reconcile` |
| §41.2 | Each occurrence restores its own original text | `occurrences[].original_text` | `reversible_placeholders_follow_the_value_key_and_restore_each_case`, `a_docx_redacted_for_ai_assistance_round_trips_through_the_adapters` |
| §43.2, RFV-06 (D-69) | One written format | Format 3 for every reversible job (`standard` / `rehydration_capable`) | `a_standard_job_writes_format_three_without_a_mapping`, `a_standard_format_three_payload_carrying_a_mapping_is_refused` |
| §48.5 (D-69, D-70, D-73) | Format 4 / RCS-1, writer gated (RFV-07), migration | `crypto::v4`, `upgrade_recovery_file`, `recovery-v4` feature off by default | `crypto::v4::tests` (12, incl. RFC 5869 / RFC 4231 vectors), `a_format_three_container_upgrades_to_format_four_beside_the_original`, `a_legacy_container_upgrades_with_rehydration_unsupported`, `the_upgrade_is_refused_while_the_writer_is_disabled` |
| §45.6, §46.4 (D-68) | User-confirmed altered tags | TRD revised to the shipped behaviour (batch 1, B1–B2) | `the_full_ai_assisted_workflow_restores_approved_placeholders`, `an_ambiguous_placeholder_cannot_be_confirmed` |
| §50, §53 (D-72) | KDF parameters bounded; secrets wiped; no needless clones | `KdfParams::within_bounds`; `Zeroizing` keys and plaintext; `Secret` passwords | `out_of_range_kdf_parameters_are_refused_before_derivation`, `a_secret_keeps_the_ipc_shape_and_never_prints` |
| §52 step 8 | Restore verifies the document format | `formats::document_format_matches` in strict and AI restore | `a_strict_restore_refuses_a_document_of_another_format`, `extensions_and_format_names_compare_as_formats` |
| §44.2.1 | Rehydration offered on a hash mismatch, never automatic | Restore dialog offer; dead AI branch removed | `RecoveryDialog rehydration offer` (3), `AiAssistDialog initial paths` (2) |
| §69, §38.1.1.2 (B25) | Written tags exempted by recorded position | `WrittenTags`: positions per segment, counted fallback elsewhere | `recorded_positions_exempt_only_the_written_range`, `an_extra_occurrence_of_a_written_tag_is_a_residual_match` |
| §71.1 | Expected placeholders present after AI redaction | Pipeline reopens the output and fails verification if any is missing | `a_placeholder_missing_from_the_output_is_counted`, `reversible_placeholders_follow_the_value_key_and_restore_each_case` |
| §54.6 | No network call, asserted by a test | Socket guard around real Python-engine jobs; Windows dependency graph has no network-client crate; app Rust and frontend source use no network API; shipped CSP allows no remote connection | `tests/security/test_no_network.py` (6: `test_the_socket_guard_detects_an_attempt`, `test_python_engine_redacts_with_no_network_attempt`, `test_shipped_rust_graph_has_no_network_client`, `test_app_rust_source_opens_no_socket`, `test_frontend_makes_no_network_call`, `test_shipped_csp_allows_no_remote_connection`) |

TRD wording corrected under owner authorisation: batch 1, items B1–B24 and B26
(`out_review/TRD_1_4_WORDING_BATCH_1.md`). Decisions: D-68 to D-73 in `docs/IMPLEMENTATION_DECISIONS.md`.

### Still open in group 1

Closed since this table was written: §46.6 preview and approval (D-85, D-89, D-95); the counting unit for remaining matches (D-77); the unused 4 MiB per-object limit of §70.1, removed from the TRD and the code (D-133); the TRD deviation table (all closed and absorbed, D-132).

| Item | Kind | Status |
|---|---|---|
| §48.5.6 independent review, audit checkpoint storage | Owner decision | Gate the format 4 writer (RFV-07) |
| "Compliant, untested" rows | Test gaps | Not re-counted after the fixes; to be re-mapped when the group is closed |


## User words for the built-in presets (D-144, D-145; TRD 59.8, 14, 13.0.1)

Requirements UW-1 to UW-10. They are not in the §52 testing table or `docs/TESTING_TABLE_AUDIT.md`.

| Id | Requirement | Test |
|---|---|---|
| UW-1 | One word or phrase per line; blank lines, `#` lines, padding and case-insensitive duplicates are dropped | `src-tauri/src/preset_words.rs` unit tests |
| UW-2 | A file over 1 MiB, over 1000 words or holding a word over 100 characters or with a control character adds nothing and is reported without repeating a word | `preset_words.rs` unit tests; `src-tauri/tests/user_preset_words.rs` `an_oversized_file_adds_nothing_and_says_why` |
| UW-3 | Words become whole-word, case-insensitive, literal rules, split so each pattern is within 4096 characters | `preset_words.rs` unit tests |
| UW-4 | `load_presets` merges a preset's file into that preset, and a scan finds the words through the command path | `user_preset_words.rs` `a_words_file_is_merged_and_found_by_a_scan` |
| UW-5 | A word list cannot make the rule set invalid, whatever it holds, including a word equal to the label | `user_preset_words.rs` `any_word_list_still_makes_a_valid_rule_set` |
| UW-6 | The Presets tab shows the folder and counts, reloads on request, and sends the rule's own `match_type` | `src/stores/ruleStore.test.ts`; `src/components/PresetSelector/PresetSelector.words.test.tsx` |
| UW-7 | A built-in preset rule matches as a pattern, case-sensitively | `src-tauri/tests/preset_rules_are_patterns.rs`; `ruleStore.words.test.ts` |
| UW-8 | Every built-in preset can be enabled; only an unchanged built-in rule is excused the label check | `preset_rules_are_patterns.rs` |
| UW-9 | A starter file with comments only is created per preset, and an existing file is left alone | `user_preset_words.rs` |
| UW-10 | The last good copy survives a broken or missing file, a warning gives the line and reason, an emptied file removes the words | `src-tauri/tests/preset_words_store.rs` |

## Manual region redaction (D-143; TRD 80)

Requirements MR-1 to MR-8, applied to the TRD as section 80. They are not in the §52 testing table or `docs/TESTING_TABLE_AUDIT.md`.

| Id | Requirement | Test |
|---|---|---|
| MR-1 | A region that is not finite, off the page, empty, past the last page or beyond 500 is refused and stores nothing | `src-tauri/tests/manual_region_redaction.rs` `an_invalid_region_is_refused_and_stores_nothing`; `src/services/regionService.test.ts` |
| MR-2 | A page preview is returned only on request, with the page count and clamped size | `manual_region_redaction.rs` `a_page_preview_is_a_png_of_the_requested_page` |
| MR-3 | Regions belong to one document and are not written to disk | `manual_region_redaction.rs` `regions_do_not_follow_another_document` |
| MR-4 | An image job paints every pixel inside a region black and leaves the rest | `manual_region_redaction.rs` `an_image_region_is_painted_black_and_the_rest_is_kept` |
| MR-5 | A reversible job with regions is refused before anything is written | `manual_region_redaction.rs` `a_reversible_job_with_regions_is_refused` |
| MR-6 | A region on a format other than PDF or image is refused | `manual_region_redaction.rs` `a_region_on_another_format_is_refused` |
| MR-7 | A PDF job removes the text and image pixels under a region and keeps the rest; a job with no rules runs | `manual_region_redaction.rs` `a_pdf_region_removes_the_text_under_it_and_keeps_the_rest` |
| MR-8 | The drawing view normalises, clamps, undoes and clears boxes, and releases the page image when it closes | `src/components/RegionTool/RegionTool.test.tsx`; `e2e/regions.e2e.ts` |
