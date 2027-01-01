//! TRD 1.4 section 29.1 (D-165): a redacted PDF must not show how long the
//! removed value was.
//!
//! Two documents that differ only in the length of the secret must give the
//! same page content once the secret is replaced by a fixed tag. Text drawn
//! after the secret is positioned from the secret's width in the source, so an
//! unmoved line gives the width away. Command path; read back with `lopdf`.

use std::path::Path;

use lopdf::{dictionary, Document, Object, Stream};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{RedactionMode, RedactionRule};
use redactify_lib::service::{
    apply_redactions, restore_document, set_rules, RedactionRequest, RestoreRequest, Session,
};

const SHORT: &str = "Zq";
const LONG: &str = "Zqxwvutsrqpo";
/// Every glyph is half an em, so a 12 pt character is 6 pt wide.
const CHAR: usize = 6;

fn write_pdf(path: &Path, content: &str, font: &str) {
    let mut d = Document::with_version("1.5");
    let pages = d.new_object_id();
    let widths = font == "Arial";
    let mut font = dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => font,
        "FirstChar" => 32, "LastChar" => 126,
    };
    if widths {
        font.set("Widths", vec![Object::Integer(500); 95]);
    }
    let font = d.add_object(font);
    let body = d.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
    let page = d.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => body,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    d.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    d.trailer.set("Root", catalog);
    d.save(path).expect("the source PDF");
}

fn page_text(path: &Path) -> String {
    let saved = Document::load(path).expect("the saved PDF");
    let page = *saved.get_pages().get(&1).expect("a page");
    String::from_utf8_lossy(&saved.get_page_content(page)).to_string()
}

/// Redact `secret`. Returns the page content before and after, and, for a
/// reversible job, the content once it is restored.
fn run(
    content: &str,
    secret: &str,
    font: &str,
    mode: &ReplacementMode,
    kind: RedactionMode,
) -> (String, String, Option<String>) {
    let directory = tempfile::tempdir().expect("a temp directory");
    let path = |name: &str| directory.path().join(name);
    let password = (kind == RedactionMode::Reversible).then_some("correct-horse-battery");
    write_pdf(&path("in.pdf"), content, font);

    let session = Session::with_folder(std::env::temp_dir());
    let rule = RedactionRule {
        id: "r".into(),
        name: "secret".into(),
        pattern: secret.into(),
        enabled: true,
        label: Some("NAME".into()),
        ..Default::default()
    };
    set_rules(vec![rule], &session).expect("the rule");
    let request: RedactionRequest = serde_json::from_value(serde_json::json!({
        "document_id": path("in.pdf"), "output_path": path("out.pdf"), "password": password,
        "mode": kind, "replacement_tag": "[RDT]", "replacement_mode": mode,
    }))
    .expect("the request");
    apply_redactions(request, "job", &session).expect("the job");
    let text = page_text(&path("out.pdf"));
    assert!(!text.contains(SHORT), "the secret is still there");

    let restored = password.map(|password| {
        restore_document(
            RestoreRequest {
                redacted_path: path("out.pdf").to_string_lossy().into(),
                recovery_path: path("out.pdf.rcpt").to_string_lossy().into(),
                password: password.into(),
                output_path: path("back.pdf").to_string_lossy().into(),
            },
            &session,
        )
        .expect("the restore");
        page_text(&path("back.pdf"))
    });
    (page_text(&path("in.pdf")), text, restored)
}

/// One secret line drawn the ways real generators draw it, above a longer line
/// that sets the page's right edge.
fn layouts(secret: &str) -> Vec<(&'static str, String)> {
    let at = (6 + secret.len()) * CHAR; // "Name: " is six characters
    let after = 72 + at;
    let em = at as f32 / 12.0;
    let wide = "m".repeat(78);
    [
        ("one operand", format!("1 0 0 1 72 700 Tm (Name: {secret} signed) Tj")),
        ("kerned array", format!("1 0 0 1 72 700 Tm [(Name: )-5({secret})5( signed)] TJ")),
        ("second Tm", format!("1 0 0 1 72 700 Tm (Name: {secret}) Tj 1 0 0 1 {after} 700 Tm ( signed) Tj")),
        ("second text object", format!("1 0 0 1 72 700 Tm (Name: {secret}) Tj ET BT /F1 12 Tf 1 0 0 1 {after} 700 Tm ( signed) Tj")),
        ("Td only", format!("72 700 Td (Name: {secret}) Tj {at} 0 Td ( signed) Tj -{at} -20 Td (next) Tj")),
        ("Tm then Td", format!("1 0 0 1 72 700 Tm (Name: {secret}) Tj {at} 0 Td ( signed) Tj 42 0 Td ( off) Tj")),
        ("Tm then Td to the next line", format!("1 0 0 1 72 700 Tm (Name: {secret}) Tj 1 0 0 1 {after} 700 Tm ( signed) Tj -{at} -20 Td (next) Tj")),
        ("Td then T*", format!("20 TL 72 700 Td (Name: {secret}) Tj {at} 0 Td ( signed) Tj T* (next) Tj")),
        ("size in the matrix", format!("/F1 1 Tf 12 0 0 12 72 700 Tm (Name: {secret}) Tj 12 0 0 12 {after} 700 Tm ( signed) Tj")),
        ("size in the matrix, Td", format!("/F1 1 Tf 12 0 0 12 72 700 Tm (Name: {secret}) Tj {em} 0 Td ( signed) Tj")),
    ]
    .into_iter()
    .map(|(name, body)| {
        (name, format!("BT /F1 12 Tf 1 0 0 1 72 600 Tm ({wide}) Tj ET BT /F1 12 Tf {body} ET"))
    })
    .collect()
}

