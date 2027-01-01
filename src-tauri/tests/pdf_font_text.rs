//! TRD 1.4 sections 29.1, 39 and 69 (D-168): text a PDF draws through its
//! fonts' own codes is read, redacted and restored like any other text, and
//! several tags in one operand leave a well-formed stream.
//!
//! Command path; the output is read back here with `lopdf` tokens and a glyph
//! table of this test's own, not with the app's reader.

use std::path::Path;

use lopdf::content::Content;
use lopdf::{dictionary, Dictionary, Document, Object, Stream};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule};
use redactify_lib::service::{
    apply_redactions, restore_document, set_rules, RedactionRequest, RestoreRequest, Session,
};

/// The glyph code this test's composite font draws `ch` with: an arbitrary
/// shift, so a code read as a character is never the right one.
fn glyph(ch: char) -> u16 {
    ch as u16 - 29
}

fn cid_hex(text: &str) -> String {
    let digits: String = text.chars().map(|c| format!("{:04X}", glyph(c))).collect();
    format!("<{digits}>")
}

fn hex(text: &str) -> String {
    let digits: String = text.bytes().map(|b| format!("{b:02x}")).collect();
    format!("<{digits}>")
}

/// `F1` is Helvetica with no widths, `F2` a simple font with widths, `C2_0` a
/// composite font with a `/ToUnicode` map, `C2_1` the same without one.
fn write_pdf(path: &Path, contents: &[&str]) {
    let mut d = Document::with_version("1.5");
    let pages = d.new_object_id();
    let helvetica = d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let arial = d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "Arial",
        "FirstChar" => 32, "LastChar" => 126, "Encoding" => "WinAnsiEncoding",
        "Widths" => vec![Object::Integer(500); 95],
    });
    let unmeasured = d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type3", "Encoding" => "WinAnsiEncoding",
        "FontMatrix" => vec![0.001.into(), 0.into(), 0.into(), 0.001.into(), 0.into(), 0.into()],
    });
    let map = d.add_object(Stream::new(
        dictionary! {},
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
          /CMapName /T def /CMapType 2 def\n\
          1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
          1 beginbfrange <0003><0061>\n<0020> endbfrange\n\
          endcmap end end"
            .to_vec(),
    ));
    let descendant = d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "AAAAAA+Arial",
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"),
            "Ordering" => Object::string_literal("Identity"), "Supplement" => 0,
        },
        "DW" => 500, "CIDToGIDMap" => "Identity",
    });
    let mut composite = dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "AAAAAA+Arial",
        "Encoding" => "Identity-H", "DescendantFonts" => vec![descendant.into()],
    };
    let unmapped = d.add_object(composite.clone());
    composite.set("ToUnicode", map);
    let composite = d.add_object(composite);
    let bodies: Vec<Object> = contents
        .iter()
        .map(|c| {
            d.add_object(Stream::new(Dictionary::new(), c.as_bytes().to_vec()))
                .into()
        })
        .collect();
    let page = d.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => bodies,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    });
    // On the parent: a page may inherit its resources.
    d.objects.insert(
        pages,
        dictionary! {
            "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()],
            "Resources" => dictionary! { "Font" => dictionary! {
                "F1" => helvetica, "F2" => arial, "C2_0" => composite, "C2_1" => unmapped,
                "T3" => unmeasured,
            } },
        }
        .into(),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    d.trailer.set("Root", catalog);
    d.save(path).expect("the source PDF");
}

