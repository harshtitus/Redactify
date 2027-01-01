//! The real sample documents the end-to-end tests run against.
//!
//! `test.pdf` and `test.docx` live at the repository root, where they can be
//! overwritten, swapped or left stale by another run (AGENTS.md rule 8). Every
//! test that reads one goes through here, so a different file fails loudly by
//! hash instead of producing confusing counts. The hashes are recorded in
//! `docs/CLAUDE_BUILD_HASHES.md`.

use std::path::PathBuf;

use sha2::{Digest, Sha256};

/// SHA256 of the reference `test.pdf` (891,779 bytes).
pub(crate) const TEST_PDF_SHA256: &str =
    "bddb934be6c308c66ebd7c7bb5006627a9f2a7d7bf0261c2e6129c7e927155e3";

/// SHA256 of the reference `test.docx` (112,406 bytes).
pub(crate) const TEST_DOCX_SHA256: &str =
    "4c51056742be55a37abaacef2bce29a9bb8e7d1794053a1615ee6f680fc27913";

fn checked(name: &str, expected: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the repository root")
        .join(name);
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("{name} is required at {}: {error}", path.display()));
    let actual = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(
        actual,
        expected,
        "{} is not the reference document (see docs/CLAUDE_BUILD_HASHES.md)",
        path.display()
    );
    // D-179: a session only reaches files inside its chosen folder, and test
    // sessions choose the temp folder, so the tests read a verified copy there.
    let folder = std::env::temp_dir().join(format!("redactify-inputs-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a temp folder for the inputs");
    let copy = folder.join(name);
    if !copy.exists() {
        let partial = folder.join(format!("{name}.{:?}", std::thread::current().id()));
        std::fs::write(&partial, &bytes).expect("a copy of the input");
        let _ = std::fs::rename(&partial, &copy);
    }
    copy
}

/// The reference `test.pdf`, verified by hash.
pub(crate) fn test_pdf() -> PathBuf {
    checked("test.pdf", TEST_PDF_SHA256)
}

/// The reference `test.docx`, verified by hash.
pub(crate) fn test_docx() -> PathBuf {
    checked("test.docx", TEST_DOCX_SHA256)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The guard must reject a file whose hash is not the recorded one.
    #[test]
    #[should_panic(expected = "is not the reference document")]
    fn a_file_with_another_hash_is_rejected() {
        checked("test.pdf", TEST_DOCX_SHA256);
    }
}
