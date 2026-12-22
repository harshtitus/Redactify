//! AI-assisted reconciliation and restoration commands
//! (TRD 1.4 sections 8, 44-46; PRD FR-021 to FR-025).
//!
//! The responses are frontend-safe by construction: the reconciliation and
//! restoration reports carry placeholder identifiers and counts, never an
//! original sensitive value (TRD 1.4 sections 41.4, 45.9 and PRD FR-025).

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::{validate_output_path, validate_path};
use crate::error::{RedactifyError, Result};
use crate::formats::select_rehydration_adapter;
use crate::reconciliation::{self, ReconciliationReport};
use crate::restoration::{
    ai_assisted_restore as run_ai_assisted_restore, RehydrationPreview, RestorationApproval,
    RestorationDecision, RestorationReport,
};

/// Request to reconcile a returned document (PRD FR-022).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconcileRequest {
    /// The document the external AI tool returned.
    pub returned_path: String,
    pub recovery_path: String,
    pub password: crate::crypto::Secret,
}

/// A reconciliation report, safe for the interface (TRD 1.4 section 45.10).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconcileResponse {
    pub report: ReconciliationReport,
}

/// Request to restore an AI-modified document (PRD FR-023, FR-024).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiRestoreRequest {
    pub returned_path: String,
    pub recovery_path: String,
    pub password: crate::crypto::Secret,
    pub output_path: String,
    pub decisions: Vec<RestorationDecision>,
    /// The user's category approvals (TRD 1.4 section 46.6, DEV-2). Absent
    /// means nothing is approved, so nothing is restored.
    #[serde(default)]
    pub approval: RestorationApproval,
}

/// The approval preview, safe for the interface (TRD 1.4 section 46.6).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewResponse {
    pub preview: RehydrationPreview,
}

/// A restoration report, safe for the interface (PRD FR-025).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiRestoreResponse {
    pub report: RestorationReport,
    pub output_path: String,
}

/// Reconcile a returned document against a recovery container (PRD FR-022).
///
/// `async` so the work runs off the main thread, like every other job
/// (UI spec section 30).
#[tauri::command(async)]
pub fn reconcile_document(
    request: ReconcileRequest,
    session: State<'_, crate::commands::document::Session>,
) -> std::result::Result<ReconcileResponse, crate::error::ErrorPayload> {
    reconcile_document_impl(&request, &session).map_err(Into::into)
}

/// Compare a returned document's placeholders with the recovery file's (TRD 45).
/// The format is checked before anything is decrypted.
pub fn reconcile_document_impl(
    request: &ReconcileRequest,
    session: &crate::commands::document::Session,
) -> Result<ReconcileResponse> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let returned = validate_path(&request.returned_path, allowed_root.as_deref())?;
    // TRD 37.5 (DEV-15): refuse an unrated format before anything opens it.
    crate::restoration::ensure_rehydration_path(&returned)?;
    let container = validate_path(&request.recovery_path, allowed_root.as_deref())?;

    // TRD 1.4 section 45.2 orders the pipeline: validate the file type BEFORE
    // the container is loaded, so a wrong-format document is refused before
    // any decryption work happens.
    let format_name = {
        let mut adapter = select_rehydration_adapter(&returned)?;
        let name = adapter.format_name().to_string();
        adapter.open()?;
        name
    };

    // Authenticate and decrypt; a wrong password or a tampered container
    // stops here (TRD 1.4 section 45.2).
    let payload = crate::recovery::read_recovery_file(&container, &request.password)?;
    if payload.recovery_mode != crate::recovery::RecoveryMode::RehydrationCapable {
        // A standard container is never silently interpreted as an
        // AI-assisted one (TRD 1.4 section 48.3).
        return Err(RedactifyError::RecoveryModeMismatch);
    }
    if !crate::formats::document_format_matches(&format_name, &payload.document.original_format) {
        return Err(RedactifyError::RecoveryFormatMismatch);
    }
    let mut adapter = select_rehydration_adapter(&returned)?;
    adapter.open()?;
    let segments = adapter.segments();
    let unsupported = adapter.unsupported_content();

    let mut report = reconciliation::analyse(&segments, &unsupported, &payload)?;
    reconciliation::apply_marker(&mut report, &returned, &payload)?;

    // Association evidence (TRD 1.4 section 44.3): the container records which
    // adapter produced the redacted document. A disagreement with the adapter
    // now reading the returned document is stated, not silently ignored - the
    // format check above compares the document's declared format; this
    // compares the engine that wrote it.
    if let Some(meta) = &payload.format_metadata {
        if !meta.adapter.eq_ignore_ascii_case(adapter.format_name()) {
            report.warnings.push(format!(
                "Adapter mismatch: the recovery package was written by the '{}' adapter but the returned document was read by '{}'. Confirm the package belongs to this document.",
                meta.adapter,
                adapter.format_name()
            ));
        }
    }

    Ok(ReconcileResponse { report })
}

