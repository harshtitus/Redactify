//! End-to-end check for a labelled, reversible DOCX job through the application
//! service (TRD sections 30, 38 and 43).
//!
//! Ignored by default because it needs `test.docx` on disk. Run it with:
//!
//! ```text
//! cargo test --test docx_end_to_end -- --ignored --nocapture
//! ```
//!
//! The job is exactly the one a user runs: two literal rules (`total`,
//! `proposal`), `Labelled { prefix: "REDACTED" }`, reversible mode. It asserts
//! on the OUTPUT file, never on `verification.passed` alone, because
//! verification re-runs the rules over the redacted document and a run that
//! detected nothing would pass vacuously.

use std::io::Read;
use std::path::{Path, PathBuf};

use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{
    apply_redactions, restore_document, set_rules, RedactionRequest, RestoreRequest, Session,
};
use regex::Regex;

/// The editor's own rule shape: literal, case-insensitive, not whole-word, no
/// label, so a custom rule is numbered under the generic noun.
fn rule(id: &str, pattern: &str) -> RedactionRule {
    RedactionRule {
        id: id.to_string(),
        name: pattern.to_string(),
        pattern: pattern.to_string(),
        match_type: MatchType::Literal,
        case_sensitive: false,
        whole_word: false,
        enabled: true,
        replacement: None,
        category: RuleCategory::Custom,
        priority: 0,
        confidence: None,
        label: None,
        ..Default::default()
    }
}

fn repo_root() -> PathBuf {
    // tests/ -> src-tauri/ -> repo root
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("a parent directory")
        .to_path_buf()
}

/// The reference `test.docx`, verified by hash (docs/CLAUDE_BUILD_HASHES.md).
/// The root copy can be swapped or stale; a different file must fail here, not
/// as a confusing count further down.
fn reference_docx() -> PathBuf {
    use sha2::{Digest, Sha256};
    let path = repo_root().join("test.docx");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("test.docx is required at {}: {error}", path.display()));
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "4c51056742be55a37abaacef2bce29a9bb8e7d1794053a1615ee6f680fc27913",
        "{} is not the reference document",
        path.display()
    );
    // D-179: test sessions choose the temp folder, so run on a verified copy.
    let folder = std::env::temp_dir().join(format!("redactify-docx-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a temp folder");
    let copy = folder.join(format!("test-{:?}.docx", std::thread::current().id()));
    std::fs::write(&copy, &bytes).expect("a copy of test.docx");
    copy
}
fn members(path: &Path) -> Vec<(String, Vec<u8>)> {
    let file = std::fs::File::open(path).expect("the package opens");
    let mut archive = zip::ZipArchive::new(file).expect("a ZIP container");
    let mut out = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("a member");
        let name = entry.name().expect("a member name").to_string();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("member bytes");
        out.push((name, bytes));
    }
    out
}

fn member_text(path: &Path, name: &str) -> String {
    members(path)
        .into_iter()
        .find(|(member, _)| member == name)
        .map(|(_, bytes)| String::from_utf8_lossy(&bytes).to_string())
        .unwrap_or_else(|| panic!("member {name} is present"))
}

/// The run bodies of a `word/document.xml` part, in document order.
///
/// An independent implementation of the exact-name rule (the crate's own
/// extractor is not used here), so a shared bug cannot hide the defect.
fn run_bodies(xml: &str) -> Vec<String> {
    let pattern = Regex::new(r"(?s)<w:t(?:\s[^>]*)?>(.*?)</w:t>").expect("a valid pattern");
    pattern
        .captures_iter(xml)
        .map(|capture| capture[1].to_string())
        .collect()
}

/// The index of a tag's closing `>`, skipping quoted attribute values.
fn tag_end(xml: &str, start: usize) -> Option<usize> {
    let bytes = xml.as_bytes();
    let mut index = start + 1;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(index),
            None => {}
        }
        index += 1;
    }
    None
}

