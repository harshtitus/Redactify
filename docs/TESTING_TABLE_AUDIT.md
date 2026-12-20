# TRD §62 Testing Table Row Coverage Audit

**Date:** 2026-12-20 (refresh of the 2026-11-24 audit)
**Source:** `docs/REDACTIFY_TRD_1_4.md` §62 Testing Requirements (27 areas)
**Scope:** Every case of the §62 table mapped to a test that asserts it
**Checked by:** `tools/audit_test_coverage.py` (cited file exists and names the test)

The 2026-11-24 audit was written against TRD 1.3. It cited §52 and §35.2.1 and
covered 16 of what are now 27 areas. This refresh follows TRD 1.4 §62 wording, cites §38.1.1.1 for
document order, and adds the Theme, Detection, Review, Modes, Original parts,
Verification counting, Page count, Restore destination, Verification notice code, Interface feedback and keyboard, and Relabelled tags (added by D-164) areas. No test was changed.

---

## Testing Table Rows (from TRD §62)

| # | Area | Case | Test File | Test Function | Status |
|---|------|------|-----------|---------------|--------|
| 1 | Replacement | `labelled` writes `[RDT-SSN-0001]` | `src-tauri/src/engine/pipeline.rs` | `a_labelled_run_numbers_distinct_values` | ✅ |
| 2 | Replacement | a rule with no label takes the built-in category map's label, else `ENTITY` (13.1, D-100) | `src-tauri/src/engine/pipeline.rs` | `an_unlabelled_non_custom_rule_uses_the_fixed_tag` | ⚠️ Caveat: the name predates D-100; the body asserts `[RDT-ENTITY-0001]` |
| 3 | Replacement | `blank` still blanks | `src-tauri/src/engine/replacement.rs` | `blank_mode_preserves_length` | ✅ |
| 4 | Replacement | a label is never re-scanned | `src-tauri/src/engine/matcher.rs` | `value_group_does_not_match_the_redaction_placeholder` | ✅ |
| 5 | Prefix | An empty prefix writes `[SSN-0001]` | `src-tauri/src/engine/replacement.rs` | `an_empty_prefix_drops_the_prefix_segment` | ✅ |
| 6 | Prefix | a custom prefix writes `[X-SSN-0001]` | `src-tauri/src/engine/replacement.rs` | `a_labelled_tag_carries_the_number_verbatim` | ✅ |
| 7 | Prefix | a prefix containing `]`, a newline, a space or more than 32 characters is rejected with `InvalidSettings` | `src-tauri/src/engine/replacement.rs` | `a_prefix_is_validated` | ✅ |
| 8 | Prefix | a missing `default_label_prefix` behaves as `RDT` | `src-tauri/src/commands/settings.rs` | `a_settings_file_without_a_prefix_uses_the_default` | ✅ |
| 9 | Numbering | Two occurrences of one value share a number | `src-tauri/src/engine/labelling.rs` | `two_occurrences_of_one_value_share_a_number` | ✅ |
| 10 | Numbering | a third distinct value gets the next | `src-tauri/src/engine/labelling.rs` | `a_distinct_value_gets_the_next_number` | ✅ |
| 11 | Numbering | numbering follows first appearance in document order | `src-tauri/src/engine/labelling.rs` | `numbering_follows_first_appearance_not_sorted_order` | ✅ |
| 12 | Numbering | the same value matched by two rules gets one tag whose label follows the precedence rule | `src-tauri/src/engine/pipeline.rs` | `one_value_carries_the_label_of_the_highest_priority_rule` | ✅ |
| 13 | Numbering | the ten-thousandth distinct value is `10000` | `src-tauri/src/engine/labelling.rs` | `numbering_is_not_capped` | ✅ |
| 14 | Numbering | two runs over one input produce identical output | `src-tauri/src/engine/labelling.rs` | `the_same_input_produces_the_same_numbers` | ✅ |
| 15 | Case comparison | Under a case-sensitive rule, `Proposal` and `PROPOSAL` receive two numbers | `src-tauri/src/engine/labelling.rs` | `comparison_is_case_sensitive` | ✅ |
| 16 | Case comparison | under a case-insensitive rule they share one | `src-tauri/src/engine/labelling.rs` | `a_case_insensitive_rule_folds_case` | ⚠️ Caveat: uses `normalize::simple_case_fold`, not `to_lowercase` |
| 17 | Case comparison | a value matched by rules that disagree on case sensitivity uses an exact key | `src-tauri/src/engine/pipeline.rs` | `one_case_sensitive_rule_makes_the_comparison_exact_for_that_value` | ✅ |
| 18 | Document order | Numbers follow the per-format order in 38.1.1.1 | `src-tauri/src/formats/pdf.rs` | `real_document_criteria` | ⚠️ Caveat: PDF only; spreadsheet and PowerPoint order are untested |
| 19 | Document order | a value found only in metadata receives the next unused number, after all body values | — | — | ❌ MISSING |
| 20 | Numbering security | A number is not derived from the value | `src-tauri/src/engine/labelling.rs` | `a_number_is_not_derived_from_the_value` | ✅ |
| 21 | Validation | A label that is empty is rejected with `InvalidRule` | `src-tauri/src/commands/rules.rs` | `an_empty_label_is_rejected` | ✅ |
| 22 | Validation | A label that is too long is rejected with `InvalidRule` | `src-tauri/src/commands/rules.rs` | `a_label_longer_than_thirty_two_characters_is_rejected` | ✅ |
| 23 | Validation | A label that contains `]` is rejected with `InvalidRule` | `src-tauri/src/commands/rules.rs` | `a_label_with_a_closing_bracket_is_rejected` | ✅ |
| 24 | Validation | a rule with no label is accepted | `src-tauri/src/models.rs` | `a_rule_without_a_label_deserialises` | ✅ |
| 25 | Presets | Every built-in preset rule has a label | `src-tauri/src/presets.rs` | `every_preset_rule_has_a_label` | ✅ |
| 26 | Presets | every label satisfies the character rule | `src-tauri/src/presets.rs` | `every_preset_label_is_usable_in_a_tag` | ✅ |
| 27 | Serialisation | A rule JSON without `label` deserialises and behaves as `fixed` | `src-tauri/src/models.rs` | `a_rule_without_a_label_deserialises` | ✅ |
| 28 | Serialisation | a version 1 container still restores | `src-tauri/src/recovery/mod.rs` | `a_version_one_container_still_opens` | ✅ |
| 29 | Recovery | A labelled job records the tag | `src-tauri/src/recovery/mod.rs` | `a_labelled_document_restores_byte_for_byte` | ✅ |
| 30 | Recovery | restoration of a labelled document is byte-identical to the original | `src-tauri/src/recovery/mod.rs` | `a_labelled_document_restores_byte_for_byte` | ✅ |
| 31 | Recovery | **two occurrences of one value sharing a tag restore to their own positions** | `src-tauri/src/recovery/mod.rs` | `a_shared_tag_restores_to_its_own_position` | ✅ |
| 32 | Recovery | two rules sharing a label restore correctly | `src-tauri/src/recovery/mod.rs` | `a_labelled_document_restores_byte_for_byte` | ✅ |
| 33 | Recovery | case variants sharing a tag restore to their own capitalisation | `src-tauri/src/recovery/mod.rs` | `a_shared_tag_restores_to_its_own_position` | ⚠️ Caveat: uses `normalize::simple_case_fold` |
| 34 | Verification | A labelled document passes verification | `src-tauri/src/verification/mod.rs` | `a_custom_prefix_is_recognised` | ✅ |
| 35 | Verification | no written tag is reported as a residual match | `src-tauri/src/verification/mod.rs` | `a_written_tag_is_not_reported_as_a_residual_match` | ✅ |
| 36 | Verification | a tag is recognised by recorded position, so original text beginning with `[RDT-` is still checked | `src-tauri/src/verification/mod.rs` | `original_text_resembling_a_tag_is_still_scanned` | ⚠️ Caveat: the test uses the legacy `[REDACTED-` prefix; the rule it proves is prefix-independent |
| 37 | Metadata and raw content | A PDF whose body text is clean but whose Info dictionary holds a match fails verification | `src-tauri/src/formats/pdf.rs` | `a_value_that_survives_only_in_the_info_dictionary_is_counted_the_same_way` | ✅ |
| 38 | Metadata and raw content | a match in the decoded bytes of any object or stream fails verification | `src-tauri/src/verification/mod.rs` | `a_value_in_a_rels_hyperlink_target_is_caught` | ✅ |
| 39 | PDF layout | A `Fixed` or `Labelled` PDF job removes the original text from the content stream | `src-tauri/src/formats/pdf.rs` | `a_fixed_tag_is_written_inline_rather_than_blanked` | ✅ |
| 40 | PDF layout | each adjusted line yields one `LAYOUT_ADJUSTED` warning | `src-tauri/src/formats/pdf.rs` | `a_justified_line_raises_a_sub_floor_tag_into_the_margin` | ✅ |
| 41 | PDF layout | substituted fonts are listed in the report | `src-tauri/src/formats/pdf.rs` | `a_fallback_matches_the_family_of_the_base_font` | ✅ |
| 42 | PDF mode restriction | No mode is refused: a reversible PDF job with `Blank`, `Fixed` or `Labelled` succeeds, writes a container, and restores | `src-tauri/src/commands/redaction.rs` | `a_reversible_pdf_accepts_every_mode` | ✅ |
| 43 | Irreversible | No container is written | `src-tauri/src/commands/redaction.rs` | `an_irreversible_job_does_not_require_a_password` | ✅ |
| 44 | Irreversible | the label and number are still present | `src-tauri/src/commands/redaction.rs` | `an_irreversible_job_does_not_require_a_password` | ✅ |
| 45 | Irreversible | the extended warning is shown | `src/App.test.tsx` | `reversible redaction requires a recovery password` | ✅ |
| 46 | Interface | The mode selector persists the choice | `src/components/ReplacementModeSelector/ReplacementModeSelector.test.tsx` | `REPLACEMENT: FR-020: renders all replacement modes` | ✅ |
| 47 | Interface | the prefix field appears for `labelled` and persists | `src/components/ReplacementModeSelector/ReplacementModeSelector.test.tsx` | `REPLACEMENT: FR-020: shows prefix input for labelled mode` | ✅ |
| 48 | Interface | the label field appears for a custom rule | `src/components/RuleEditor/RuleEditor.test.tsx` | `RED-001: renders rule editor with pattern input` | ✅ |
| 49 | Interface | the rule list shows the label badge | `src/components/RuleEditor/RuleEditor.test.tsx` | `RED-001: renders rule editor with empty form` | ✅ |
| 50 | Interface | the PDF layout notice appears | `src/components/RedactionPanel/RedactionPanel.test.tsx` | `RED-001: renders redaction mode` | ✅ |
| 51 | Theme | light, dark and system render correctly | `src/stores/settingsStore.test.ts` | `FE-THEME-001: store supports light, dark, and system preferences` | ⚠️ Caveat: store level; rendering is checked in `Header.test.tsx` FE-THEME-014/015 |
| 52 | Theme | the quick toggle switches themes | `src/components/Header/Header.test.tsx` | `FE-THEME-010: quick toggle changes light effective theme to dark` | ✅ |
| 53 | Theme | system follows OS changes | `src/components/Header/Header.test.tsx` | `FE-THEME-016: Header renders correct theme when OS preference changes` | ✅ |
| 54 | Theme | the choice persists | `src/components/Header/Header.test.tsx` | `FE-THEME-006: quick toggle persists theme via update_application_settings` | ✅ |
| 55 | Theme | an invalid value falls back to system | — | — | ❌ MISSING: `settingsService.test.ts` FE-THEME-007 shows the service passes an invalid value through; no store test asserts the fallback |
| 56 | Theme | changing theme does not alter document-processing results | `src/App.theme.test.tsx` | `FE-THEME-019: a redaction request is unchanged before and after a theme change` | ✅ |
| 57 | Detection | A reference-list name is detected | `src-tauri/tests/reference_lists.rs` | `a_job_redacts_the_values_of_an_imported_list_with_its_label` | ✅ |
| 58 | Detection | a label-context rule matches only after its keyword | — | — | ❌ MISSING: deferred (DEF-2); only the keyword window is built (D-119) |
| 59 | Detection | a `$1,250,000 project cost` is a candidate and `3 milestones` is not | — | — | ❌ MISSING: deferred (DEF-6, amount counter-example rule) |
| 60 | Detection | a date without schedule context is not redacted and a date inside the keyword window is | — | — | ❌ MISSING: deferred (DEF-1, schedule-context dates) |
| 61 | Detection | every built-in rule still validates unchanged under the extended schema | `src-tauri/src/presets.rs` | `every_preset_compiles` | ⚠️ Caveat: asserts every preset compiles, not validation against the extended rule schema |
| 62 | Review | A high-confidence match is preselected and can be deselected | — | — | ❌ MISSING: no preselection exists; D-121 says candidates are never pre-ticked (owner to reconcile with §62) |
| 63 | Review | a candidate match is unselected | — | — | ❌ MISSING |
| 64 | Review | a low-confidence OCR match is never preselected | — | — | ❌ MISSING |
| 65 | Review | evidence is absent from the default frontend result | — | — | ❌ MISSING: `MatchViewer.evidence.test.tsx` (`no Evidence button while the setting is off`) asserts it, but the file fails the test-suite spec §20 quality gates (no synthetic-data marker), so it is not counted |
| 66 | Modes | Exactly two redaction modes exist in Rust, TypeScript and the settings schema | — | — | ❌ MISSING: the Rust enum has two variants; no test asserts it across all three |
| 67 | Modes | a reversible labelled job writes a format 3 container with `recovery_mode = rehydration_capable` | `src-tauri/tests/rehydration_format_gate.rs` | `a_labelled_reversible_txt_job_is_rehydration_capable` | ✅ |
| 68 | Modes | a reversible `fixed` or `blank` job writes format 3 with `recovery_mode = standard` and still restores exactly | `src-tauri/src/recovery/mod.rs` | `a_standard_job_writes_format_three_without_a_mapping` | ⚠️ Caveat: asserts format 3 and `standard`; the exact restore is in rows 29–30 |
| 69 | Modes | a format 4 container records `rehydration.supported` with a reason when false | `src-tauri/src/recovery/mod.rs` | `a_legacy_container_upgrades_with_rehydration_unsupported` | ✅ |
| 70 | Modes | a version 2 container restores exactly and is refused for rehydration | `src-tauri/src/recovery/mod.rs` | `a_version_two_payload_claiming_ai_assisted_is_refused` | ⚠️ Caveat: asserts the refusal; exact restore of version 2 is not asserted here |
| 71 | Modes | rehydration is offered only on a hash mismatch, after the notice of 44.2.1, and only when supported | — | — | ❌ MISSING: `RecoveryDialog.rehydrate.test.tsx` (`an unedited document is restored exactly; no rehydration is attempted`) asserts it, but the file fails the test-suite spec §20 quality gates (no synthetic-data marker), so it is not counted |
| 72 | Original parts | A reversible DOCX job restores a pixel-redacted image and the cleared `docProps/core.xml` byte-identically by exact restore and by rehydration | `src-tauri/src/recovery/parts.rs` | `changed_images_and_properties_are_recorded_and_written_back` | ⚠️ Caveat: unit level, record and write-back; not driven through both restore paths |
| 73 | Original parts | a part changed after redaction is left and reported (43.4) | `src-tauri/src/recovery/parts.rs` | `a_part_changed_after_redaction_is_left_alone_and_reported` | ✅ |
| 74 | Verification counting | A hit inside a format-required structural name does not count as a residual match | `src-tauri/src/formats/mod.rs` | `format_required_names_are_not_content` | ✅ |
| 75 | Verification counting | a hit in content or in a real document property does (69, D-77) | `src-tauri/src/formats/mod.rs` | `content_in_attributes_is_still_scanned` | ⚠️ Caveat: covers content in attributes; a real document property is covered by row 37 for PDF |
| 76 | Page count | A PDF with a properties block counts only its pages (1) | `src-tauri/tests/page_count.rs` | `a_pdf_with_properties_counts_only_its_pages` | ✅ |
| 77 | Page count | a two-page PDF reports 2 | `src-tauri/tests/page_count.rs` | `a_multi_page_pdf_counts_its_pages` | ✅ |
| 78 | Page count | a text file reports 0 | `src-tauri/tests/page_count.rs` | `a_format_without_pages_reports_none` | ✅ |
| 79 | Restore destination | A bare restore file name is written beside the redacted document, not in the working directory (61.3) | `src-tauri/tests/restore_destination.rs` | `a_bare_restore_name_is_written_beside_the_redacted_document` | ✅ |
| 80 | Verification notice code | a format not rated for rehydration is reported as `NOTICE`, never `GENERAL` (70.1) | `src-tauri/tests/verification_notice_codes.rs` | `unrated_rehydration_format_is_a_notice_not_a_failed_step` | ✅ |
| 81 | Verification notice code | text that already looks like a tag (40.5) is reported as `NOTICE`, never `GENERAL` | `src-tauri/tests/verification_notice_codes.rs` | `existing_tag_text_is_a_notice_not_a_failed_step` | ✅ |
| 82 | Interface feedback and keyboard | Export and Verify state why they are disabled, for each gate state | — | — | ❌ MISSING: `ActionBar.blocked.test.tsx` (`explains each blocked state and none when export is allowed`) asserts it, but the file fails the test-suite spec §20 quality gates (no synthetic-data marker), so it is not counted |
| 83 | Interface feedback and keyboard | the rule tabs move, wrap and activate by keyboard | — | — | ❌ MISSING: `RulesPanel.keyboard.test.tsx` (`moves and activates with ArrowRight, wrapping from the last tab to the first`) asserts it, but the file fails the test-suite spec §20 quality gates (no synthetic-data marker), so it is not counted |
| 84 | Interface feedback and keyboard | a dialog holds focus, closes on Escape and returns focus | — | — | ❌ MISSING: `useModalBehaviour.test.tsx` (`returns focus to the control that opened it`) asserts it, but the file fails the test-suite spec §20 quality gates (no synthetic-data marker), so it is not counted |
| 85 | Interface feedback and keyboard | the preview note says detected values are hidden | — | — | ❌ MISSING: `DocumentPreview.hint.test.tsx` (`says detected values are hidden and undetected text is shown as written`) asserts it, but the file fails the test-suite spec §20 quality gates (no synthetic-data marker), so it is not counted |
| 86 | Interface feedback and keyboard | Settings lists planned features as disabled (6.6) | — | — | ❌ MISSING: `SettingsDialog.features.test.tsx` (`lists every registry entry as a disabled, unchecked, labelled switch while planned`) asserts it, but the file fails the test-suite spec §20 quality gates (no synthetic-data marker), so it is not counted |
| 87 | Relabelled tags | a returned tag with the job's prefix and an expected tag's number under another label is that tag's single Altered candidate (45.6, D-164) | `src-tauri/src/reconciliation/mod.rs` | `a_relabelled_tag_with_the_same_number_is_the_single_candidate` | ✅ |
| 88 | Relabelled tags | when a same-number tag exists, edit-distance candidates are not offered | `src-tauri/src/reconciliation/mod.rs` | `a_same_number_candidate_replaces_different_number_candidates` | ✅ |
| 89 | Relabelled tags | a different prefix, or a number written differently (`01` for `0001`), is not a candidate | `src-tauri/src/reconciliation/mod.rs` | `a_same_number_needs_the_same_prefix_and_the_exact_number` | ✅ |