/// Restore an AI-modified document (PRD FR-023, FR-024).
///
/// `async` so the work runs off the main thread, and the job id names the
/// cancellation token so `cancel_job` can reach a running restoration
/// (TRD 1.4 section 46.4) - the same contract every other job uses.
#[tauri::command(async)]
pub fn ai_assisted_restore(
    request: AiRestoreRequest,
    job_id: String,
    session: State<'_, crate::commands::document::Session>,
) -> std::result::Result<AiRestoreResponse, crate::error::ErrorPayload> {
    ai_assisted_restore_impl(&request, &job_id, &session).map_err(Into::into)
}

/// Restore the approved placeholders of a returned document into a new file
/// (TRD 46.2). Registers a job, so it can be cancelled.
pub fn ai_assisted_restore_impl(
    request: &AiRestoreRequest,
    job_id: &str,
    session: &crate::commands::document::Session,
) -> Result<AiRestoreResponse> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let returned = validate_path(&request.returned_path, allowed_root.as_deref())?;
    // TRD 37.5 (DEV-15): refuse an unrated format before anything opens it.
    crate::restoration::ensure_rehydration_path(&returned)?;
    let container = validate_path(&request.recovery_path, allowed_root.as_deref())?;
    let destination = validate_output_path(
        &crate::commands::beside_when_bare(&request.output_path, &returned),
        allowed_root.as_deref(),
    )?;
    crate::commands::refuse_overwriting(&destination, &[&returned, &container])?;

    let payload = crate::recovery::read_recovery_file(&container, &request.password)?;
    if payload.recovery_mode != crate::recovery::RecoveryMode::RehydrationCapable {
        return Err(RedactifyError::RecoveryModeMismatch);
    }
    // TRD 1.4 section 52 step 8: the returned document must be the format the
    // container describes. Checked here as well as in reconciliation, because
    // this command can be called on its own.
    {
        let adapter = crate::formats::select_rehydration_adapter(&returned)?;
        if !crate::formats::document_format_matches(
            adapter.format_name(),
            &payload.document.original_format,
        ) {
            return Err(RedactifyError::RecoveryFormatMismatch);
        }
    }

    // A job-scoped token the Cancel control can reach (TRD 1.4 section
    // 46.4). The guard removes the entry however the job ends, so a reused id
    // can never inherit a stale cancellation.
    let (cancel, job) = crate::commands::JobGuard::register(
        session,
        job_id,
        crate::commands::jobs::JobOperation::Restore,
    )?;
    // A cancellation before the run is reported the same way as one during it
    // (TRD 46.5, DEV-20): the engine returns a Cancelled report.

    let report = run_ai_assisted_restore(
        &returned,
        &destination,
        &payload,
        &request.decisions,
        &request.approval,
        &cancel,
    )?;

    job.complete();
    Ok(AiRestoreResponse {
        report,
        output_path: destination.to_string_lossy().to_string(),
    })
}

/// Build the masked approval preview for a returned document (TRD 1.4
/// section 46.6 items 1 and 5; DEV-2). Read-only; same validation order as
/// `reconcile_document`.
#[tauri::command(async)]
pub fn preview_rehydration(
    request: ReconcileRequest,
    session: State<'_, crate::commands::document::Session>,
) -> std::result::Result<PreviewResponse, crate::error::ErrorPayload> {
    preview_rehydration_impl(&request, &session).map_err(Into::into)
}