/// A minimal XML well-formedness check: every element must be closed in order.
fn xml_is_well_formed(xml: &str) -> Result<(), String> {
    let mut stack: Vec<String> = Vec::new();
    let bytes = xml.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        if xml[index..].starts_with("<!--") {
            match xml[index..].find("-->") {
                Some(end) => {
                    index += end + 3;
                    continue;
                }
                None => return Err("unterminated comment".to_string()),
            }
        }
        if xml[index..].starts_with("<![CDATA[") {
            match xml[index..].find("]]>") {
                Some(end) => {
                    index += end + 3;
                    continue;
                }
                None => return Err("unterminated CDATA".to_string()),
            }
        }
        if xml[index..].starts_with("<?") {
            match xml[index..].find("?>") {
                Some(end) => {
                    index += end + 2;
                    continue;
                }
                None => return Err("unterminated processing instruction".to_string()),
            }
        }
        if xml[index..].starts_with("<!") {
            match xml[index..].find('>') {
                Some(end) => {
                    index += end + 1;
                    continue;
                }
                None => return Err("unterminated declaration".to_string()),
            }
        }
        let Some(end) = tag_end(xml, index) else {
            return Err("unterminated tag".to_string());
        };
        let inner = &xml[index + 1..end];
        index = end + 1;
        if let Some(name) = inner.strip_prefix('/') {
            let name = name.trim();
            match stack.pop() {
                Some(open) if open == name => {}
                Some(open) => {
                    return Err(format!(
                        "mismatched tag: expected </{open}>, found </{name}>"
                    ))
                }
                None => return Err(format!("unexpected closing tag </{name}>")),
            }
        } else if inner.trim_end().ends_with('/') {
            // Self-closing.
        } else {
            let name = inner.split_whitespace().next().unwrap_or("").to_string();
            if name.is_empty() {
                return Err("empty tag name".to_string());
            }
            stack.push(name);
        }
    }
    if stack.is_empty() {
        Ok(())
    } else {
        Err(format!("unclosed tag <{}>", stack.last().unwrap()))
    }
}

/// A minimal but structurally valid DOCX, built in the test: the same shape
/// the crate's adapter tests use, so no fixture file is needed.
fn write_minimal_docx(path: &Path, document: &str) {
    use std::io::Write as _;
    let file = std::fs::File::create(path).expect("create the input");
    let mut writer = zip::ZipWriter::new(file);
    let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    writer
        .start_file("[Content_Types].xml", options)
        .expect("member");
    writer
        .write_all(b"<?xml version=\"1.0\"?><Types/>")
        .expect("content types");
    writer
        .start_file("word/document.xml", options)
        .expect("member");
    writer.write_all(document.as_bytes()).expect("document");
    writer.finish().expect("finish");
}

#[test]
fn an_empty_label_prefix_yields_the_short_tag_in_a_docx_job() {
    // The short-tag option: an empty labelled prefix must reach the pipeline
    // through the service (the same plumbing the GUI command uses) and come out
    // as `[<LABEL>-<NNNN>]`, with no default `REDACTED` segment.
    let directory = tempfile::tempdir().expect("a temp directory");
    let input = directory.path().join("in.docx");
    write_minimal_docx(
        &input,
        "<w:document><w:body><w:p><w:r><w:t>proposal total</w:t></w:r></w:p></w:body></w:document>",
    );

    let session = Session::with_folder(std::env::temp_dir());
    set_rules(
        vec![rule("rule-1", "proposal"), rule("rule-2", "total")],
        &session,
    )
    .expect("the rules are accepted");

    let output = directory.path().join("out.docx");
    let response = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: String::new(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-1",
        &session,
    )
    .expect("the job runs");

    assert_eq!(response.match_count, 2);
    assert_eq!(response.status, "Completed");
    let report = response.verification.expect("a verification report");
    assert!(report.passed, "{report:?}");

    let xml = member_text(&output, "word/document.xml");
    // The label is the rule's coarse semantic category: `proposal` is a
    // communication noun (DOC), and `total` is category-ambiguous with nothing
    // in this one-word document to disambiguate it, so it keeps the generic
    // noun. The prefix is what this test is about -- an empty one must yield the
    // short `[<LABEL>-<NNNN>]` form.
    // TRD 13.1: one label chain, rule label else ENTITY.
    assert!(
        xml.contains("[ENTITY-0001]"),
        "expected the short tag, got: {xml}"
    );
    assert!(
        xml.contains("[ENTITY-0002]"),
        "expected the generic tag, got: {xml}"
    );
    assert!(
        !xml.contains("[REDACTED"),
        "the default prefix must not appear when the prefix is empty: {xml}"
    );
    assert_eq!(
        xml_is_well_formed(&xml),
        Ok(()),
        "the document must stay well-formed"
    );
}

