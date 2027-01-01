//! Verification commands (TRD section 8).

use tauri::State;

use crate::commands::document::Session;
use crate::commands::validate_path;
use crate::error::{RedactifyError, Result};
use crate::formats::FormatOptions;
use crate::models::VerificationReport;

/// Re-open an exported document and re-run the active rules (TRD section 69).
///
/// A document is only reported as verified when nothing remains. The report is
/// never manufactured from the redaction step's own success flag.
///
/// `async` so the work runs off the main thread, or `cancel_job` could never be
/// delivered while the verification it cancels is still running (TRD §22).
#[tauri::command(async)]
pub fn verify_redaction(
    path: String,
    job_id: String,
    session: State<'_, Session>,
) -> std::result::Result<VerificationReport, crate::error::ErrorPayload> {
    verify_redaction_impl(&path, &job_id, &session).map_err(Into::into)
}

/// Re-open a saved document and re-run the active rules over it (TRD 69).
pub fn verify_redaction_impl(
    path: &str,
    job_id: &str,
    session: &Session,
) -> Result<VerificationReport> {
    let (cancel, job) = crate::commands::JobGuard::register(
        session,
        job_id,
        crate::commands::jobs::JobOperation::Verify,
    )?;

    cancel.check()?;

    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let resolved = validate_path(path, allowed_root.as_deref())?;

    // Session rules plus job-scoped reference-list rules (DEF-3, TRD 10.1).
    let rules = crate::commands::reference::active_rules(session)?;

    // The tags this job wrote, so verification recognises them by what was
    // recorded rather than by a textual prefix (TRD section 38.1.1.2). A
    // document verified without a prior redaction in this session has none,
    // which is correct: nothing is then excluded from the scan.
    let written = session
        .written_tags
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .get(&resolved.to_string_lossy().to_string())
        .cloned()
        .unwrap_or_default();

    cancel.check()?;

    let report = crate::verification::verify_output_with(
        &resolved,
        &rules,
        &written,
        FormatOptions::default(),
        true,
        &cancel,
    )?;
    let mut report = report;
    // F34: the boxes the job that wrote this output applied, checked again.
    let regions = session
        .written_regions
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .get(&resolved.to_string_lossy().to_string())
        .cloned()
        .unwrap_or_default();
    crate::formats::regions::add_output_check(&mut report, &resolved, &regions)?;
    job.complete();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::verify_redaction_impl;
    use crate::commands::document::Session;
    use crate::models::{MatchType, RedactionRule, RuleCategory};

    #[test]
    fn residual_content_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "The SECRET code").unwrap();

        let rule = RedactionRule {
            id: "s".to_string(),
            name: "s".to_string(),
            pattern: "SECRET".to_string(),
            match_type: MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        };

        let report = crate::verification::verify_output(&path, &[rule], &[]).expect("verify");
        assert!(!report.passed);
        assert_eq!(report.remaining_matches, 1);
    }

    /// F34: re-verifying an output re-runs the drawn-box check the job ran,
    /// so a box that still holds content cannot turn into a pass.
    #[test]
    fn re_verifying_keeps_the_drawn_box_check() {
        let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let path = dir.path().join("out.png");
        image::RgbImage::from_pixel(20, 20, image::Rgb([255, 255, 255]))
            .save(&path)
            .unwrap();
        let session = Session::in_temp();
        let key =
            crate::commands::validate_path(&path.to_string_lossy(), Some(&std::env::temp_dir()))
                .unwrap()
                .to_string_lossy()
                .to_string();
        let region = crate::models::Region {
            page: 1,
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        };
        session
            .written_regions
            .lock()
            .unwrap()
            .insert(key, vec![region]);

        let report = verify_redaction_impl(&path.to_string_lossy(), "job-f34", &session)
            .expect("verify runs");
        assert!(!report.passed, "{report:?}");
    }

    fn rule(pattern: &str) -> RedactionRule {
        RedactionRule {
            id: "r".to_string(),
            name: "r".to_string(),
            pattern: pattern.to_string(),
            match_type: crate::models::MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        }
    }

    /// Verification belongs to the exact output it re-opens: the tags a job
    /// wrote are recognised only for the output that job produced. Tags
    /// recorded for a different file must not exempt that file's content, or
    /// a second, different output would inherit the first job's clean verdict.
    #[test]
    fn a_tag_written_for_another_output_is_not_exempted() {
        let dir = tempfile::tempdir().unwrap();
        // Resolved, as the app resolves paths: the temp folder is a short 8.3 name on
        // CI's Windows machines and a symlink on macOS.
        let root = dunce::canonicalize(dir.path()).unwrap();
        let output = root.join("out.txt");
        std::fs::write(&output, "[REDACTED-NAME-0001]").unwrap();

        let session = Session::default();
        *session.rules.lock().unwrap() = vec![rule("NAME")];
        // The first job wrote this tag -- but into a DIFFERENT output. The
        // map is built before it is assigned: `*map.lock() = f(map.lock())`
        // would lock the same non-reentrant mutex twice and deadlock.
        let other_output = root.join("first.txt").to_string_lossy().to_string();
        *session.written_tags.lock().unwrap() = insert_tags(
            std::collections::HashMap::new(),
            other_output,
            "[REDACTED-NAME-0001]",
        );
        *session.allowed_root.lock().unwrap() = Some(root);

        let report = verify_redaction_impl(&output.to_string_lossy(), "job-1", &session).unwrap();
        assert_eq!(
            report.remaining_matches, 1,
            "the tag text is residual here: this output's job wrote no tags"
        );
        assert!(!report.passed);

        // The same content IS exempted when the tags were recorded for this
        // exact output.
        let this_output = output.to_string_lossy().to_string();
        *session.written_tags.lock().unwrap() = insert_tags(
            std::collections::HashMap::new(),
            this_output,
            "[REDACTED-NAME-0001]",
        );
        let report = verify_redaction_impl(&output.to_string_lossy(), "job-2", &session).unwrap();
        assert_eq!(report.remaining_matches, 0);
    }

    /// Verification runs the rules the session holds NOW, not the rules the
    /// conversion ran. A rule added after the job must still fail the output
    /// it matches, and a rule removed must not excuse content it alone
    /// matched.
    #[test]
    fn verification_uses_the_rules_the_session_now_holds() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("out.txt");
        std::fs::write(&output, "keeps alpha intact").unwrap();

        let session = Session::default();
        *session.allowed_root.lock().unwrap() = Some(dir.path().to_path_buf());

        // The conversion ran with no rule for `alpha`, so no tag was written.
        *session.rules.lock().unwrap() = vec![];
        let report = verify_redaction_impl(&output.to_string_lossy(), "job-3", &session).unwrap();
        assert!(report.passed);

        // The user then adds a rule for `alpha` and verifies again.
        *session.rules.lock().unwrap() = vec![rule("alpha")];
        let report = verify_redaction_impl(&output.to_string_lossy(), "job-4", &session).unwrap();
        assert_eq!(report.remaining_matches, 1);
        assert!(!report.passed);
    }

    fn insert_tags(
        mut map: std::collections::HashMap<String, crate::verification::WrittenTags>,
        path: String,
        tag: &str,
    ) -> std::collections::HashMap<String, crate::verification::WrittenTags> {
        map.insert(
            path,
            crate::verification::WrittenTags::counted(&[tag.to_string()]),
        );
        map
    }

    /// A cancelled verification returns `Cancelled` and leaves no token behind,
    /// so a later job that reused the id does not start already cancelled.
    #[test]
    fn a_cancelled_verification_returns_cancelled_and_leaves_jobs_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "nothing here").unwrap();

        let session = Session::default();
        *session.allowed_root.lock().unwrap() = Some(dir.path().to_path_buf());

        let cancel = crate::engine::pipeline::CancelToken::new();
        cancel.cancel();
        session
            .jobs
            .lock()
            .expect("jobs")
            .insert("job-cancelled".to_string(), cancel);

        let result = verify_redaction_impl(&path.to_string_lossy(), "job-cancelled", &session);

        assert!(matches!(
            result,
            Err(crate::error::RedactifyError::Cancelled)
        ));
        assert!(session.jobs.lock().expect("jobs").is_empty());
    }
}
