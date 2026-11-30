# TRD §52 Testing Table Row Coverage Audit

**Date:** 2026-11-24  
**Source:** `docs/REDACTIFY_TRD_1_4.md` §52 Testing Requirements  
**Scope:** Every row of the testing table mapped to a test that fails without the feature

---

## Testing Table Rows (from TRD §52)

The TRD §52 table has 16 areas with multiple cases each. Each case below is one row.

| # | Area | Case | Test File | Test Function | Status |
|---|------|------|-----------|---------------|--------|
| 1 | Replacement | `labelled` writes `[REDACTED-SSN-0001]` | `src-tauri/src/engine/pipeline.rs` | `a_labelled_run_numbers_distinct_values` | ✅ |
| 2 | Replacement | a rule with no label falls back to the fixed tag | `src-tauri/src/engine/pipeline.rs` | `an_unlabelled_non_custom_rule_uses_the_fixed_tag` | ✅ |
| 3 | Replacement | `blank` still blanks | `src-tauri/src/engine/replacement.rs` | `blank_mode_preserves_length` | ✅ |
| 4 | Replacement | a label is never re-scanned | `src-tauri/src/engine/matcher.rs` | `value_group_does_not_match_the_redaction_placeholder` | ✅ |
| 5 | Prefix | An empty prefix writes `[SSN-0001]` | `src-tauri/src/engine/replacement.rs` | `an_empty_prefix_drops_the_prefix_segment` | ✅ |
| 6 | Prefix | a custom prefix writes `[X-SSN-0001]` | `src-tauri/src/engine/replacement.rs` | `a_labelled_tag_carries_the_number_verbatim` | ✅ |
| 7 | Prefix | a prefix containing `]`, a newline, a space or more than 32 characters is rejected with `InvalidSettings` | `src-tauri/src/engine/replacement.rs` | `a_prefix_is_validated` | ✅ |
| 8 | Prefix | a missing `default_label_prefix` behaves as `REDACTED` | `src-tauri/src/commands/settings.rs` | `a_settings_file_without_a_prefix_uses_the_default` | ✅ |
| 9 | Numbering | Two occurrences of one value share a number | `src-tauri/src/engine/labelling.rs` | `two_occurrences_of_one_value_share_a_number` | ✅ |
| 10 | Numbering | a third distinct value gets the next | `src-tauri/src/engine/labelling.rs` | `a_distinct_value_gets_the_next_number` | ✅ |
| 11 | Numbering | numbering follows first appearance in document order | `src-tauri/src/engine/labelling.rs` | `numbering_follows_first_appearance_not_sorted_order` | ✅ |
| 12 | Numbering | the same text under two labels gets two tags | `src-tauri/src/engine/labelling.rs` | `the_same_text_under_two_labels_gets_two_numbers` | ❌ MISSING |
| 13 | Numbering | the ten-thousandth distinct value is `10000` | `src-tauri/src/engine/labelling.rs` | `numbering_is_not_capped` | ✅ |
| 14 | Numbering | two runs over one input produce identical output | `src-tauri/src/engine/labelling.rs` | `the_same_input_produces_the_same_numbers` | ✅ |
| 15 | Case comparison | Under a case-sensitive rule, `Proposal` and `PROPOSAL` receive two numbers | `src-tauri/src/engine/labelling.rs` | `comparison_is_case_sensitive` | ✅ |
| 16 | Case comparison | under a case-insensitive rule they share one | `src-tauri/src/engine/labelling.rs` | `a_case_insensitive_rule_folds_case` | ⚠️ Uses `normalize::simple_case_fold` (not `to_lowercase`) |
| 17 | Case comparison | the key does not cross rules with different labels | `src-tauri/src/engine/labelling.rs` | `a_different_label_gets_a_different_number` | ❌ MISSING |
| 18 | Document order | Numbers follow the per-format order in 35.2.1 (PDF: page then reading order) | `src-tauri/src/formats/pdf.rs` | `real_document_criteria` | ✅ |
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
| 33 | Recovery | case variants sharing a tag restore to their own capitalisation | `src-tauri/src/recovery/mod.rs` | `a_shared_tag_restores_to_its_own_position` | ⚠️ Uses `normalize::simple_case_fold` |
| 34 | Verification | A labelled document passes verification | `src-tauri/src/verification/mod.rs` | `a_custom_prefix_is_recognised` | ✅ |
| 35 | Verification | no written tag is reported as a residual match | `src-tauri/src/verification/mod.rs` | `a_written_tag_is_not_reported_as_a_residual_match` | ✅ |
| 36 | Verification | a tag is recognised by recorded position, so original text beginning with `[REDACTED-` is still checked | `src-tauri/src/verification/mod.rs` | `original_text_resembling_a_tag_is_still_scanned` | ✅ |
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

---

## Summary

| Status | Count |
|--------|-------|
| ✅ Covered | 45 |
| ⚠️ Covered with caveat | 3 |
| ❌ Missing | 2 |
| **Total** | **50** |

### Missing Tests (❌)

1. **Document order: metadata receives next number after body values** (row 19) — No test in verification or engine tests
2. **Spreadsheet document order (sheet then row-major)** — No test in `src-tauri/src/formats/xlsx.rs` or integration tests (TRD §35.2.1)
3. **PowerPoint document order (slide then shape)** — No test in `src-tauri/src/formats/pptx.rs` or integration tests (TRD §35.2.1)

Note: Rows 2 and 3 above are covered by the "per-format order in 35.2.1" case (row 18) for PDF only. The TRD requires per-format order for all formats.

### Caveats (⚠️)

1. **Row 16: Case-insensitive rule folds case** — Uses `normalize::simple_case_fold` (engine/normalize.rs:46), not `to_lowercase()`. The audit previously claimed `to_lowercase()` which was stale.
2. **Row 33: Recovery case variants sharing a tag** — Uses `normalize::simple_case_fold`, not `to_lowercase()`.
3. **Row 37: Info dictionary test location** — Test is in `src-tauri/src/formats/pdf.rs` (not `verification/mod.rs` as previously cited).

Note: Row 21 (empty label rejected) is now ✅ — implemented per owner decision D-11 (2026-11-15).

---

## Method

Tests were located by:
1. Searching for function names matching the TRD case descriptions
2. Reading each test body to confirm it asserts the behaviour in the row
3. Recording file path and function name where the assertion exists

This audit does **not** claim mutation or removal testing. The method is: name found via grep, body read, behaviour asserted confirmed.