/// Where each word starts, in points, from the text operators alone: an
/// independent walk of the stream (`BT`, `Tm`, `Td`, `TL`, `T*`, `Tf`, `Tj`,
/// `TJ`), so the check does not lean on the adapter's own reading.
fn word_starts(content: &str) -> Vec<(String, i32, i32)> {
    let document = lopdf::content::Content::decode(content.as_bytes()).expect("valid content");
    let number = |o: &Object| o.as_float().expect("a number");
    let (mut line, mut pen, mut scale) = ((0.0f32, 0.0f32), 0.0f32, 1.0f32);
    let (mut size, mut leading) = (12.0f32, 0.0f32);
    let mut glyphs: Vec<(char, f32, f32)> = Vec::new();
    for op in document.operations {
        let v = &op.operands;
        match op.operator.as_str() {
            "BT" => (line, pen, scale) = ((0.0, 0.0), 0.0, 1.0),
            "Tf" => size = number(&v[1]),
            "TL" => leading = number(&v[0]),
            "Tm" => (line, pen, scale) = ((number(&v[4]), number(&v[5])), 0.0, number(&v[0])),
            "Td" => {
                line = (
                    line.0 + number(&v[0]) * scale,
                    line.1 + number(&v[1]) * scale,
                );
                pen = 0.0;
            }
            "T*" => (line, pen) = ((line.0, line.1 - leading * scale), 0.0),
            "Tj" | "TJ" => {
                let items = match &v[0] {
                    Object::Array(items) => items.clone(),
                    one => vec![one.clone()],
                };
                for item in items {
                    match item {
                        Object::String(bytes, _) => {
                            for byte in bytes {
                                glyphs.push((byte as char, line.0 + pen * scale, line.1));
                                pen += size / 2.0;
                            }
                        }
                        kern => pen -= number(&kern) / 1000.0 * size,
                    }
                }
            }
            _ => {}
        }
    }
    let mut words: Vec<(String, i32, i32)> = Vec::new();
    let mut fresh = true;
    for (glyph, x, y) in glyphs {
        if glyph == ' ' {
            fresh = true;
        } else if fresh {
            words.push((glyph.into(), x.round() as i32, y.round() as i32));
            fresh = false;
        } else if let Some(word) = words.last_mut() {
            word.0.push(glyph);
        }
    }
    words
}

fn tag_modes() -> [ReplacementMode; 2] {
    [
        ReplacementMode::Fixed {
            value: "[RDT]".into(),
        },
        ReplacementMode::Labelled {
            prefix: "RDT".into(),
        },
    ]
}

#[test]
fn the_output_is_the_same_whatever_the_length_of_the_value() {
    let mut leaking = Vec::new();
    for mode in tag_modes() {
        for ((name, short), (_, long)) in layouts(SHORT).into_iter().zip(layouts(LONG)) {
            let after = |content: &str, secret: &str| {
                let kind = RedactionMode::Irreversible;
                word_starts(&run(content, secret, "Arial", &mode, kind).1)
            };
            if after(&short, SHORT) != after(&long, LONG) {
                leaking.push(format!("{} / {name}", mode.name()));
            }
        }
    }
    assert!(leaking.is_empty(), "the length shows in: {leaking:?}");
}

#[test]
fn only_text_after_the_tag_on_its_line_moves() {
    for mode in tag_modes() {
        for (name, content) in layouts(LONG) {
            let kind = RedactionMode::Irreversible;
            let (before, after, _) = run(&content, LONG, "Arial", &mode, kind);
            let next = |text: &str| word_starts(text).into_iter().find(|w| w.0 == "next");
            assert_eq!(next(&before), next(&after), "{} / {name}", mode.name());
        }
    }
}

/// The standard fonts may leave their width table out. A tag used to be
/// written inside the value's own operand there, and restore could not find it.
#[test]
fn a_restored_line_goes_back_to_where_it_was() {
    let mode = ReplacementMode::Fixed {
        value: "[RDT]".into(),
    };
    for font in ["Arial", "Helvetica", "Courier"] {
        for (name, content) in layouts(LONG) {
            let kind = RedactionMode::Reversible;
            let (before, _, restored) = run(&content, LONG, font, &mode, kind);
            let restored = restored.expect("a restored page");
            assert_eq!(
                word_starts(&before),
                word_starts(&restored),
                "{font} / {name}"
            );
        }
    }
}
