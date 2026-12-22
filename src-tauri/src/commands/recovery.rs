//! Recovery commands (TRD section 8).

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::document::Session;
use crate::commands::validate_path;
use crate::error::{RedactifyError, Result};

/// Request to restore a document (PRD section 7.4).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreRequest {
    pub redacted_path: String,
    pub recovery_path: String,
    pub password: crate::crypto::Secret,
    pub output_path: String,
}

/// Result of a restore.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreResponse {
    pub restored_count: usize,
    pub output_path: String,
    /// Images and document-properties parts put back (TRD 43.4), and any
    /// that could not be. All zero for a container without them.
    #[serde(default)]
    pub parts: crate::recovery::PartsOutcome,
}

/// Save the recovery file of an already-redacted document: a copy of the
/// container its job wrote (PRD FR-007).
///
/// `async` so recovery work runs off the main thread (UI spec section 30:
/// recovery is a job and must not block the UI).
#[tauri::command(async)]
pub fn create_recovery_file(
    redacted_path: String,
    recovery_path: String,
    password: String,
    session: State<'_, Session>,
) -> std::result::Result<String, crate::error::ErrorPayload> {
    create_recovery_file_impl(&redacted_path, &recovery_path, &password, &session)
        .map_err(Into::into)
}

/// Copy the job's own recovery container to a chosen path (TRD 53). The
/// password must open it, and an existing file is not overwritten.
pub fn create_recovery_file_impl(
    redacted_path: &str,
    recovery_path: &str,
    password: &str,
    session: &Session,
) -> Result<String> {
    if password.is_empty() {
        return Err(RedactifyError::EncryptionError);
    }

    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let redacted = validate_path(redacted_path, allowed_root.as_deref())?;
    let destination =
        crate::commands::validate_output_path(recovery_path, allowed_root.as_deref())?;

    // TRD 53 (DEV-3): the session keeps no mapping. The job wrote its
    // own container beside the output; this copies it, byte for byte, after
    // the password has opened it. The decrypted payload is dropped (its
    // values wiped) before the copy is made, so the copy needs the job's
    // password, and a wrong password writes nothing.
    let source = crate::recovery::job_container_path(&redacted);
    if !source.is_file() {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let payload = crate::recovery::read_recovery_file(&source, password)?;
    let has_entries = !payload.redactions.is_empty();
    drop(payload);
    if !has_entries {
        return Err(RedactifyError::InvalidRecoveryFile);
    }

    if same_path(&source, &destination) {
        return Ok(destination.to_string_lossy().to_string());
    }
    // `create_new` refuses to overwrite: a file already there may be another
    // job's only recovery copy.
    let mut target = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&destination)
        .map_err(|_| RedactifyError::IoError)?;
    let mut reader =
        std::fs::File::open(&source).map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    if std::io::copy(&mut reader, &mut target).is_err() {
        drop(target);
        let _ = std::fs::remove_file(&destination);
        return Err(RedactifyError::IoError);
    }
    Ok(destination.to_string_lossy().to_string())
}

/// Whether this build writes recovery format 4 (TRD 48.5.1 RFV-07).
///
/// Read-only and holds no data: the interface uses it to offer the upgrade
/// action only where it can succeed, instead of a button that always fails.
#[tauri::command]
pub fn recovery_v4_writer_enabled() -> bool {
    crate::crypto::v4::writer_enabled()
}

/// Upgrade a recovery container to format 4 (TRD 1.4 section 48.5.5).
/// An explicit user action: it writes a NEW
/// container at `output_path`, never in place and never over an existing
/// file, and keeps the original.
///
/// Refused with `COMMAND_NOT_PERMITTED` while the format 4 writer is disabled
/// (RFV-07), which is the default build until the independent cryptographic
/// review is recorded.
#[tauri::command(async)]
pub fn upgrade_recovery_file(
    recovery_path: String,
    output_path: String,
    password: crate::crypto::Secret,
    session: State<'_, Session>,
) -> std::result::Result<String, crate::error::ErrorPayload> {
    upgrade_recovery_file_impl(&recovery_path, &output_path, &password, &session)
        .map_err(Into::into)
}