/// The text content of a part: markup removed, tags this job wrote removed.
fn content_text(raw: &str) -> String {
    let markup = Regex::new(r"<[^>]*>").expect("a valid pattern");
    // Every tag the job can write: the fixed tag, a prefixed labelled tag, and
    // the short `[<LABEL>-<NNNN>]` form. A form left out here is counted as a
    // survivor, which reads as a leak that is not there.
    let tags = Regex::new(r"\[RDT[A-Za-z0-9-]*\]|\[[A-Z]+-[0-9]{4,}\]").expect("a valid pattern");
    tags.replace_all(&markup.replace_all(raw, ""), "")
        .to_string()
}

/// The reconstructed text of a package: every part's run bodies concatenated.
fn package_logical_text(path: &Path) -> String {
    members(path)
        .into_iter()
        .filter(|(name, _)| name.ends_with(".xml"))
        .map(|(_, bytes)| run_bodies(&String::from_utf8_lossy(&bytes)).concat())
        .collect()
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack
        .to_lowercase()
        .matches(&needle.to_lowercase())
        .count()
}

/// The paragraph that holds `marker`, from its `<w:p` to its `</w:p>`.
///
/// The element name is matched exactly, so `<w:pPr>` is not read as a
/// paragraph.
fn paragraph_containing(xml: &str, marker: &str) -> String {
    for chunk in xml.split("</w:p>") {
        if !chunk.contains(marker) {
            continue;
        }
        let mut search = 0usize;
        while let Some(offset) = chunk[search..].find("<w:p") {
            let at = search + offset;
            let after = chunk[at + 4..].chars().next();
            if matches!(after, Some(' ') | Some('>')) {
                return chunk[at..].to_string();
            }
            search = at + 4;
        }
    }
    panic!("no paragraph holds {marker:?}");
}

/// The `<w:rPr>` body of the run whose text holds `marker`.
fn run_props_holding(paragraph: &str, marker: &str) -> String {
    let runs = Regex::new(r"(?s)<w:r(?:\s[^>]*)?>(.*?)</w:r>").expect("a valid pattern");
    let props = Regex::new(r"(?s)<w:rPr>(.*?)</w:rPr>").expect("a valid pattern");
    for capture in runs.captures_iter(paragraph) {
        if capture[1].contains(marker) {
            return props
                .captures(&capture[1])
                .map(|props| props[1].to_string())
                .unwrap_or_default();
        }
    }
    panic!("no run holds {marker:?}");
}

/// The half-point size `w:rPr` declares, if it declares one.
fn declared_size(props: &str) -> Option<u32> {
    let size = Regex::new(r#"<w:sz w:val="(\d+)"/>"#).expect("a valid pattern");
    size.captures(props)?.get(1)?.as_str().parse().ok()
}

/// Run the job the user runs, through the application service: two literal
/// rules (`total`, `proposal`), `Labelled { prefix: "RDT" }`, reversible,
/// and write the output to `output`.
fn run_labelled_job(input: &Path, output: &Path) -> redactify_lib::service::RedactionResponse {
    let session = Session::with_folder(std::env::temp_dir());
    set_rules(
        vec![rule("rule-1", "total"), rule("rule-2", "proposal")],
        &session,
    )
    .expect("the rules are accepted");

    apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: Some("correct-horse-battery".into()),
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-2",
        &session,
    )
    .expect("the job runs")
}

