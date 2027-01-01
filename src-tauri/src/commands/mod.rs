//! Typed Tauri commands (TRD section 8).
//!
//! Every command validates its input in Rust before touching the filesystem
//! (PRD SEC-028), and none of them returns an original matched value.

pub mod ai_assisted;
pub mod candidates;
pub mod document;
pub mod jobs;
pub mod recovery;
pub mod redaction;
pub mod reference;
pub mod regions;
pub mod rules;
pub mod settings;
pub mod verification;

use std::path::{Path, PathBuf};

use crate::error::{RedactifyError, Result};

/// Holds a job's cancellation token and removes it when the job ends.
///
/// The entry has to go however the job ends — completed, refused or cancelled.
/// A cancelled scan returns early with `?`, so a token removed only on the
/// success path would be left behind, and a later job that reused the id would
/// start already cancelled.
pub struct JobGuard<'a> {
    session: &'a document::Session,
    job_id: &'a str,
    completed: std::cell::Cell<bool>,
}

impl<'a> JobGuard<'a> {
    /// Adopt the token registered for `job_id`, registering one if there is
    /// none, and return it with a guard that removes the entry on drop.
    ///
    /// Adopting rather than overwriting is what makes a cancellation request
    /// that arrives first — a test's, or a user's on a reused id — take effect
    /// instead of being discarded.
    pub fn register(
        session: &'a document::Session,
        job_id: &'a str,
        operation: jobs::JobOperation,
    ) -> Result<(crate::engine::pipeline::CancelToken, Self)> {
        let token = {
            let mut jobs = session
                .jobs
                .lock()
                .map_err(|_| RedactifyError::CommandNotPermitted)?;
            jobs.entry(job_id.to_string()).or_default().clone()
        };
        // The registry entry (TRD 21): the job is running until the guard drops.
        jobs::start(session, job_id, operation, &token)?;
        Ok((
            token,
            Self {
                session,
                job_id,
                completed: std::cell::Cell::new(false),
            },
        ))
    }

    /// Mark the job as completed; without this a dropped guard records
    /// `Failed`, or `Cancelled` when the token was cancelled (TRD 21).
    pub fn complete(&self) {
        self.completed.set(true);
    }
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.session.jobs.lock() {
            jobs.remove(self.job_id);
        }
        jobs::finish(self.session, self.job_id, self.completed.get());
    }
}

/// Validate a path arriving over IPC.
///
/// Rejects a path that escapes the authorised root, is a directory, does not
/// exist, or contains a traversal segment. This is the single choke point for
/// filesystem access from the frontend (PRD SEC-029, SEC-030).
pub fn validate_path(path: &str, allowed_root: Option<&Path>) -> Result<PathBuf> {
    if path.trim().is_empty() {
        return Err(RedactifyError::PathNotPermitted);
    }

    // A NUL byte cannot appear in a real path and is a sign of a crafted
    // request.
    if path.contains('\0') {
        return Err(RedactifyError::PathNotPermitted);
    }

    let candidate = PathBuf::from(path);

    // Reject an explicit traversal segment before resolution, so the reason is
    // reported as a traversal rather than as a missing file.
    for component in candidate.components() {
        if matches!(component, std::path::Component::ParentDir) {
            return Err(RedactifyError::PathNotPermitted);
        }
    }

    let resolved = dunce::canonicalize(&candidate).map_err(|_| RedactifyError::PathNotPermitted)?;
    within(&resolved, allowed_root)?;
    Ok(resolved)
}

/// A destination given as a bare file name means "beside `document`". The
/// process working directory is not a folder the user chose.
pub fn beside_when_bare(destination: &str, document: &Path) -> String {
    let candidate = Path::new(destination);
    let bare = candidate
        .file_name()
        .is_some_and(|name| name == candidate.as_os_str());
    match document.parent() {
        Some(folder) if bare => folder.join(candidate).to_string_lossy().into_owned(),
        _ => destination.to_string(),
    }
}