/// The page's text, drawn operand by operand, every operator name, and the
/// sideways moves of its `Td`s.
fn read(path: &Path) -> (String, Vec<String>, Vec<f32>) {
    let saved = Document::load(path).expect("the saved PDF");
    let page = *saved.get_pages().get(&1).expect("a page");
    let content = saved.get_page_content(page);
    let mut text = String::new();
    let mut font = Vec::new();
    let mut operators = Vec::new();
    let mut moves = Vec::new();
    for operation in Content::decode(&content)
        .expect("a well-formed stream")
        .operations
    {
        operators.push(operation.operator.clone());
        match operation.operator.as_str() {
            "Tf" => font = operation.operands[0].as_name().expect("a font").to_vec(),
            "Td" => moves.push(operation.operands[0].as_float().expect("a number")),
            "Tm" => text.push('\n'),
            "Tj" | "TJ" => {
                let shown = match &operation.operands[0] {
                    Object::Array(items) => items.clone(),
                    other => vec![other.clone()],
                };
                for item in shown {
                    let Object::String(bytes, _) = item else {
                        continue;
                    };
                    if font.starts_with(b"C2_") {
                        text.extend(bytes.chunks(2).map(|pair| {
                            let code = u16::from_be_bytes([pair[0], pair[1]]);
                            char::from_u32(u32::from(code) + 29).expect("a character")
                        }));
                    } else {
                        text.extend(bytes.iter().map(|&b| b as char));
                    }
                }
            }
            _ => {}
        }
    }
    (text, operators, moves)
}

struct Outcome {
    matches: usize,
    text: String,
    operators: Vec<String>,
    moves: Vec<f32>,
    restored: Option<String>,
    passed: bool,
    warnings: Vec<String>,
}

fn run(contents: &[&str], pattern: &str, mode: ReplacementMode, kind: RedactionMode) -> Outcome {
    let directory = tempfile::tempdir().expect("a temp directory");
    let path = |name: &str| directory.path().join(name);
    let password = (kind == RedactionMode::Reversible).then_some("correct-horse-battery");
    write_pdf(&path("in.pdf"), contents);
    let session = Session::with_folder(std::env::temp_dir());
    let rule = RedactionRule {
        id: "r".into(),
        name: "secret".into(),
        pattern: pattern.into(),
        match_type: if pattern.starts_with(char::is_alphabetic) || !pattern.is_ascii() {
            MatchType::Literal
        } else {
            MatchType::Regex
        },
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
    let response = apply_redactions(request, "job", &session).expect("the job");
    let report = response.verification.expect("a verification report");
    let (text, operators, moves) = read(&path("out.pdf"));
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
        .unwrap_or_else(|e| panic!("{e:?} restoring {text:?} from {contents:?}"));
        read(&path("back.pdf")).0
    });
    Outcome {
        matches: response.match_count,
        text,
        operators,
        moves,
        restored,
        passed: report.passed,
        warnings: report.warnings.into_iter().map(|w| w.message).collect(),
    }
}

fn labelled() -> ReplacementMode {
    ReplacementMode::Labelled {
        prefix: "RDT".into(),
    }
}

/// `shown` between an ordinary start and end, in one text object.
fn page(font: &str, shown: &str) -> String {
    format!("BT /{font} 11 Tf 1 0 0 1 72 700 Tm {shown} ET")
}

fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Three values side by side in one operand: every tag is written, every value
/// is gone, and nothing but the operators the page needs is in the stream.
#[test]
fn adjacent_values_in_one_operand_each_get_a_whole_tag() {
    let line = "GB29 NWBK 6016 1331 9268 19 ok.";
    let escaped = r"\(GB29\) NWBK 6016 1331 9268 19 \(ok\).";
    for (font, shown, expected) in [
        ("F1", format!("({line}) Tj"), "GB29 NWBK @ @ @ 19 ok."),
        ("F2", format!("({line}) Tj"), "GB29 NWBK @ @ @ 19 ok."),
        (
            "F2",
            format!("({escaped}) Tj"),
            "(GB29) NWBK @ @ @ 19 (ok).",
        ),
        ("F2", format!("[({line})] TJ"), "GB29 NWBK @ @ @ 19 ok."),
        (
            "F2",
            "[(GB29 NW)3(BK 60)-4(16 13)5(31 92)2(68 19 ok.)] TJ".to_string(),
            "GB29 NWBK @ @ @ 19 ok.",
        ),
        ("F1", format!("{} Tj", hex(line)), "GB29 NWBK @ @ @ 19 ok."),
        (
            "C2_0",
            format!("{} Tj", cid_hex(line)),
            "GB29 NWBK @ @ @ 19 ok.",
        ),
        (
            "C2_0",
            format!("[{}] TJ", cid_hex(line)),
            "GB29 NWBK @ @ @ 19 ok.",
        ),
    ] {
        let done = run(
            &[&page(font, &shown)],
            r"\b[1-9]\d{3}\b",
            labelled(),
            RedactionMode::Irreversible,
        );
        let mut expected = expected.to_string();
        for number in 1..=3 {
            expected = expected.replacen('@', &format!("[RDT-NAME-000{number}]"), 1);
        }
        assert_eq!(squeeze(&done.text), expected, "{shown}");
        for operator in &done.operators {
            let known = ["BT", "ET", "Tf", "Tm", "Td", "Tj", "TJ"];
            assert!(known.contains(&operator.as_str()), "{operator} in {shown}");
        }
        assert!(done.passed, "{shown}: {:?}", done.warnings);
    }
}