/// A tag wider than the value it replaces is written in its own run at a
/// smaller size, so the cover title stays one line.
///
/// Written into the value's own run, `[REDACTED-NOUN-0001]` made the 36 pt
/// title grow from one line to three and pushed the deadline paragraph off page
/// 1: Word measured the document at 22 pages instead of 21.
#[test]
fn the_cover_title_tag_is_fitted_smaller_than_the_title() {
    let input = reference_docx();

    let directory = tempfile::tempdir().expect("a temp directory");
    let output = directory.path().join("test-1.docx");
    run_labelled_job(&input, &output);

    let xml = member_text(&output, "word/document.xml");
    // Extract the paragraph containing "Full Project" and strip XML tags to get text.
    let title_xml = paragraph_containing(&xml, "Full Project");
    // Strip all XML tags to get the text content, since the tag may be split across <w:t> elements.
    let markup = Regex::new(r"<[^>]*>").expect("a valid pattern");
    let title = markup.replace_all(&title_xml, "").to_string();
    assert!(
        title.contains("RDT-"),
        "the title paragraph must still hold the tag: {title}"
    );
    // The tag's own run is smaller than the title's 36 pt (72 half-points) and
    // records the size it replaced.
    //
    // The expected size is derived from the tag actually written rather than
    // pinned: the tag's label comes from the semantic stage (`proposal` was
    // `NOUN`, now `DOC`), and each label gives a different width. Pinning 22
    // broke on that unrelated change while the fit itself was still right.
    let tag_text = Regex::new(r"\[RDT-[^\s\]]*\]")
        .expect("a valid pattern")
        .find(&title)
        .expect("the title holds a tag")
        .as_str()
        .to_string();
    let expected = redactify_lib::formats::tag_fit::fitted_half_points(72, "Proposal", &tag_text)
        .expect("a tag wider than `Proposal` must be fitted");
    assert!(expected < 72, "the fit must shrink the tag: {expected}");
    let tag_props = run_props_holding(&title_xml, "RDT-");
    assert_eq!(
        declared_size(&tag_props),
        Some(expected),
        "the tag's run must be fitted for {tag_text}: {tag_props}"
    );
    assert!(
        tag_props.contains("<w:szCs w:val=\"72\"/>"),
        "the fit must record the original size: {tag_props}"
    );
    // The text before the value keeps the title's own size.
    let prefix_props = run_props_holding(&title_xml, "Full Project");
    assert_eq!(
        declared_size(&prefix_props),
        Some(72),
        "only the tag may shrink: {prefix_props}"
    );
}

