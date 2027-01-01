//! Requirement: TRD §12.1 (page count).
//!
//! The page count is the document's real page count: not the number of text
//! segments, which for a PDF includes its properties block and for a Word or
//! text document counts paragraphs or lines.

use redactify_lib::service::{open_document, Session};

/// The fixture folder, the chosen folder for these sessions (D-179).
fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/pdf")
}

fn fixture(name: &str) -> String {
    dunce::canonicalize(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/pdf")
            .join(name),
    )
    .expect("fixture exists")
    .to_string_lossy()
    .to_string()
}

#[test]
fn a_pdf_with_properties_counts_only_its_pages() {
    let document =
        open_document(&fixture("metadata.pdf"), &Session::with_folder(fixtures())).expect("opens");
    assert_eq!(document.page_count, 1);
}

#[test]
fn a_multi_page_pdf_counts_its_pages() {
    let document =
        open_document(&fixture("multipage.pdf"), &Session::with_folder(fixtures())).expect("opens");
    assert_eq!(document.page_count, 2);
}

#[test]
fn a_format_without_pages_reports_none() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("notes.txt");
    std::fs::write(&path, "one\ntwo\nthree\n").expect("write");
    let document = open_document(
        &path.to_string_lossy(),
        &Session::with_folder(std::env::temp_dir()),
    )
    .expect("opens");
    assert_eq!(document.page_count, 0);
}