/// Validate an output path, which need not exist yet.
///
/// The path may be absolute or relative. A relative path is resolved against
/// the process working directory, which is what a bare file name means.
/// Refuse a destination that is one of the files the command reads.
///
/// Writing there destroys the input while it is still needed: restoring over
/// the redacted file left 22 bytes of a 5 KB workbook (audit 2026-12-22,
/// fault 5). A destination that does not exist yet cannot be an input.
pub fn refuse_overwriting(destination: &Path, inputs: &[&Path]) -> Result<()> {
    let Ok(target) = dunce::canonicalize(destination) else {
        return Ok(());
    };
    if inputs
        .iter()
        .any(|input| dunce::canonicalize(input).is_ok_and(|input| input == target))
    {
        return Err(RedactifyError::PathNotPermitted);
    }
    Ok(())
}

/// The folder the user chose for this session, if any (D-179).
pub fn session_root(session: &crate::commands::document::Session) -> Result<Option<PathBuf>> {
    Ok(session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone())
}

/// Refuse an existing file outside the chosen folder (D-179).
pub fn within_root(path: &Path, allowed_root: Option<&Path>) -> Result<()> {
    validate_path(&path.to_string_lossy(), allowed_root).map(|_| ())
}

/// Fail closed (D-179): with no folder chosen every path is refused, and a
/// resolved path must lie in the chosen folder.
fn within(resolved: &Path, allowed_root: Option<&Path>) -> Result<()> {
    let root = allowed_root.ok_or(RedactifyError::PathNotPermitted)?;
    let root = dunce::canonicalize(root).map_err(|_| RedactifyError::PathNotPermitted)?;
    if resolved != root && !resolved.starts_with(&root) {
        return Err(RedactifyError::PathNotPermitted);
    }
    Ok(())
}

