//! TRD 1.4 sections 29, 39 and 69 (D-170): text a page draws through a form
//! XObject is read, redacted and restored, and no copy of the form is left.
//!
//! Command path; the output is read back here with `lopdf` tokens.

use std::path::Path;

use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Dictionary, Document, Object, Stream};
use redactify_lib::models::{MatchType, RedactionRule};
use redactify_lib::service::{
    apply_redactions, restore_document, set_rules, RedactionRequest, RestoreRequest, Session,
};

const PASSWORD: &str = "correct-horse-battery";

fn font(d: &mut Document, base: &str) -> Object {
    let id = d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => base,
        "Encoding" => "WinAnsiEncoding",
    });
    id.into()
}

fn form(d: &mut Document, extra: Dictionary, resources: Dictionary, content: &str) -> Object {
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), 600.into(), 700.into()], "Resources" => resources,
    };
    dict.extend(&extra);
    d.add_object(Stream::new(dict, content.as_bytes().to_vec()))
        .into()
}

/// One page per content; every page names `F1` (Courier) and the given forms.
fn save(mut d: Document, path: &Path, forms: Dictionary, contents: &[&str]) {
    let pages = d.new_object_id();
    let courier = font(&mut d, "Courier");
    let mut kids: Vec<Object> = Vec::new();
    for content in contents {
        let stream = d.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
        let page = d.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => stream,
        });
        kids.push(page.into());
    }
    let count = kids.len() as i64;
    // Inherited resources, as many producers write them.
    d.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => kids, "Count" => count,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => dictionary! {
                "Font" => dictionary! { "F1" => courier }, "XObject" => forms,
            },
        }),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    d.trailer.set("Root", catalog);
    d.save(path).expect("the input");
}

/// Every string each page draws, with the font it is drawn in.
fn read(path: &Path) -> Vec<Vec<(String, String)>> {
    let d = Document::load(path).expect("the output opens");
    d.get_pages()
        .values()
        .map(|page| {
            let fonts = d.get_page_fonts(*page).expect("fonts");
            let content = d.get_page_content(*page);
            let (mut font, mut shown) = (String::new(), Vec::new());
            for operation in Content::decode(&content).expect("well formed").operations {
                match operation.operator.as_str() {
                    "Tf" => {
                        let name = operation.operands[0].as_name().expect("a name").to_vec();
                        let base = fonts[&name].get(b"BaseFont").and_then(Object::as_name);
                        font = String::from_utf8_lossy(base.expect("a base font")).into();
                    }
                    "Tj" => {
                        let text = operation.operands[0].as_str().expect("a string");
                        let text = String::from_utf8_lossy(text).trim().to_string();
                        if !text.is_empty() {
                            shown.push((text, font.clone()));
                        }
                    }
                    _ => {}
                }
            }
            shown
        })
        .collect()
}

struct Outcome {
    matches: usize,
    pages: Vec<Vec<(String, String)>>,
    restored: Vec<Vec<(String, String)>>,
    warnings: Vec<String>,
    /// Whether any decoded stream of the output still holds `Jane`.
    left_over: bool,
}

fn jane() -> RedactionRule {
    RedactionRule {
        id: "r".into(),
        name: "name".into(),
        pattern: "Jane".into(),
        match_type: MatchType::Literal,
        enabled: true,
        label: Some("NAME".into()),
        ..Default::default()
    }
}

fn run(d: Document, forms: Dictionary, contents: &[&str]) -> Outcome {
    let directory = tempfile::tempdir().expect("a temp directory");
    let path = |name: &str| directory.path().join(name);
    save(d, &path("in.pdf"), forms, contents);
    let session = Session::with_folder(std::env::temp_dir());
    set_rules(vec![jane()], &session).expect("the rule");
    let request: RedactionRequest = serde_json::from_value(serde_json::json!({
        "document_id": path("in.pdf"), "output_path": path("out.pdf"), "password": PASSWORD,
        "mode": "reversible", "replacement_tag": "[RDT]",
        "replacement_mode": {"kind": "labelled", "prefix": "RDT"},
    }))
    .expect("the request");
    let response = apply_redactions(request, "job", &session).expect("the job");
    let mut out = Document::load(path("out.pdf")).expect("the output opens");
    out.decompress();
    let left_over = out.objects.values().any(|object| {
        object
            .as_stream()
            .is_ok_and(|stream| stream.content.windows(4).any(|w| w == b"Jane"))
    });
    restore_document(
        RestoreRequest {
            redacted_path: path("out.pdf").to_string_lossy().into(),
            recovery_path: path("out.pdf.rcpt").to_string_lossy().into(),
            password: PASSWORD.into(),
            output_path: path("back.pdf").to_string_lossy().into(),
        },
        &session,
    )
    .expect("the restore");
    let report = response.verification.expect("a report");
    Outcome {
        matches: response.match_count,
        pages: read(&path("out.pdf")),
        restored: read(&path("back.pdf")),
        warnings: report.warnings.into_iter().map(|w| w.message).collect(),
        left_over,
    }
}