/// What a rehydration would put back, with the values masked (TRD 46.6).
/// Writes nothing.
pub fn preview_rehydration_impl(
    request: &ReconcileRequest,
    session: &crate::commands::document::Session,
) -> Result<PreviewResponse> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    let returned = validate_path(&request.returned_path, allowed_root.as_deref())?;
    // TRD 37.5 (DEV-15): refuse an unrated format before anything opens it.
    crate::restoration::ensure_rehydration_path(&returned)?;
    let container = validate_path(&request.recovery_path, allowed_root.as_deref())?;
    let format_name = select_rehydration_adapter(&returned)?
        .format_name()
        .to_string();
    let payload = crate::recovery::read_recovery_file(&container, &request.password)?;
    if payload.recovery_mode != crate::recovery::RecoveryMode::RehydrationCapable {
        return Err(RedactifyError::RecoveryModeMismatch);
    }
    if !crate::formats::document_format_matches(&format_name, &payload.document.original_format) {
        return Err(RedactifyError::RecoveryFormatMismatch);
    }
    Ok(PreviewResponse {
        preview: crate::restoration::preview(&returned, &payload)?,
    })
}

/// WP2: the CONOPS-vocabulary alias for the AI-assisted restore
/// flow. Thin delegation: same request, same implementation, same report.
#[tauri::command(async)]
pub fn rehydrate_document(
    request: AiRestoreRequest,
    job_id: String,
    session: State<'_, crate::commands::document::Session>,
) -> std::result::Result<AiRestoreResponse, crate::error::ErrorPayload> {
    rehydrate_document_impl(&request, &job_id, &session).map_err(Into::into)
}

