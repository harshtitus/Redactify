//! Redactify core library.
//!
//! Layering (TRD section 3.1; the four-layer architecture is documented in
//! `docs/ARCHITECTURE.md`):
//!
//! ```text
//!   React frontend            (future CLI / local API use the same service)
//!        |  typed Tauri IPC
//!   commands/      <- Tauri wrappers: payload <-> service call, error mapping
//!        |
//!   service/       <- application service: validation, permissions, dispatch
//!        |
//!   engine/        <- format-independent matching and redaction
//!   formats/       <- one adapter per document format
//!   crypto/        <- AES-256-GCM + Argon2id
//!   recovery/      <- encrypted recovery container
//!   verification/  <- re-open the output and re-run the rules
//! ```
//!
//! Security invariants enforced throughout:
//!
//! * No network access. Nothing in this crate links an HTTP client.
//! * Cryptographic primitives come from `aes-gcm` and `argon2`, never
//!   hand-rolled (PRD SEC-012).
//! * Matched values never reach a log, an error message or the frontend.
//! * Every path arriving over IPC is checked for `..` and NUL bytes before it is
//!   opened (PRD SEC-029), and must lie in the folder the user chose through
//!   the native picker (`choose_work_folder`, D-179). With no folder chosen,
//!   every path is refused.

#[cfg(test)]
mod ai_assisted_e2e;
pub mod commands;
pub mod crypto;
pub mod engine;
pub mod error;
pub mod formats;
#[cfg(test)]
mod labelled_e2e;
#[cfg(test)]
mod test_inputs;

pub mod models;
pub mod placeholder;
pub mod preset_words;
pub mod presets;
pub mod reconciliation;
pub mod recovery;
pub mod restoration;
pub mod service;
pub mod storage;
pub mod verification;

pub use error::{RedactifyError, Result};

/// Start the Tauri application.
///
/// Registers the dialog plugin, which is the only plugin granted to the
/// frontend, and every command the UI is allowed to call. Nothing else is
/// exposed (PRD SEC-027).
pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // The session holds the open document, the active rules, the custom
        // presets and the cancellation tokens. Without `manage` every command
        // that takes `State<'_, Session>` fails at runtime with "state not
        // managed", so this is what makes the command layer reachable at all.
        .manage(commands::document::Session::default())
        // Job progress goes to the frontend as `job-progress` events (TRD 21).
        .setup(|app| {
            use tauri::{Emitter, Manager};
            let handle = app.handle().clone();
            let session = app.state::<commands::document::Session>();
            if let Ok(mut sink) = session.progress_sink.lock() {
                *sink = Some(std::sync::Arc::new(
                    move |status: &commands::jobs::JobStatus| {
                        let _ = handle.emit(commands::jobs::PROGRESS_EVENT, status);
                    },
                ));
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::document::open_document,
            commands::document::choose_work_folder,
            commands::document::get_work_folder,
            commands::document::close_document,
            commands::document::analyse_document,
            commands::document::get_document_preview,
            commands::document::read_original_docx,
            commands::redaction::build_redacted_preview,
            commands::redaction::render_redacted_page,
            commands::candidates::scan_candidates,
            commands::reference::import_reference_list,
            commands::reference::clear_reference_list,
            commands::reference::list_reference_lists,
            commands::regions::set_manual_regions,
            commands::regions::clear_manual_regions,
            commands::regions::render_page_preview,
            commands::rules::add_rule,
            commands::rules::validate_rule,
            commands::rules::suggest_label,
            commands::rules::set_rules,
            commands::rules::list_rules,
            commands::rules::load_presets,
            commands::rules::open_presets_folder,
            commands::rules::save_custom_preset,
            commands::rules::list_custom_presets,
            commands::rules::delete_custom_preset,
            commands::rules::rename_custom_preset,
            commands::rules::import_custom_preset,
            commands::rules::export_custom_preset,
            commands::redaction::scan_document,
            commands::redaction::get_match_evidence,
            commands::redaction::apply_redactions,
            commands::redaction::cancel_job,
            commands::redaction::save_redacted_document,
            commands::recovery::create_recovery_file,
            commands::recovery::restore_document,
            commands::recovery::check_restore_match,
            commands::recovery::upgrade_recovery_file,
            commands::recovery::recovery_v4_writer_enabled,
            commands::ai_assisted::reconcile_document,
            commands::ai_assisted::preview_rehydration,
            commands::ai_assisted::ai_assisted_restore,
            commands::ai_assisted::rehydrate_document,
            commands::verification::verify_redaction,
            commands::settings::get_application_settings,
            commands::settings::update_application_settings,
            commands::jobs::get_job_status,
            commands::jobs::list_jobs,
            commands::rules::inspect_preset_file,
            commands::rules::trust_preset_file,
            commands::rules::untrust_preset_hash,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Redactify application");
}