pub fn validate_output_path(path: &str, allowed_root: Option<&Path>) -> Result<PathBuf> {
    let candidate = PathBuf::from(path);
    if candidate.as_os_str().is_empty() {
        return Err(RedactifyError::PathNotPermitted);
    }
    for component in candidate.components() {
        if matches!(component, std::path::Component::ParentDir) {
            return Err(RedactifyError::PathNotPermitted);
        }
    }

    // The destination must name a file type. Checked here, before the parent
    // directory is resolved, so a name with no type is reported as that rather
    // than as a directory that does not exist. A trailing dot yields an empty
    // extension and a dot-file yields none at all, so both are refused, which
    // is the same rule `services/savePath.ts` applies in the interface.
    let has_file_type = candidate
        .file_name()
        .and_then(|name| Path::new(name).extension())
        .is_some_and(|extension| !extension.is_empty());
    if !has_file_type {
        return Err(RedactifyError::MissingFileType);
    }

    // A destination that names only a file has an empty parent, and
    // canonicalising the empty path fails. Resolving `.` instead gives the
    // working directory, which is the directory the bare name is relative to.
    //
    // The reported defect: restoring to `test-1-re.pdf` was refused with
    // `PATH_NOT_PERMITTED` before anything was written, so a perfectly ordinary
    // file name could not be used as a destination.
    let parent = match candidate.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let resolved_parent =
        dunce::canonicalize(parent).map_err(|_| RedactifyError::PathNotPermitted)?;
    within(&resolved_parent, allowed_root)?;

    Ok(resolved_parent.join(
        candidate
            .file_name()
            .ok_or(RedactifyError::PathNotPermitted)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal() {
        assert!(matches!(
            validate_path("../../etc/passwd", None),
            Err(RedactifyError::PathNotPermitted)
        ));
    }

    #[test]
    fn rejects_nul_byte() {
        assert!(matches!(
            validate_path("a\0b", None),
            Err(RedactifyError::PathNotPermitted)
        ));
    }

    #[test]
    fn rejects_empty() {
        assert!(matches!(
            validate_path("   ", None),
            Err(RedactifyError::PathNotPermitted)
        ));
    }

    #[test]
    fn rejects_path_outside_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "x").unwrap();

        assert!(matches!(
            validate_path(outside.to_str().unwrap(), Some(&root)),
            Err(RedactifyError::PathNotPermitted)
        ));
    }

    #[test]
    fn accepts_path_inside_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let inside = root.join("doc.txt");
        std::fs::write(&inside, "x").unwrap();

        assert!(validate_path(inside.to_str().unwrap(), Some(&root)).is_ok());
    }

    /// A destination that names only a file, with no directory, is resolved
    /// against the working directory.
    ///
    /// The reported defect: restoring to `test-1-re.pdf` was refused with
    /// `PATH_NOT_PERMITTED`. `Path::parent` of a bare file name is `Some("")`,
    /// and canonicalising the empty path fails, so the destination was rejected
    /// before anything was written.
    ///
    /// The working directory is not changed here: it is a process-global and
    /// these tests run in parallel, so mutating it would make the result depend
    /// on which test ran first.
    #[test]
    fn accepts_a_destination_with_no_directory_component() {
        let resolved =
            validate_output_path("restored.pdf", Some(&std::env::current_dir().unwrap()))
                .expect("a bare file name is a destination");

        assert_eq!(resolved.file_name().unwrap(), "restored.pdf");
        assert!(resolved.is_absolute(), "the destination must be resolved");
        assert_eq!(resolved.parent().unwrap(), std::env::current_dir().unwrap());
    }

    /// D-179: with no folder chosen, every path is refused.
    #[test]
    fn every_path_is_refused_until_a_folder_is_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("in.txt");
        std::fs::write(&file, "x").unwrap();
        let refused = |r: Result<PathBuf>| matches!(r, Err(RedactifyError::PathNotPermitted));
        assert!(refused(validate_path(file.to_str().unwrap(), None)));
        let out = dir.path().join("out.txt");
        assert!(refused(validate_output_path(out.to_str().unwrap(), None)));
        assert!(validate_path(file.to_str().unwrap(), Some(dir.path())).is_ok());
    }

    /// The same case with a relative directory that exists.
    #[test]
    fn accepts_a_relative_destination_that_exists() {
        let dir = tempfile::tempdir().unwrap();
        // Resolved, as the app resolves paths: the temp folder is a short 8.3 name on
        // CI's Windows machines and a symlink on macOS.
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();

        // Absolute, so the assertion does not depend on the working directory.
        let candidate = root.join("sub").join("restored.pdf");
        let resolved = validate_output_path(candidate.to_str().unwrap(), Some(&root))
            .expect("a destination in an existing directory is valid");

        assert_eq!(resolved, candidate);
    }

    /// A destination in a directory that does not exist is refused: the
    /// directory cannot be resolved, so the write would fail anyway.
    #[test]
    fn refuses_a_destination_whose_directory_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nowhere").join("restored.pdf");

        assert!(matches!(
            validate_output_path(missing.to_str().unwrap(), None),
            Err(RedactifyError::PathNotPermitted)
        ));
    }

    /// A destination must name a file type.
    ///
    /// The extension is what identifies the saved file — to the user, to other
    /// applications, and to the format detector when the file is opened again.
    /// The GUI refuses a name without one; this is the same rule where the
    /// bytes are actually written, because the command layer must not depend on
    /// the frontend having applied it (TRD section 9).
    ///
    /// The check runs before the parent directory is resolved, so the reason
    /// reported is the file type rather than a missing directory.
    #[test]
    fn refuses_a_destination_with_no_file_type() {
        assert!(matches!(
            validate_output_path("C:\\out\\report", None),
            Err(RedactifyError::MissingFileType)
        ));
        assert!(matches!(
            validate_output_path("report", None),
            Err(RedactifyError::MissingFileType)
        ));
        // A trailing dot and a dot-file are not file types either.
        assert!(matches!(
            validate_output_path("report.", None),
            Err(RedactifyError::MissingFileType)
        ));
        assert!(matches!(
            validate_output_path(".gitignore", None),
            Err(RedactifyError::MissingFileType)
        ));
    }
}
