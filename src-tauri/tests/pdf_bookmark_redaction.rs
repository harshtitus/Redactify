//! A PDF bookmark title is redacted, through the COMMAND PATH.
//!
//! TRD section 29 groups bookmarks with the other metadata strings ("the Info
//! dictionary, XMP, bookmarks, annotation `/Contents`, form field values and
//! embedded file names") and says they "pass through the same rules and the
//! same numbering as body content". Section 69 makes them an input verification
//! re-runs the rules over.
//!
//! Text extraction never reads an outline, so a bookmark is a place a value
//! survives a job that looked clean: before this was implemented, a job left
//! the title untouched and verification reported the output as passed.
//!
//! This test goes through `service::apply_redactions`, which is the entry point
//! `commands::redaction::apply_redactions` wraps. It deliberately does not call
//! `run_pipeline`: a harness that bypasses the command path can bypass the
//! replacement-mode plumbing and produce a different document.

use std::path::{Path, PathBuf};

use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{apply_redactions, set_rules, RedactionRequest, Session};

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

fn text_object(text: &str) -> Object {
    Object::String(text.as_bytes().to_vec(), StringFormat::Literal)
}

/// Write a one-page PDF whose body draws `body` and whose outline holds one
/// top-level bookmark per entry of `titles`.
fn write_pdf_with_bookmarks(path: &PathBuf, body: &str, titles: &[&str]) {
    let mut document = Document::with_version("1.7");

    let stream = format!("BT /F1 12 Tf 1 0 0 1 40 750 Tm ({body}) Tj ET");
    let content_id =
        document.add_object(lopdf::Stream::new(Dictionary::new(), stream.into_bytes()));

    let mut page = Dictionary::new();
    page.set("Type", Object::Name(b"Page".to_vec()));
    page.set(
        "MediaBox",
        Object::Array(vec![
            Object::Integer(0),
            Object::Integer(0),
            Object::Integer(612),
            Object::Integer(792),
        ]),
    );
    page.set("Contents", Object::Reference(content_id));
    let page_id = document.add_object(page);

    let mut pages = Dictionary::new();
    pages.set("Type", Object::Name(b"Pages".to_vec()));
    pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
    pages.set("Count", Object::Integer(1));
    let pages_id = document.add_object(pages);
    if let Ok(Object::Dictionary(page)) = document.get_object_mut(page_id) {
        page.set("Parent", Object::Reference(pages_id));
    }

    // The outline, linked the way a generator links it.
    let items: Vec<ObjectId> = titles
        .iter()
        .map(|title| {
            let mut item = Dictionary::new();
            item.set("Title", text_object(title));
            document.add_object(item)
        })
        .collect();
    for (index, id) in items.iter().enumerate() {
        if let Ok(Object::Dictionary(item)) = document.get_object_mut(*id) {
            if let Some(next) = items.get(index + 1) {
                item.set("Next", Object::Reference(*next));
            }
            if index > 0 {
                item.set("Prev", Object::Reference(items[index - 1]));
            }
        }
    }
    let mut outlines = Dictionary::new();
    outlines.set("Type", Object::Name(b"Outlines".to_vec()));
    if let Some(first) = items.first() {
        outlines.set("First", Object::Reference(*first));
    }
    if let Some(last) = items.last() {
        outlines.set("Last", Object::Reference(*last));
    }
    outlines.set("Count", Object::Integer(items.len() as i64));
    let outlines_id = document.add_object(outlines);

    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", Object::Reference(pages_id));
    catalog.set("Outlines", Object::Reference(outlines_id));
    let catalog_id = document.add_object(catalog);
    document.trailer.set("Root", Object::Reference(catalog_id));

    document.save(path).expect("the fixture is written");
}