/// The same line, however a generator writes it, is redacted and restored.
#[test]
fn hex_and_composite_font_text_is_redacted_and_restored() {
    let line = "Name: Jane (x) signed";
    let split = ["Name: Ja", "ne (x) si", "gned"];
    let cid = split.map(cid_hex).join("-3 ");
    let spaced = cid_hex(line).replace("00", "\n00");
    for (font, shown) in [
        ("F1", format!("{} Tj", hex(line))),
        ("F2", format!("[{}] TJ", split.map(hex).join("4"))),
        ("C2_0", format!("{} Tj", cid_hex(line))),
        ("C2_0", format!("{spaced} Tj")),
        ("C2_0", format!("[{cid}] TJ")),
    ] {
        let source = page(font, &shown);
        for mode in [
            labelled(),
            ReplacementMode::Fixed {
                value: "[RDT]".into(),
            },
        ] {
            let tag = match mode {
                ReplacementMode::Labelled { .. } => "[RDT-NAME-0001]",
                _ => "[RDT]",
            };
            let done = run(&[&source], "Jane", mode, RedactionMode::Reversible);
            assert_eq!(done.matches, 1, "{shown}");
            assert_eq!(
                squeeze(&done.text),
                format!("Name: {tag} (x) signed"),
                "{shown}"
            );
            assert!(done.passed, "{shown}: {:?}", done.warnings);
            let restored = done.restored.expect("restored text");
            assert_eq!(squeeze(&restored), line, "{shown}");
        }
        let blank = ReplacementMode::Blank { fill: ' ' };
        let done = run(&[&source], "Jane", blank, RedactionMode::Irreversible);
        assert_eq!(squeeze(&done.text), "Name: (x) signed", "blank {shown}");
    }
}

/// Composite text is also written as a literal string, where a code's bytes can
/// be a delimiter, an escape or the name of an operator.
#[test]
fn composite_text_in_a_literal_string_is_redacted() {
    let line = "Name: Jane (x) EDn signed";
    let literal: String = line
        .chars()
        .flat_map(|c| glyph(c).to_be_bytes())
        .map(|b| match b {
            b'(' | b')' | b'\\' => format!("\\{}", b as char),
            0 => "\\000".into(),
            _ => (b as char).to_string(),
        })
        .collect();
    let done = run(
        &[&page("C2_0", &format!("({literal}) Tj"))],
        "Jane",
        labelled(),
        RedactionMode::Reversible,
    );
    assert_eq!(squeeze(&done.text), "Name: [RDT-NAME-0001] (x) EDn signed");
    assert_eq!(squeeze(&done.restored.expect("restored")), line);
}

/// A WinAnsi byte above 0x7F is the character it draws, not a Latin-1 code.
#[test]
fn a_euro_sign_is_matched_and_a_pound_sign_beside_a_tag_survives() {
    let done = run(
        &[&page("F1", r"(Paid \243 then \200500 off) Tj")],
        "\u{20ac}500",
        labelled(),
        RedactionMode::Reversible,
    );
    assert_eq!(squeeze(&done.text), "Paid \u{a3} then [RDT-NAME-0001] off");
    let back = squeeze(&done.restored.expect("restored"));
    assert_eq!(back, "Paid \u{a3} then \u{80}500 off");
}

