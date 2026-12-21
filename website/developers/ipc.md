---
title: "Commands between the interface and the engine"
description: "The groups of Tauri commands Redactify's React interface calls on its Rust engine."
---

# Commands (IPC)

The React interface calls the Rust core through Tauri commands only. It gets no
filesystem or network permission: paths travel as strings and are validated in
Rust before any access. Errors return a code and a safe message, never document
content or paths.

| Group | Commands |
|---|---|
| Document | `open_document`, `analyse_document`, `close_document`, `get_document_preview`, `read_original_docx`, `build_redacted_preview`, `render_redacted_page` |
| Rules and presets | `validate_rule`, `add_rule`, `set_rules`, `list_rules`, `load_presets`, `open_presets_folder`, `*_custom_preset`, `inspect_preset_file`, `trust_preset_file`, `untrust_preset_hash`, `suggest_label`, `scan_candidates` |
| Reference lists | `import_reference_list`, `clear_reference_list`, `list_reference_lists`, `get_match_evidence` |
| Redaction jobs | `scan_document`, `apply_redactions`, `cancel_job`, `get_job_status`, `list_jobs`, `save_redacted_document`, `verify_redaction` |
| Drawn boxes | `set_manual_regions`, `clear_manual_regions`, `render_page_preview` |
| Recovery | `create_recovery_file`, `restore_document`, `check_restore_match`, `upgrade_recovery_file`, `recovery_v4_writer_enabled` |
| AI-assisted restore | `reconcile_document`, `preview_rehydration`, `ai_assisted_restore` (alias `rehydrate_document`) |
| Settings | `get_application_settings`, `update_application_settings` |

`src-tauri/src/lib.rs` is the authority on which commands are registered.
Request and response fields, errors and what sensitive data crosses, per
command:
[`docs/IPC_SPEC.md`](https://github.com/harshtitus/Redactify/blob/main/docs/IPC_SPEC.md).