/// Every bookmark `/Title` in the saved document, in reading order.
fn outline_titles(path: &PathBuf) -> Vec<String> {
    let document = Document::load(path).expect("the output reloads");
    let mut titles = Vec::new();
    let Ok(catalog) = document
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .and_then(|id| document.get_dictionary(id))
    else {
        return titles;
    };
    let Ok(outlines) = catalog
        .get(b"Outlines")
        .and_then(Object::as_reference)
        .and_then(|id| document.get_dictionary(id))
    else {
        return titles;
    };
    let Ok(first) = outlines.get(b"First").and_then(Object::as_reference) else {
        return titles;
    };
    let mut seen: std::collections::BTreeSet<ObjectId> = std::collections::BTreeSet::new();
    let mut stack = vec![first];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Ok(item) = document.get_dictionary(id) else {
            continue;
        };
        if let Ok(Object::String(bytes, _)) = item.get(b"Title") {
            titles.push(String::from_utf8_lossy(bytes).to_string());
        }
        if let Ok(next) = item.get(b"Next").and_then(Object::as_reference) {
            stack.push(next);
        }
        if let Ok(child) = item.get(b"First").and_then(Object::as_reference) {
            stack.push(child);
        }
    }
    titles
}

fn run_job(input: &Path, output: &Path) {
    let session = Session::with_folder(std::env::temp_dir());
    set_rules(
        vec![rule("rule-1", "total"), rule("rule-2", "proposal")],
        &session,
    )
    .expect("the rules are accepted");
    let response = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "REDACTED".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-bookmark",
        &session,
    )
    .expect("the job runs");
    assert_eq!(response.status.to_string(), "Completed");
}

/// The defect this file exists for: a value that survives only in a bookmark.
#[test]
fn a_bookmark_title_is_redacted_by_the_job() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let input = dir.path().join("in.pdf");
    let output = dir.path().join("out.pdf");
    write_pdf_with_bookmarks(
        &input,
        "nothing sensitive here",
        &["proposal 2026", "total spend"],
    );

    run_job(&input, &output);

    let titles = outline_titles(&output);
    assert_eq!(
        titles.len(),
        2,
        "both bookmarks must survive as bookmarks: {titles:?}"
    );
    for title in &titles {
        assert!(
            !title.to_lowercase().contains("proposal") && !title.to_lowercase().contains("total"),
            "a bookmark title must not still name the value: {titles:?}"
        );
        assert!(
            title.contains("[REDACTED-"),
            "the bookmark must hold the written tag, not an empty title: {titles:?}"
        );
    }
}

/// The same claim against the raw bytes, which is what a reader of the file
/// sees: no string in the saved document may still hold the value.
#[test]
fn no_raw_string_in_the_output_still_holds_the_bookmark_value() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let input = dir.path().join("in.pdf");
    let output = dir.path().join("out.pdf");
    write_pdf_with_bookmarks(&input, "nothing sensitive here", &["proposal 2026"]);

    run_job(&input, &output);

    let raw = std::fs::read(&output).expect("the output is readable");
    let haystack = String::from_utf8_lossy(&raw).to_lowercase();
    assert!(
        !haystack.contains("proposal 2026"),
        "the original bookmark title is still in the saved bytes"
    );
}

/// The body text is redacted in the same job, so the bookmark test is not
/// passing because the job failed to run at all.
#[test]
fn the_body_text_is_redacted_in_the_same_job() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let input = dir.path().join("in.pdf");
    let output = dir.path().join("out.pdf");
    write_pdf_with_bookmarks(&input, "proposal in the body", &["chapter one"]);

    run_job(&input, &output);

    let raw = std::fs::read(&output).expect("the output is readable");
    let haystack = String::from_utf8_lossy(&raw).to_lowercase();
    assert!(
        !haystack.contains("proposal in the body"),
        "the body text must be redacted too"
    );
}

/// A bookmark with no matched value must be left alone, so the job cannot be
/// passing by blanking every title.
#[test]
fn a_bookmark_with_no_matched_value_is_left_alone() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let input = dir.path().join("in.pdf");
    let output = dir.path().join("out.pdf");
    write_pdf_with_bookmarks(
        &input,
        "nothing sensitive here",
        &["chapter one", "appendix b"],
    );

    run_job(&input, &output);

    let titles = outline_titles(&output);
    assert_eq!(
        titles,
        vec!["chapter one".to_string(), "appendix b".to_string()],
        "an unmatched bookmark must be preserved verbatim"
    );
}
