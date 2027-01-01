//! TRD 1.4 section 29: a redacted PDF does not hold the data of an
//! attached file or of XMP metadata, not even as an unreferenced object.
//! Command path; the output is read with `lopdf`, not the app's detector.
//! Synthetic data only.

use lopdf::{Dictionary, Document, Object, ObjectId};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule};
use redactify_lib::service::{
    apply_redactions, open_document, set_rules, RedactionRequest, Session,
};

const SECRET: &str = "ZEBRAQUARTZ";
/// In the data but matched by no rule: removal must not depend on a match.
const MARK: &str = "UNMATCHEDMARKER";

fn typed_stream(d: &mut Document, kind: &str) -> ObjectId {
    let mut dictionary = Dictionary::new();
    dictionary.set("Type", Object::Name(kind.as_bytes().to_vec()));
    let content = format!("{SECRET} {MARK}").into_bytes();
    d.add_object(lopdf::Stream::new(dictionary, content).with_compression(false))
}

fn filespec(d: &mut Document, file: ObjectId) -> ObjectId {
    let mut ef = Dictionary::new();
    ef.set("F", Object::Reference(file));
    let mut spec = Dictionary::new();
    spec.set("Type", Object::Name(b"Filespec".to_vec()));
    spec.set("F", Object::string_literal("a.txt"));
    spec.set("EF", Object::Dictionary(ef));
    d.add_object(spec)
}

/// A page with every way this test attaches data: the name tree, a
/// file-attachment annotation, an associated file, document and page XMP, and
/// an object nothing refers to.
fn build(path: &std::path::Path) {
    let mut d = Document::with_version("1.7");
    let body = b"BT /F1 12 Tf 1 0 0 1 40 750 Tm (hello world) Tj ET".to_vec();
    let body = d.add_object(lopdf::Stream::new(Dictionary::new(), body));
    let named = typed_stream(&mut d, "EmbeddedFile");
    let named = filespec(&mut d, named);
    let annotated = typed_stream(&mut d, "EmbeddedFile");
    let annotated = filespec(&mut d, annotated);
    let associated = typed_stream(&mut d, "EmbeddedFile");
    let associated = filespec(&mut d, associated);
    let document_xmp = typed_stream(&mut d, "Metadata");
    let page_xmp = typed_stream(&mut d, "Metadata");
    typed_stream(&mut d, "EmbeddedFile");
    let mut annotation = Dictionary::new();
    annotation.set("Type", Object::Name(b"Annot".to_vec()));
    annotation.set("Subtype", Object::Name(b"FileAttachment".to_vec()));
    annotation.set(
        "Rect",
        Object::Array(vec![0.into(), 0.into(), 10.into(), 10.into()]),
    );
    annotation.set("FS", annotated);
    let annotation = d.add_object(annotation);
    let mut page = Dictionary::new();
    page.set("Type", Object::Name(b"Page".to_vec()));
    page.set(
        "MediaBox",
        Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
    );
    page.set("Contents", body);
    page.set("Metadata", page_xmp);
    page.set("AF", Object::Array(vec![associated.into()]));
    page.set("Annots", Object::Array(vec![annotation.into()]));
    let page = d.add_object(page);
    let mut pages = Dictionary::new();
    pages.set("Type", Object::Name(b"Pages".to_vec()));
    pages.set("Kids", Object::Array(vec![page.into()]));
    pages.set("Count", 1);
    let pages = d.add_object(pages);
    if let Ok(Object::Dictionary(p)) = d.get_object_mut(page) {
        p.set("Parent", pages);
    }
    let mut names = Dictionary::new();
    names.set(
        "Names",
        Object::Array(vec![Object::string_literal("a.txt"), named.into()]),
    );
    let mut tree = Dictionary::new();
    tree.set("EmbeddedFiles", Object::Dictionary(names));
    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", pages);
    catalog.set("Names", Object::Dictionary(tree));
    catalog.set("Metadata", document_xmp);
    let catalog = d.add_object(catalog);
    d.trailer.set("Root", catalog);
    d.save(path).unwrap();
}

#[test]
fn attached_files_and_xmp_data_are_deleted_from_the_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    build(&input);
    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().unwrap() = Some(dir.path().to_path_buf());
    open_document(input.to_str().unwrap(), &session).unwrap();
    let rule = RedactionRule {
        id: "r".into(),
        name: "r".into(),
        pattern: SECRET.into(),
        match_type: MatchType::Literal,
        enabled: true,
        ..Default::default()
    };
    set_rules(vec![rule], &session).unwrap();
    let output = dir.path().join("out.pdf");
    let report = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Irreversible,
            replacement_tag: "[RDT]".into(),
            output_path: output.to_string_lossy().to_string(),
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
        "job-d135",
        &session,
    )
    .expect("the job runs")
    .verification
    .expect("a report");

    let saved = Document::load(&output).unwrap();
    let mut left = Vec::new();
    for (id, object) in &saved.objects {
        if let Object::Stream(stream) = object {
            let bytes = stream
                .decompressed_content()
                .unwrap_or_else(|_| stream.content.clone());
            let text = String::from_utf8_lossy(&bytes);
            if text.contains(SECRET) || text.contains(MARK) {
                left.push((
                    *id,
                    stream
                        .dict
                        .get(b"Type")
                        .and_then(Object::as_name)
                        .ok()
                        .map(|name| String::from_utf8_lossy(name).into_owned()),
                ));
            }
        }
    }
    assert!(left.is_empty(), "data left in the output: {left:?}");
    assert!(report.passed, "{report:?}");
}
