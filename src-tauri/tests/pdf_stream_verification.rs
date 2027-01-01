//! TRD 1.4 section 70.1: verification searches PDF streams stored with
//! no filter, ASCIIHex, ASCII85 or Flate, and does not pass a PDF holding a
//! stream it cannot read. Command path; synthetic data only. Each case puts
//! the data in a privately referenced stream, which redaction neither rewrites
//! nor removes.

use lopdf::{Dictionary, Document, Object};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, VerificationReport};
use redactify_lib::service::{
    apply_redactions, open_document, set_rules, RedactionRequest, Session,
};

const SECRET: &str = "ZEBRAQUARTZ";

fn hex(data: &[u8]) -> Vec<u8> {
    let mut text: String = data.iter().map(|b| format!("{b:02X}")).collect();
    text.push('>');
    text.into_bytes()
}

fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in data.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        let mut value = u32::from_be_bytes(word);
        let mut digits = [0u8; 5];
        for digit in digits.iter_mut().rev() {
            *digit = (value % 85) as u8 + b'!';
            value /= 85;
        }
        out.extend_from_slice(&digits[..chunk.len() + 1]);
    }
    out.extend_from_slice(b"~>");
    out
}

fn zlib(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn build(path: &std::path::Path, filters: &[&str], content: Vec<u8>) {
    let mut d = Document::with_version("1.7");
    let body = b"BT /F1 12 Tf 1 0 0 1 40 750 Tm (hello world) Tj ET".to_vec();
    let body = d.add_object(lopdf::Stream::new(Dictionary::new(), body));
    let mut dictionary = Dictionary::new();
    if !filters.is_empty() {
        dictionary.set(
            "Filter",
            Object::Array(
                filters
                    .iter()
                    .map(|f| Object::Name(f.as_bytes().to_vec()))
                    .collect(),
            ),
        );
    }
    let carried = d.add_object(lopdf::Stream::new(dictionary, content).with_compression(false));
    let mut page = Dictionary::new();
    page.set("Type", Object::Name(b"Page".to_vec()));
    page.set(
        "MediaBox",
        Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
    );
    page.set("Contents", Object::Reference(body));
    let page = d.add_object(page);
    let mut pages = Dictionary::new();
    pages.set("Type", Object::Name(b"Pages".to_vec()));
    pages.set("Kids", Object::Array(vec![page.into()]));
    pages.set("Count", 1);
    let pages = d.add_object(pages);
    if let Ok(Object::Dictionary(p)) = d.get_object_mut(page) {
        p.set("Parent", pages);
    }
    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", pages);
    // Referenced under a private key, so the stream stays in the output.
    catalog.set("CarriedData", carried);
    let catalog = d.add_object(catalog);
    d.trailer.set("Root", catalog);
    d.save(path).unwrap();
}

fn verify(filters: &[&str], content: Vec<u8>) -> VerificationReport {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    build(&input, filters, content);
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().unwrap() = Some(dir.path().to_path_buf());
    open_document(input.to_str().unwrap(), &session).unwrap();
    set_rules(
        vec![RedactionRule {
            id: "r".into(),
            name: "r".into(),
            pattern: SECRET.into(),
            match_type: MatchType::Literal,
            enabled: true,
            ..Default::default()
        }],
        &session,
    )
    .unwrap();
    apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Irreversible,
            replacement_tag: "[RDT]".into(),
            output_path: dir.path().join("out.pdf").to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Fixed {
                value: "[RDT]".into(),
            }),
            ocr_enabled: false,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-d134",
        &session,
    )
    .expect("the job runs")
    .verification
    .expect("a report")
}

fn secret_text() -> Vec<u8> {
    format!("note: {SECRET} end").into_bytes()
}

#[test]
fn a_value_left_in_an_encoded_stream_fails_verification() {
    let text = secret_text();
    let cases: Vec<(&[&str], Vec<u8>)> = vec![
        (&[], text.clone()),
        (&["ASCIIHexDecode"], hex(&text)),
        (&["ASCII85Decode"], ascii85(&text)),
        (&["ASCIIHexDecode", "FlateDecode"], hex(&zlib(&text))),
        (&["ASCII85Decode", "FlateDecode"], ascii85(&zlib(&text))),
    ];
    for (filters, content) in cases {
        let report = verify(filters, content);
        assert!(!report.passed, "{filters:?}: {report:?}");
        assert!(report.remaining_matches > 0, "{filters:?}: {report:?}");
    }
}

#[test]
fn a_stream_that_cannot_be_read_is_not_verified_and_says_so() {
    for (filters, content) in [
        (&["JBIG2Decode"][..], b"opaque bytes".to_vec()),
        (&["FlateDecode"][..], b"this is not zlib data".to_vec()),
    ] {
        let report = verify(filters, content);
        assert!(!report.passed, "{filters:?}: {report:?}");
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.message.contains("could not be decoded")),
            "{filters:?}: {report:?}"
        );
    }
}

#[test]
fn readable_encoded_streams_without_the_value_still_pass() {
    for (filters, content) in [
        (&[][..], b"nothing to see".to_vec()),
        (&["ASCIIHexDecode"][..], hex(b"nothing to see")),
        (&["ASCII85Decode"][..], ascii85(b"nothing to see")),
    ] {
        let report = verify(filters, content);
        assert!(report.passed, "{filters:?}: {report:?}");
    }
}