/// Write a format 4 copy of a recovery container to a new path (TRD 48.5.5).
pub fn upgrade_recovery_file_impl(
    recovery_path: &str,
    output_path: &str,
    password: &str,
    session: &Session,
) -> Result<String> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    let source = validate_path(recovery_path, allowed_root.as_deref())?;
    let destination = crate::commands::validate_output_path(output_path, allowed_root.as_deref())?;
    crate::commands::refuse_overwriting(&destination, &[&source])?;
    crate::recovery::upgrade_recovery_file(&source, &destination, password)?;
    Ok(destination.to_string_lossy().to_string())
}

/// Whether a redacted document is still the one its recovery file was made
/// for, checked BEFORE any restore is attempted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RestoreMatch {
    /// The document is byte-for-byte the redacted document the container
    /// recorded, so an exact restore will run.
    pub matches: bool,
    /// The container was made for AI-assisted restoration, so an edited
    /// document can be rehydrated instead (TRD 1.4 section 44.2.1).
    pub rehydration_capable: bool,
}

/// Tell the user, before they press Restore, that the document was edited
/// after redaction (TRD section 44.2.1).
///
/// The redacted document's SHA-256 is stored inside the encrypted payload
/// (docs/RECOVERY_FORMAT.md: no plaintext anywhere in the container), so the
/// check needs the password. It is read-only: the container is authenticated
/// and decrypted exactly as a restore would, the hash is compared with
/// `validate_against_document`, and nothing is written. A wrong password fails
/// with the same error as a restore.
#[tauri::command(async)]
pub fn check_restore_match(
    redacted_path: String,
    recovery_path: String,
    password: crate::crypto::Secret,
    session: State<'_, Session>,
) -> std::result::Result<RestoreMatch, crate::error::ErrorPayload> {
    check_restore_match_impl(&redacted_path, &recovery_path, &password, &session)
        .map_err(Into::into)
}

/// Whether the document is still the one its recovery file was made for, and
/// whether the file allows rehydration (TRD 44.2.1). Writes nothing.
pub fn check_restore_match_impl(
    redacted_path: &str,
    recovery_path: &str,
    password: &str,
    session: &Session,
) -> Result<RestoreMatch> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    let redacted = validate_path(redacted_path, allowed_root.as_deref())?;
    let container = validate_path(recovery_path, allowed_root.as_deref())?;

    let payload = crate::recovery::read_recovery_file(&container, password)?;
    let matches = match crate::recovery::validate_against_document(&payload, &redacted) {
        Ok(()) => true,
        Err(RedactifyError::RecoveryHashMismatch) => false,
        Err(other) => return Err(other),
    };
    Ok(RestoreMatch {
        matches,
        rehydration_capable: payload.recovery_mode
            == crate::recovery::RecoveryMode::RehydrationCapable,
    })
}

/// Restore the original document (PRD FR-008, TRD section 52).
///
/// `async` so restoring a large document runs off the main thread (UI spec
/// section 30: recovery is a job and must not block the UI).
#[tauri::command(async)]
pub fn restore_document(
    request: RestoreRequest,
    session: State<'_, Session>,
) -> std::result::Result<RestoreResponse, crate::error::ErrorPayload> {
    restore_document_impl(request, &session).map_err(Into::into)
}