---

## Summary

| Status | Count |
|--------|-------|
| ✅ Covered | 62 |
| ⚠️ Covered with caveat | 11 |
| ❌ Missing, not deferred | 13 |
| ❌ Missing, deferred (§72.1) | 3 |
| **Total** | **89** |

### Missing, not deferred

1. **Row 19:** a value found only in metadata is numbered after all body values.
2. **Row 18 caveat:** spreadsheet order (sheet, then row-major) and PowerPoint order (slide, then shape) are untested.
3. **Row 55:** the store's fallback from an invalid theme to system is not asserted.
4. **Rows 62–64:** preselection in review. No preselection exists in the code, and D-121 says candidates are never pre-ticked. The owner needs to settle whether §62 or D-121 holds.
5. **Row 66:** no test asserts exactly two modes across Rust, TypeScript and the settings schema.
6. **Rows 65, 71 and 82–86:** a test asserts the case, but its file fails the test-suite spec §20 quality gates (no synthetic-data marker: `TEST_`, `FAKE-` or `synthetic@example`). Bringing the file up to the gates would count the row. Rows 82–86 are keyboard, focus and disabled-state tests that hold no document data, so the owner may decide the synthetic-data check should not apply to them (`tools/audit_test_coverage.py`, `check_python_quality_gates`).

### Missing, deferred

Rows 58 (DEF-2), 59 (DEF-6) and 60 (DEF-1) test features §72.1 defers. Per
§72.1 they are not presented as supported, and they get tests when they are
built.

---

## Method

Tests were located by:
1. Listing every `#[test]` in `src-tauri/src` and `src-tauri/tests`, and every
   `it(`/`test(` title under `src/`
2. Matching each §62 case by name, then reading each test body to confirm it
   asserts the case
3. Recording the file path and function name where the assertion exists

This audit does **not** claim mutation testing. The script checks that the
cited test exists in the cited file; whether the test asserts the case was
checked by reading it, as above.