/// What the first page draws after an irreversible job.
fn operations_after(d: Document, forms: Dictionary, content: &str) -> Vec<Operation> {
    let directory = tempfile::tempdir().expect("a temp directory");
    let (input, output) = (
        directory.path().join("in.pdf"),
        directory.path().join("out.pdf"),
    );
    save(d, &input, forms, &[content]);
    let session = Session::with_folder(std::env::temp_dir());
    set_rules(vec![jane()], &session).expect("the rule");
    let request: RedactionRequest = serde_json::from_value(serde_json::json!({
        "document_id": input, "output_path": output, "password": null, "mode": "irreversible",
        "replacement_tag": "[RDT]", "replacement_mode": {"kind": "labelled", "prefix": "RDT"},
    }))
    .expect("the request");
    apply_redactions(request, "job", &session).expect("the job");
    let d = Document::load(&output).expect("the output opens");
    let content = d.get_page_content(d.get_pages()[&1]);
    Content::decode(&content).expect("well formed").operations
}

/// F38 (D-184): a value drawn as back-to-back pieces is redacted and restored.
#[test]
fn a_value_drawn_as_two_pieces_is_redacted_and_restored() {
    let outcome = run(
        Document::with_version("1.7"),
        dictionary! {},
        &["BT /F1 12 Tf 1 0 0 1 40 700 Tm (Ja) Tj (ne) Tj ( Doe) Tj ET"],
    );
    assert_eq!(outcome.matches, 1);
    let page = texts(&outcome.pages[0]);
    assert!(!page.contains("Ja") && !page.contains("ne "), "got: {page}");
    assert!(page.contains("Doe"), "got: {page}");
    let back: String = texts(&outcome.restored[0]).split(' ').collect();
    assert!(back.contains("JaneDoe"), "got: {back}");
}

fn texts(page: &[(String, String)]) -> String {
    let shown: Vec<&str> = page.iter().map(|(text, _)| text.as_str()).collect();
    shown.join(" ")
}

/// A form drawn by a form, on two pages, naming its own font `F1` like the
/// page's, and a drawing with no text, which stays a form.
#[test]
fn text_in_nested_forms_is_redacted_and_restored_in_its_own_font() {
    let mut d = Document::with_version("1.5");
    let times = font(&mut d, "Times-Roman");
    let inner = form(
        &mut d,
        dictionary! { "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 20.into(), 30.into()] },
        dictionary! { "Font" => dictionary! { "F1" => times } },
        "BT /F1 12 Tf 1 0 0 1 10 600 Tm (Dear Jane) Tj ET",
    );
    let outer = form(
        &mut d,
        dictionary! {},
        dictionary! { "XObject" => dictionary! { "In" => inner } },
        "q /In Do Q",
    );
    let logo = form(&mut d, dictionary! {}, dictionary! {}, "0 0 9 9 re f");
    let done = run(
        d,
        dictionary! { "Out" => outer, "Logo" => logo },
        &[
            "/Logo Do BT /F1 10 Tf 1 0 0 1 10 60 Tm (page Jane) Tj ET /Out Do",
            "q /Out Do Q BT /F1 10 Tf 1 0 0 1 10 60 Tm (last) Tj ET",
        ],
    );
    assert_eq!(done.matches, 3);
    assert!(!done.left_over);
    assert_eq!(
        texts(&done.pages[0]),
        "page [RDT-NAME-0001] Dear [RDT-NAME-0001]"
    );
    assert_eq!(texts(&done.pages[1]), "Dear [RDT-NAME-0001] last");
    assert_eq!(texts(&done.restored[0]), "page Jane Dear Jane");
    let fonts: Vec<&str> = done.restored[0].iter().map(|(_, f)| f.as_str()).collect();
    assert_eq!(fonts, ["Courier", "Courier", "Times-Roman", "Times-Roman"]);
    assert_eq!(done.pages[1].last().expect("text").1, "Courier");
}

/// Two forms with text at the same coordinates of their own are drawn far
/// apart: a tag in one must not move the text of the other.
#[test]
fn a_tag_in_one_form_does_not_move_text_in_another() {
    let mut d = Document::with_version("1.5");
    let mut placed = |text: &str, y: i64| {
        let helvetica = font(&mut d, "Helvetica");
        form(
            &mut d,
            dictionary! { "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into(), y.into()] },
            dictionary! { "Font" => dictionary! { "F1" => helvetica } },
            &format!("BT /F1 12 Tf 1 0 0 1 10 10 Tm ({text}) Tj 1 0 0 1 200 10 Tm (end) Tj ET"),
        )
    };
    let forms = dictionary! { "A" => placed("Jane", 0), "B" => placed("plain", 400) };
    let ends: Vec<f32> = operations_after(d, forms, "/A Do /B Do")
        .iter()
        .filter(|operation| operation.operator == "Tm")
        .map(|operation| operation.operands[4].as_float().expect("a number"))
        .collect();
    assert_eq!(ends.len(), 4);
    assert!(ends[1] != 200.0, "the tag moves the rest of its own line");
    assert_eq!(ends[2..], [10.0, 200.0]);
}

/// A form that draws itself cannot be written out. It must end, and the page
/// must be reported rather than passed over.
#[test]
fn a_form_that_draws_itself_is_reported() {
    let mut d = Document::with_version("1.5");
    let own = d.new_object_id();
    let helvetica = font(&mut d, "Helvetica");
    d.objects.insert(
        own,
        Object::Stream(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "Resources" => dictionary! {
                    "Font" => dictionary! { "F1" => helvetica },
                    "XObject" => dictionary! { "Me" => own },
                },
            },
            b"BT /F1 9 Tf (loop) Tj ET /Me Do /Me Do".to_vec(),
        )),
    );
    let done = run(
        d,
        dictionary! { "Me" => own },
        &["BT /F1 9 Tf 1 0 0 1 9 9 Tm (Jane) Tj ET /Me Do"],
    );
    assert_eq!(done.matches, 1);
    let reported = done.warnings.iter().any(|w| w.contains("form object"));
    assert!(reported, "{:?}", done.warnings);
}