/// Restore the original document from its recovery file (TRD 52).
pub fn restore_document_impl(
    request: RestoreRequest,
    session: &Session,
) -> Result<RestoreResponse> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let redacted = validate_path(&request.redacted_path, allowed_root.as_deref())?;
    let container = validate_path(&request.recovery_path, allowed_root.as_deref())?;
    let destination = crate::commands::validate_output_path(
        &crate::commands::beside_when_bare(&request.output_path, &redacted),
        allowed_root.as_deref(),
    )?;
    crate::commands::refuse_overwriting(&destination, &[&redacted, &container])?;

    // Authenticate and decrypt. A wrong password or a tampered container fails
    // here, before any document is touched.
    let payload = crate::recovery::read_recovery_file(&container, &request.password)?;

    // Verify the redacted document is the one the mapping describes. If it has
    // changed, recovery stops rather than restoring into wrong positions.
    crate::recovery::validate_against_document(&payload, &redacted)?;

    // Restore through the format adapter rather than reading the file as text.
    // A PDF, DOCX, XLSX or image is not UTF-8, so `read_to_string` made restore
    // impossible for every format except the plain-text ones -- and it failed
    // with an I/O error rather than saying the format was unsupported.
    let mut adapter = crate::formats::select_adapter(&redacted)?;
    // TRD 1.4 section 52 step 8: verify the document is the format the
    // container describes before applying anything.
    if !crate::formats::document_format_matches(
        adapter.format_name(),
        &payload.document.original_format,
    ) {
        return Err(RedactifyError::RecoveryFormatMismatch);
    }

    // TRD 43.4: a job that painted a scanned PDF page recorded the whole original.
    // The redacted document is already proven unchanged, so the original is
    // written back byte for byte; there is no text to reconstruct.
    if let Some(whole) = payload
        .original_parts
        .iter()
        .flatten()
        .find(|part| part.name == crate::recovery::parts::WHOLE_DOCUMENT)
    {
        crate::recovery::parts::write_whole_document(
            whole,
            &payload.document.original_sha256,
            &destination,
        )?;
        let pages: std::collections::BTreeSet<&str> = payload
            .redactions
            .iter()
            .filter_map(|entry| entry.segment_id.as_deref())
            // `ocrpage<p>l<n>`; containers written before 2026-12-22 used `w<n>`.
            .filter_map(|id| id.strip_prefix("ocrpage")?.split(['l', 'w']).next())
            .collect();
        return Ok(RestoreResponse {
            restored_count: payload.redactions.len(),
            output_path: destination.to_string_lossy().to_string(),
            parts: crate::recovery::PartsOutcome {
                images_restored: pages.len(),
                ..Default::default()
            },
        });
    }
    adapter.open()?;

    let mut restored_count = 0usize;
    for segment in adapter.segments() {
        // An entry belongs to the segment recorded when it was redacted. An
        // entry from a container written before that field existed names no
        // segment, so it is applied wherever its replacement text is actually
        // present -- which is also what keeps a legacy container restorable.
        // Borrowed, not cloned: each entry holds an original value (TRD 53).
        let entries: Vec<&crate::recovery::RecoveryEntry> = payload
            .redactions
            .iter()
            .filter(|entry| match &entry.segment_id {
                Some(id) => id == &segment.segment_id,
                None => {
                    !entry.replacement.is_empty() && segment.content.contains(&entry.replacement)
                }
            })
            .collect();

        if entries.is_empty() {
            continue;
        }

        let restored = crate::recovery::restore_text_refs(&segment.content, &entries)?;
        if restored != segment.content {
            // A binary-container format cannot recover the value from the
            // finished text, so it is told which tag becomes which value.
            let pairs: Vec<crate::formats::RestorePair> = entries
                .iter()
                .filter(|entry| !entry.replacement.is_empty())
                .map(|entry| crate::formats::RestorePair {
                    tag: entry.replacement.clone(),
                    original: entry.original_value.clone(),
                })
                .collect();
            restored_count += pairs.len();
            adapter.restore_segment(&segment.segment_id, &restored, &pairs)?;
        }
    }

    if restored_count == 0 {
        // Nothing matched. Reporting success here would tell the user their
        // document had been restored when nothing was written back.
        return Err(RedactifyError::RecoveryHashMismatch);
    }

    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    adapter.save(&destination)?;
    // The original images and properties parts the job changed (TRD 43.4).
    let parts = crate::recovery::parts::write_back(
        &destination,
        payload.original_parts.as_deref().unwrap_or(&[]),
    )?;

    // TRD section 52 step 10: the reconstructed document is verified before
    // success is reported. Re-open what was written and confirm that no tag the
    // container recorded is still present. A surviving tag is a value the
    // adapter did not put back, and reporting success would tell the user their
    // document had been restored when part of it had not.
    //
    // Known limitation (TRD section 43.3): a document that already contained the
    // literal text of a tag cannot be told from a written one, so such a
    // document is reported as failed rather than silently accepted.
    //
    // A whitespace-only replacement (Blank mode) cannot be checked that way:
    // runs of spaces occur in any document, so its "survival" says nothing. For
    // those entries the check is inverted -- the original value must be present.
    let expected: Vec<String> = payload
        .redactions
        .iter()
        .filter(|entry| !entry.replacement.trim().is_empty())
        .map(|entry| entry.replacement.clone())
        .collect();
    // Borrowed, not cloned: these are original values (TRD 53).
    let blank_originals: Vec<&str> = payload
        .redactions
        .iter()
        .filter(|entry| !entry.replacement.is_empty() && entry.replacement.trim().is_empty())
        .map(|entry| entry.original_value.as_str())
        .collect();
    if !expected.is_empty() || !blank_originals.is_empty() {
        let mut reopened = crate::formats::select_adapter(&destination)?;
        reopened.open()?;
        let segments = reopened.segments();
        let survivors = remaining_tags(
            segments.iter().map(|segment| segment.content.as_str()),
            &expected,
        );
        if !survivors.is_empty() {
            return Err(RedactifyError::VerificationFailed(format!(
                "{} recorded tag(s) survived restoration: {}",
                survivors.len(),
                survivors.join(", ")
            )));
        }
        let missing = missing_originals(
            segments.iter().map(|segment| segment.content.as_str()),
            &blank_originals,
        );
        if !missing.is_empty() {
            return Err(RedactifyError::VerificationFailed(format!(
                "{} blanked value(s) were not restored",
                missing.len()
            )));
        }
    }

    Ok(RestoreResponse {
        restored_count,
        output_path: destination.to_string_lossy().to_string(),
        parts,
    })
}