/// Every content stream of a page is rewritten, not only the first.
#[test]
fn a_value_in_a_later_content_stream_does_not_survive() {
    let one = page("F2", "(first Jane) Tj");
    let two = page("F2", "(then Jane) Tj").replace("700", "680");
    for mode in [labelled(), ReplacementMode::Blank { fill: ' ' }] {
        let done = run(&[&one, &two], "Jane", mode, RedactionMode::Irreversible);
        assert!(!done.text.contains("Jane"), "{}", done.text);
        assert_eq!(done.text.matches("first").count(), 1, "{}", done.text);
        assert_eq!(done.text.matches("then").count(), 1, "{}", done.text);
    }
}

/// A value split over separately placed operators, the way Chrome writes one:
/// every piece goes, and the text after it starts where the tag ends.
#[test]
fn a_value_split_over_operators_leaves_no_piece_and_no_overlap() {
    // `F2` and `C2_0` draw every character half an em wide: 5.5 pt at 11 pt.
    // `C2_0` cannot draw the tag, 92.29 pt wide in either font that can. It is
    // fitted to the line's height (TRD 29.1): an installed Arial by 0.9 / 0.905,
    // else (Linux) the standard Helvetica by 0.25 / 0.299.
    for (font, tag_widths, show) in [
        (
            "F2",
            &[82.5_f32][..],
            (|t| format!("({t}) Tj")) as fn(&str) -> String,
        ),
        ("C2_0", &[91.76, 77.166], |t| format!("{} Tj", cid_hex(t))),
    ] {
        let page = |value: [&str; 2]| {
            // Kerned: the second piece starts 1 pt inside the first.
            let next = 5.5 * value[0].len() as f32 - 1.0;
            let (first, second) = (show(value[0]), show(&format!("{} ok", value[1])));
            // A full line sets the page's text width, so the tag has room.
            let full = show(&".".repeat(80));
            format!(
                "BT /{font} 11 Tf 1 0 0 1 72 700 Tm {first} {next} 0 Td {second} \
                 1 0 0 1 72 600 Tm {full} ET"
            )
        };
        let short = run(
            &[&page(["Ja", "ne"])],
            "Jane",
            labelled(),
            RedactionMode::Reversible,
        );
        let shown = |text: &str| squeeze(text.trim_end_matches(['.', '\n']));
        assert_eq!(shown(&short.text), "[RDT-NAME-0001] ok");
        assert_eq!(shown(&short.restored.expect("restored")), "Jane ok");
        let long = run(
            &[&page(["Janexx", "xxxxxx"])],
            "Janexxxxxxxx",
            labelled(),
            RedactionMode::Irreversible,
        );
        assert_eq!(short.moves, long.moves, "{font}: the gap shows the length");
        // The text after the tag starts where the tag ends.
        assert!(
            tag_widths.iter().any(|w| (short.moves[0] - w).abs() < 0.01),
            "{font}: {:?}",
            short.moves
        );
    }
    // A font whose widths nothing gives: the pieces still all go.
    for shown in ["[(Ja)3(ne) 4( ok)] TJ", "(Ja) Tj 11 0 Td (ne ok) Tj"] {
        let done = run(
            &[&page("T3", shown)],
            "Jane",
            labelled(),
            RedactionMode::Irreversible,
        );
        assert_eq!(squeeze(&done.text), "[RDT-NAME-0001] ok", "{shown}");
    }
}

/// Text with no route to Unicode is reported, never passed over in silence.
#[test]
fn a_composite_font_without_a_map_is_reported() {
    let source = page("C2_1", &format!("{} Tj", cid_hex("Jane")));
    let done = run(&[&source], "Jane", labelled(), RedactionMode::Irreversible);
    assert_eq!(done.matches, 0);
    assert!(
        done.warnings
            .iter()
            .any(|w| w.contains("could not be read as text")),
        "{:?}",
        done.warnings
    );
}