#[test]
fn a_labelled_reversible_docx_job_is_well_formed_and_round_trips() {
    let input = reference_docx();
    let password = "correct-horse-battery";

    let directory = tempfile::tempdir().expect("a temp directory");
    let output = directory.path().join("test-1.docx");

    let response = run_labelled_job(&input, &output);

    println!("matches={}", response.match_count);
    println!("status={}", response.status);
    let report = response
        .verification
        .clone()
        .expect("a verification report");
    println!(
        "verification passed={} remaining={} warnings={:?}",
        report.passed, report.remaining_matches, report.warnings
    );

    // The acceptance number for the reference `test.docx` (SHA256 4C510567...,
    // see docs/CLAUDE_BUILD_HASHES.md), counted independently with zipfile +
    // lxml: document.xml 24 (`total` 4, `proposal` 20), header1 2. An older
    // revision of the file had three headers and 36 occurrences.
    assert_eq!(response.match_count, 26, "every occurrence must be matched");
    assert_eq!(
        report.remaining_matches, 0,
        "nothing may remain: {:?}",
        report.warnings
    );

    // Every member must parse as XML: the escaped-markup splice made three of
    // them malformed and Word could not open the file.
    for (name, bytes) in members(&output) {
        if !name.ends_with(".xml") && !name.ends_with(".rels") {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).to_string();
        assert_eq!(
            xml_is_well_formed(&text),
            Ok(()),
            "member {name} must be well-formed XML"
        );
    }

    // No `proposal` survives anywhere in the package.
    let mut surviving = 0usize;
    for (name, bytes) in members(&output) {
        let raw = String::from_utf8_lossy(&bytes).to_string();
        let content = content_text(&raw);
        let stripped = count(&content, "proposal");
        let raw_count = count(&raw, "proposal");
        if stripped > 0 {
            println!("SURVIVOR {name}: raw={raw_count} stripped={stripped}");
        }
        surviving += stripped;
    }
    assert_eq!(surviving, 0, "no occurrence of `proposal` may survive");

    // Headers are scanned and tagged, not only the body: header1 carries the
    // two occurrences it held.
    let header1 = member_text(&output, "word/header1.xml");
    assert_eq!(
        header1.matches("RDT-").count(),
        2,
        "word/header1.xml must be scanned and tagged"
    );

    // custom.xml sanitising (TRD section 30) is not checked here: the
    // reference document has no docProps/custom.xml. It is covered on a
    // synthetic package by the unit test in formats/docx.rs.
    let app = member_text(&output, "docProps/app.xml");
    assert!(
        app.contains("<Application>Microsoft Office Word</Application>"),
        "app.xml has no Company/Manager/TitlesOfParts here and must be carried through: {app}"
    );

    // Run-level formatting survives: no run is lost, and the only runs ADDED
    // are tag runs.
    //
    // The count used to have to be EQUAL to the source's, which pinned the
    // collapse defect (the old writer left exactly one run). It is now a BOUND
    // because a tag wider than the value it replaces is written in its own,
    // smaller run, so the fitter splits one run into at most three: the tag run
    // is added, and the text before and after it stay in runs of their own. The
    // equality would forbid exactly the fix that keeps the page count, while
    // the two bounds still catch the collapse (`output_runs` would be 1) and
    // any run the writer invented beyond one per match.
    let source_runs = run_bodies(&member_text(&input, "word/document.xml"))
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .count();
    let output_runs = run_bodies(&member_text(&output, "word/document.xml"))
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .count();
    println!("document.xml non-empty runs: source={source_runs} output={output_runs}");
    assert!(
        output_runs >= source_runs,
        "no run may be lost: source={source_runs} output={output_runs}"
    );
    assert!(
        // A tag in the middle of a run splits it into three (before, tag,
        // after): at most two runs added per match.
        output_runs <= source_runs + 2 * response.match_count,
        "only tag runs may be added: source={source_runs} output={output_runs} \
         matches={}",
        response.match_count
    );
    // Pins the reference document (replacing an
    // `output_runs > 1000` floor from an older revision of test.docx). A run
    // collapse is caught by the `output_runs >= source_runs` bound above; this
    // catches a swapped input, which is how that floor went stale.
    assert_eq!(
        source_runs, 495,
            "test.docx is not the reference document (SHA256 4C510567..., see docs/CLAUDE_BUILD_HASHES.md)"
    );

    // Reversible: the container restores the original logical text exactly.
    let container = output.with_extension("docx.rcpt");
    assert!(container.is_file(), "expected {}", container.display());
    let restored = directory.path().join("restored.docx");
    let session = Session::with_folder(std::env::temp_dir());
    restore_document(
        RestoreRequest {
            redacted_path: output.to_string_lossy().to_string(),
            recovery_path: container.to_string_lossy().to_string(),
            password: password.into(),
            output_path: restored.to_string_lossy().to_string(),
        },
        &session,
    )
    .expect("the restore runs");

    assert_eq!(
        package_logical_text(&restored),
        package_logical_text(&input),
        "the restored document must read exactly as the source"
    );
}