/// The recorded original values (of whitespace-only replacements) that are
/// absent from the restored document. Whitespace is ignored on both sides,
/// because a PDF re-extraction may segment the restored value differently.
/// Indices are returned rather than values: the value is secret and must not
/// appear in an error message.
fn missing_originals<'a, S: AsRef<str>>(
    texts: impl Iterator<Item = &'a str>,
    originals: &[S],
) -> Vec<usize> {
    let joined: String = texts
        .flat_map(|text| text.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    originals
        .iter()
        .enumerate()
        .filter(|(_, original)| {
            let squeezed: String = original
                .as_ref()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            !squeezed.is_empty() && !joined.contains(&squeezed)
        })
        .map(|(index, _)| index)
        .collect()
}

/// The recorded tags still present in the restored document.
///
/// `expected` holds the exact strings the container recorded as written, so a
/// tag that is still there is a value that was not put back. An empty result is
/// what TRD section 52 step 10 requires before success is reported.
fn remaining_tags<'a>(texts: impl Iterator<Item = &'a str>, expected: &[String]) -> Vec<String> {
    let texts: Vec<&str> = texts.collect();
    let mut survivors: Vec<String> = Vec::new();
    for tag in expected {
        if !survivors.contains(tag) && texts.iter().any(|text| text.contains(tag.as_str())) {
            survivors.push(tag.clone());
        }
    }
    survivors
}

