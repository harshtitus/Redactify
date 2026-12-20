//! The application service: the typed operations every interface shares.
//!
//! The React GUI reaches these through the thin Tauri command wrappers in
//! `crate::commands`; the wrappers add nothing but the IPC boundary (payload
//! deserialisation and the error mapping into `ErrorPayload`). Any future
//! interface — a CLI, a local API — calls these functions directly, so a bug
//! fix here benefits every interface and the engine can be driven without
//! launching the GUI.
//!
//! Layer responsibilities (the four-layer architecture):
//!
//! | Layer | Code |
//! |---|---|
//! | Application service (here) | request validation, permissions, typed results |
//! | Job orchestration | `crate::engine::pipeline` (progress, `CancelToken`, isolation) |
//! | Redaction engine | `crate::engine` (matching, overlap, replacement) |
//! | Format adapters | `crate::formats` |
//! | Verification engine | `crate::verification` |
//! | Recovery subsystem | `crate::crypto` + `crate::recovery` |
//!
//! The names are the IPC specification's names (TRD section 8), so a command's
//! service function and its Tauri wrapper always correspond one to one. Each
//! function takes `&Session`, which holds the authorised root, the active rule
//! set, the in-flight jobs and the recovery mappings; a CLI or API would own
//! exactly the same session state, so the permission model transfers unchanged.
//!
//! Nothing here depends on Tauri types: every function takes plain, owned or
//! borrowed values and returns `Result<T>`.

pub use crate::commands::document::{
    analyse_document_impl as analyse_document, close_document_impl as close_document,
    get_document_preview_impl as get_document_preview, open_document_impl as open_document,
    read_original_docx_impl as read_original_docx, DocumentPreview, OpenDocument, Session,
};
pub use crate::commands::recovery::{
    create_recovery_file_impl as create_recovery_file, restore_document_impl as restore_document,
    RestoreRequest, RestoreResponse,
};
pub use crate::commands::redaction::{
    apply_redactions_impl as apply_redactions,
    build_redacted_preview_impl as build_redacted_preview, cancel_job_impl as cancel_job,
    render_redacted_page_impl as render_redacted_page,
    save_redacted_document_impl as save_redacted_document, scan_document_impl as scan_document,
    RedactionRequest, RedactionResponse, ScanResult,
};
pub use crate::commands::regions::{
    clear_manual_regions_impl as clear_manual_regions,
    render_page_preview_impl as render_page_preview, set_manual_regions_impl as set_manual_regions,
};
pub use crate::commands::rules::{
    add_rule_impl as add_rule, list_custom_presets_impl as list_custom_presets,
    list_rules_impl as list_rules, load_presets_impl as load_presets,
    save_custom_preset_impl as save_custom_preset, set_rules_impl as set_rules,
    validate_rule_impl as validate_rule, RuleValidation,
};
pub use crate::commands::settings::{
    get_application_settings_impl as get_application_settings, update_application_settings_impl,
    ApplicationSettings,
};
pub use crate::commands::verification::verify_redaction_impl as verify_redaction;
pub use crate::formats::regions::PagePreview;
pub use crate::models::Settings;