/// Text on a hidden layer stays on that layer.
#[test]
fn a_form_on_a_layer_keeps_its_layer() {
    let mut d = Document::with_version("1.5");
    let helvetica = font(&mut d, "Helvetica");
    let layer =
        d.add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("L") });
    let hidden = form(
        &mut d,
        dictionary! { "OC" => layer },
        dictionary! { "Font" => dictionary! { "F1" => helvetica } },
        "BT /F1 9 Tf 1 0 0 1 9 9 Tm (Jane) Tj ET",
    );
    let operations = operations_after(d, dictionary! { "H" => hidden }, "/H Do");
    let marked = operations
        .iter()
        .find(|o| o.operator == "BDC")
        .expect("the layer");
    assert_eq!(marked.operands[0].as_name().expect("a tag"), b"OC");
    assert_eq!(operations.last().expect("operators").operator, "EMC");
}

/// F19: a text form the page lists but never draws is not shown, so it must
/// not ship with its text.
#[test]
fn a_listed_form_that_is_never_drawn_leaves_no_text() {
    let mut d = Document::with_version("1.5");
    let hidden = form(
        &mut d,
        dictionary! {},
        dictionary! {},
        "BT /F1 12 Tf 1 0 0 1 10 600 Tm (Jane hidden) Tj ET",
    );
    let done = run(
        d,
        dictionary! { "Hidden" => hidden },
        &["BT /F1 10 Tf 1 0 0 1 10 60 Tm (page Jane) Tj ET"],
    );
    assert!(!done.left_over, "the undrawn form's text shipped");
}

/// F40: a form whose `/Subtype` is stored as its own object is still a form.
#[test]
fn a_form_with_an_indirect_subtype_is_redacted() {
    let mut d = Document::with_version("1.5");
    let kind = d.add_object(Object::Name(b"Form".to_vec()));
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => kind,
        "BBox" => vec![0.into(), 0.into(), 600.into(), 700.into()],
    };
    dict.set("Resources", dictionary! {});
    let text = b"BT /F1 12 Tf 1 0 0 1 10 600 Tm (Dear Jane) Tj ET".to_vec();
    let id: Object = d.add_object(Stream::new(dict, text)).into();
    let done = run(d, dictionary! { "Fm" => id }, &["/Fm Do"]);
    assert!(!done.left_over, "the form's text shipped");
}

/// F39: a nested form whose own resources lack the name it draws falls back
/// to the page's, as PDFium does, so that text is read too.
#[test]
fn a_nested_form_found_through_the_page_resources_is_redacted() {
    let mut d = Document::with_version("1.5");
    let inner = form(
        &mut d,
        dictionary! {},
        dictionary! {},
        "BT /F1 12 Tf 1 0 0 1 10 600 Tm (Dear Jane) Tj ET",
    );
    let outer = form(
        &mut d,
        dictionary! {},
        dictionary! { "ProcSet" => vec![Object::Name(b"PDF".to_vec())] },
        "q /In Do Q",
    );
    let done = run(
        d,
        dictionary! { "Out" => outer, "In" => inner },
        &["/Out Do"],
    );
    assert!(!done.left_over, "the nested form's text shipped");
}