/// Whether two paths name the same file, canonically when both exist.
fn same_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_password_is_refused() {
        let session = Session::default();
        let result = create_recovery_file_impl("a.txt", "b.rcpt", "", &session);
        assert!(matches!(result, Err(RedactifyError::EncryptionError)));
    }

    /// TRD section 52 step 10. A tag the container recorded that is still in
    /// the output is a value the adapter did not put back, and success must not
    /// be reported for it.
    #[test]
    fn a_recorded_tag_that_survives_restoration_is_reported() {
        let expected = vec!["[REDACTED-SSN-0001]".to_string()];

        assert_eq!(
            remaining_tags(["SSN [REDACTED-SSN-0001] here"].into_iter(), &expected),
            expected
        );
    }

    #[test]
    fn a_fully_restored_document_reports_no_survivors() {
        let expected = vec!["[REDACTED-SSN-0001]".to_string()];

        assert!(remaining_tags(["SSN 123-45-6789 here"].into_iter(), &expected).is_empty());
    }

    #[test]
    fn a_tag_is_reported_once_however_often_it_survives() {
        let expected = vec!["[T-0001]".to_string()];
        let segments = ["[T-0001] and [T-0001]".to_string(), "[T-0001]".to_string()];

        assert_eq!(
            remaining_tags(segments.iter().map(String::as_str), &expected).len(),
            1
        );
    }

    /// TRD 1.4 section 52 step 8: strict restore verifies the document format
    /// against the container BEFORE applying anything. The container here has
    /// the right redacted-document hash (so step 7 passes) but records a
    /// different original format, which must be refused.
    #[test]
    fn a_strict_restore_refuses_a_document_of_another_format() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let redacted = dir.path().join("out.txt");
        std::fs::write(&input, "x").unwrap();
        std::fs::write(&redacted, "[RDT]").unwrap();
        let mut payload = crate::recovery::RecoveryMapping::from_segment_spans(
            &[],
            &std::collections::HashMap::new(),
            &input,
            &redacted,
        )
        .to_payload();
        payload.document.original_format = "pdf".to_string();
        // Written through the RCS-0 envelope below, so the payload is pinned to
        // format 3: with the `recovery-v4` feature `to_payload` marks it 4, and
        // a format 4 payload in an RCS-0 envelope is refused before the format
        // check this test is about (TRD 48.5.3).
        payload.format_version = crate::recovery::REHYDRATION_PAYLOAD_VERSION;
        let json = serde_json::to_vec(&payload).unwrap();
        let container = dir.path().join("job.rcpt");
        std::fs::write(
            &container,
            crate::crypto::encrypt(&json, "pw", crate::crypto::KdfParams::default()).unwrap(),
        )
        .unwrap();

        let result = restore_document_impl(
            RestoreRequest {
                redacted_path: redacted.to_string_lossy().to_string(),
                recovery_path: container.to_string_lossy().to_string(),
                password: "pw".into(),
                output_path: dir
                    .path()
                    .join("restored.txt")
                    .to_string_lossy()
                    .to_string(),
            },
            &Session::default(),
        );
        assert!(
            matches!(result, Err(RedactifyError::RecoveryFormatMismatch)),
            "{result:?}"
        );
        assert!(!dir.path().join("restored.txt").exists());
    }

    /// Audit 2026-12-22, fault 5: restoring with the redacted file (or the
    /// recovery file) as the destination destroyed it. Both are refused before
    /// anything is read or written.
    #[test]
    fn a_restore_over_its_own_inputs_is_refused_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let redacted = dir.path().join("out.txt");
        let container = dir.path().join("job.rcpt");
        std::fs::write(&redacted, "[RDT]").unwrap();
        std::fs::write(&container, "sealed").unwrap();
        for target in [&redacted, &container] {
            let result = restore_document_impl(
                RestoreRequest {
                    redacted_path: redacted.to_string_lossy().to_string(),
                    recovery_path: container.to_string_lossy().to_string(),
                    password: "pw".into(),
                    output_path: target.to_string_lossy().to_string(),
                },
                &Session::default(),
            );
            assert!(
                matches!(result, Err(RedactifyError::PathNotPermitted)),
                "{result:?}"
            );
        }
        assert_eq!(std::fs::read(&redacted).unwrap(), b"[RDT]");
        assert_eq!(std::fs::read(&container).unwrap(), b"sealed");
    }

    /// The interface's capability query reports the real writer gate.
    #[test]
    fn the_v4_capability_query_reports_the_writer_gate() {
        assert_eq!(
            super::recovery_v4_writer_enabled(),
            crate::crypto::v4::writer_enabled()
        );
        #[cfg(not(feature = "recovery-v4"))]
        assert!(!super::recovery_v4_writer_enabled());
    }

    /// RFV-07 (TRD 48.5.1): the IPC command refuses the upgrade in the default
    /// build, where the format 4 writer is disabled, and writes nothing.
    #[test]
    fn the_upgrade_command_is_refused_while_the_v4_writer_is_disabled() {
        if crate::crypto::v4::writer_enabled() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("in.rcpt");
        std::fs::write(&source, b"not reached").unwrap();
        let destination = dir.path().join("out.rcpt");
        let result = upgrade_recovery_file_impl(
            &source.to_string_lossy(),
            &destination.to_string_lossy(),
            "pw",
            &Session::default(),
        );
        assert!(
            matches!(result, Err(RedactifyError::CommandNotPermitted)),
            "{result:?}"
        );
        assert!(!destination.exists());
    }

    /// Blank mode: a value that did not come back is reported, by index only.
    #[test]
    fn a_blanked_value_that_was_not_restored_is_reported() {
        let originals = vec!["proposal".to_string(), "Fund".to_string()];

        assert_eq!(
            missing_originals(["the        is due"].into_iter(), &originals),
            vec![0, 1]
        );
    }

    /// Blank mode: a restored value is found even when re-extraction splits it
    /// with whitespace.
    #[test]
    fn a_restored_blanked_value_is_found_across_whitespace() {
        let originals = vec!["proposal".to_string()];

        assert!(missing_originals(["the propo sal", "is due"].into_iter(), &originals).is_empty());
    }
}
