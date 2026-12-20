//! Requirement: TRD §29 (PDF processing), §61 (file validation).
//!
//! RUSTSEC-2026-0187: a PDF with very deeply nested objects overflowed the
//! stack in `lopdf` and killed the process. Opening one must return (an error
//! or a document), never crash. Synthetic data only.

use redactify_lib::formats::select_adapter;

/// A one-object PDF whose catalog holds `depth` arrays inside each other.
fn nested_pdf(depth: usize) -> Vec<u8> {
    let mut body = b"%PDF-1.7\n".to_vec();
    let offset = body.len();
    body.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Deep ");
    body.extend(std::iter::repeat_n(b'[', depth));
    body.extend(std::iter::repeat_n(b']', depth));
    body.extend_from_slice(b" >>\nendobj\n");
    let xref = body.len();
    body.extend_from_slice(
        format!(
            "xref\n0 2\n0000000000 65535 f \n{offset:010} 00000 n \ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    body
}

#[test]
fn a_deeply_nested_pdf_does_not_crash_the_process() {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("nested.pdf");
    std::fs::write(&path, nested_pdf(200_000)).expect("write");
    // Either outcome is acceptable; reaching the next line is the assertion.
    let outcome = select_adapter(&path).and_then(|mut adapter| adapter.open());
    assert!(outcome.is_err(), "a document with no pages is refused");
}