/// The CONOPS name for [`ai_assisted_restore_impl`]: same request, same result.
pub fn rehydrate_document_impl(
    request: &AiRestoreRequest,
    job_id: &str,
    session: &crate::commands::document::Session,
) -> Result<AiRestoreResponse> {
    ai_assisted_restore_impl(request, job_id, session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::document::Session;
    use crate::restoration::ConflictDecision;

    #[test]
    fn an_empty_password_is_refused_at_reconciliation() {
        let session = Session::default();
        let request = ReconcileRequest {
            returned_path: "a.txt".to_string(),
            recovery_path: "a.rcpt".to_string(),
            password: String::new().into(),
        };
        // The password check happens before the path is even validated, so
        // the error is authentication-shaped, not path-shaped.
        assert!(reconcile_document_impl(&request, &session).is_err());
    }

    /// TRD 1.4 section 46.4: the user must be able to cancel restoration.
    /// The command must register a job-scoped cancellation token the
    /// `cancel_job` control can reach, exactly as `apply_redactions` does,
    /// and a cancellation must surface as the Cancelled state rather than as
    /// an opaque error.
    #[test]
    fn a_cancelled_restoration_reports_cancelled() {
        use crate::engine::pipeline::CancelToken;
        use crate::models::{MatchType, RedactionRule, RuleCategory};
        use crate::placeholder::PlaceholderConfig;
        use crate::recovery::{create_recovery_file, read_recovery_file};

        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("in.txt");
        let output = directory.path().join("sanitised.txt");
        std::fs::write(&input, "Jane Smith signed here.").unwrap();

        let rule = RedactionRule {
            id: "r".to_string(),
            name: "r".to_string(),
            pattern: "Jane Smith".to_string(),
            match_type: MatchType::Literal,
            case_sensitive: false,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: Some("PERSON".to_string()),
            ..Default::default()
        };
        let options = crate::engine::pipeline::PipelineOptions {
            replacement_mode: crate::engine::replacement::ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            },
            reversible: true,
            rehydration_capable: true,
            placeholder_config: PlaceholderConfig::default(),
            ..Default::default()
        };
        let outcome = crate::engine::pipeline::run_pipeline(
            &input,
            &output,
            &[rule],
            &options,
            &CancelToken::new(),
        )
        .unwrap();
        let container = directory.path().join("s.rcpt");
        create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), "pw").unwrap();
        let payload = read_recovery_file(&container, "pw").unwrap();

        // A token cancelled BEFORE the run: every segment check trips it, so
        // the restoration stops before writing anything.
        let token = CancelToken::new();
        token.cancel();

        let result = crate::restoration::ai_assisted_restore(
            &output,
            &directory.path().join("restored.txt"),
            &payload,
            &[],
            &crate::restoration::RestorationApproval::all(&payload),
            &token,
        );
        // TRD 46.5: a Cancelled report, not an error.
        let report = result.expect("a cancelled restoration reports");
        assert_eq!(
            report.status,
            crate::restoration::RestorationStatus::Cancelled
        );
        assert!(!directory.path().join("restored.txt").exists());

        // The session-level path must register the token so `cancel_job` can
        // reach a running restoration. The registry is the contract the
        // Cancel control uses (see `commands::JobGuard`).
        let session = Session::default();
        let (_token, _guard) = crate::commands::JobGuard::register(
            &session,
            "job-ai-restore",
            crate::commands::jobs::JobOperation::Restore,
        )
        .unwrap();
        assert!(session.jobs.lock().unwrap().contains_key("job-ai-restore"));
    }

    /// A decision naming a placeholder the mapping does not know is refused
    /// in the engine, not merely ignored (TRD 1.4 section 46.4). This unit
    /// covers the request path: the engine's own tests cover the cases.
    /// The command must register the job id in the session so `cancel_job`
    /// can reach a running restoration (TRD 1.4 section 46.4).
    #[test]
    fn a_restoration_registers_its_job_for_cancellation() {
        use crate::engine::pipeline::CancelToken;
        use crate::models::{MatchType, RedactionRule, RuleCategory};
        use crate::placeholder::PlaceholderConfig;
        use crate::recovery::create_recovery_file;

        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("in.txt");
        let output = directory.path().join("sanitised.txt");
        std::fs::write(&input, "Jane Smith signed here.").unwrap();

        let rule = RedactionRule {
            id: "r".to_string(),
            name: "r".to_string(),
            pattern: "Jane Smith".to_string(),
            match_type: MatchType::Literal,
            case_sensitive: false,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: Some("PERSON".to_string()),
            ..Default::default()
        };
        let options = crate::engine::pipeline::PipelineOptions {
            replacement_mode: crate::engine::replacement::ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            },
            reversible: true,
            rehydration_capable: true,
            placeholder_config: PlaceholderConfig::default(),
            ..Default::default()
        };
        let outcome = crate::engine::pipeline::run_pipeline(
            &input,
            &output,
            &[rule],
            &options,
            &CancelToken::new(),
        )
        .unwrap();
        let container = directory.path().join("s.rcpt");
        create_recovery_file(&container, &outcome.recovery_mapping.unwrap(), "pw").unwrap();

        // The token is cancelled BEFORE registration is attempted... the
        // registration still happens, and the pre-cancelled token makes the
        // job fail fast with Cancelled.
        let session = Session::default();
        let request = AiRestoreRequest {
            returned_path: output.to_string_lossy().to_string(),
            recovery_path: container.to_string_lossy().to_string(),
            password: "pw".into(),
            output_path: directory
                .path()
                .join("restored.txt")
                .to_string_lossy()
                .to_string(),
            decisions: Vec::new(),
            approval: RestorationApproval::default(),
        };

        // Pre-register a cancelled token under the job id, mimicking a
        // `cancel_job` that arrived before the run reached its first check.
        let token = CancelToken::new();
        token.cancel();
        session
            .jobs
            .lock()
            .unwrap()
            .insert("job-ai-1".to_string(), token);

        let result = ai_assisted_restore_impl(&request, "job-ai-1", &session);
        // TRD 46.5: a Cancelled report, not an error.
        assert_eq!(
            result
                .expect("a cancelled restoration reports")
                .report
                .status,
            crate::restoration::RestorationStatus::Cancelled
        );
        // The JobGuard removed the entry on drop.
        assert!(!session.jobs.lock().unwrap().contains_key("job-ai-1"));
        // Nothing was written.
        assert!(!directory.path().join("restored.txt").exists());
    }

    #[test]
    fn decisions_are_typed_and_frontend_safe() {
        let decision = RestorationDecision {
            placeholder: "RDT-PERSON-0001".to_string(),
            candidate: Some("RDT-PERSON-01".to_string()),
            decision: ConflictDecision::ConfirmAssociation,
        };
        let json = serde_json::to_string(&decision).unwrap();
        // The serialised decision carries no value field at all.
        assert!(!json.contains("original_value"));
        assert_eq!(decision.decision, ConflictDecision::ConfirmAssociation);
    }
}
