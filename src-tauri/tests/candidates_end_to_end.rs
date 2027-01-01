//! End-to-end check of the candidate workflow (brief section 5).
//!
//! The definition of done asks for a manual run: scan a synthetic DOCX, see the
//! candidates, untick one, add the rest, and confirm the output holds tags only
//! for the ticked terms. The click-through itself cannot be automated, but the
//! claim it is meant to establish can be, and that is what this file does:
//!
//!   1. build a synthetic DOCX,
//!   2. open it through the same command the UI calls,
//!   3. scan it for candidates,
//!   4. tick all but one and build the rules exactly as the review panel does,
//!   5. run the redaction through the application service, which is the GUI's
//!      command path,
//!   6. assert the output carries a tag for every ticked term and none for the
//!      unticked one, which must survive untouched.
//!
//! Everything is synthetic: an invented name, an invented code name, a
//! reserved-range phone number and an `example.org` address.

use std::io::{Read as _, Write as _};
use std::path::Path;

use redactify_lib::commands::candidates::{scan_candidates_impl, CandidateDto};
use redactify_lib::commands::document::{open_document_impl, Session};
use redactify_lib::engine::candidates::{CandidateKind, CandidateOptions};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{apply_redactions, set_rules, RedactionRequest};

/// A minimal but structurally valid DOCX, built here so no fixture is needed.
fn write_minimal_docx(path: &Path, document: &str) {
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

/// One member of a DOCX, as text.
fn member_text(path: &Path, name: &str) -> String {
    let file = std::fs::File::open(path).expect("open the output");
    let mut archive = zip::ZipArchive::new(file).expect("read the archive");
    let mut member = archive.by_name(name).expect("the member exists");
    let mut text = String::new();
    member.read_to_string(&mut text).expect("read the member");
    text
}

/// The category the review panel maps a kind to.
///
/// Mirrors `categoryForKind` in `src/types/candidates.ts`: a ticked candidate
/// becomes an ordinary rule and has to land in the same categories the presets
/// use.
fn category_for(kind: CandidateKind) -> RuleCategory {
    match kind {
        CandidateKind::Person => RuleCategory::Pii,
        CandidateKind::Email | CandidateKind::Phone | CandidateKind::Url => RuleCategory::Contact,
        CandidateKind::Organisation => RuleCategory::Organisation,
        _ => RuleCategory::Custom,
    }
}

/// The rule the review panel creates for a ticked candidate: the sealed id
/// and an empty pattern, which the backend fills in (DEV-1, TRD 54.6).
fn rule_for(candidate: &CandidateDto) -> RedactionRule {
    RedactionRule {
        id: candidate.rule_id.clone(),
        name: format!("candidate {}", candidate.index),
        pattern: String::new(),
        match_type: MatchType::Literal,
        case_sensitive: false,
        whole_word: true,
        enabled: true,
        replacement: None,
        category: category_for(candidate.kind),
        priority: 0,
        confidence: Some(candidate.score),
        label: Some(candidate.suggested_label.to_string()),
        ..Default::default()
    }
}

const DOCUMENT: &str = "<w:document><w:body><w:p><w:r><w:t>\
Contact: Anneke Vos about Project Kestrel. Ring 0412 345 678 or mail \
anneke.vos@example.org.</w:t></w:r></w:p></w:body></w:document>";

#[test]
fn only_the_ticked_candidates_are_redacted() {
    let directory = tempfile::tempdir().expect("a temp directory");
    let input = directory.path().join("in.docx");
    write_minimal_docx(&input, DOCUMENT);

    // Open the way the UI does, then scan the open document.
    let session = Session::with_folder(std::env::temp_dir());
    open_document_impl(&input.to_string_lossy(), &session).expect("the document opens");
    let candidates =
        scan_candidates_impl(CandidateOptions::default(), &session).expect("the scan runs");

    // The values are read from the session store, which only the backend sees.
    let value_of = |candidate: &CandidateDto| -> String {
        session.candidate_values.lock().expect("the lock")[&candidate.rule_id].clone()
    };
    let values: Vec<String> = candidates.iter().map(value_of).collect();
    let listed: Vec<&str> = values.iter().map(String::as_str).collect();
    for expected in [
        "Anneke Vos",
        "Kestrel",
        "0412 345 678",
        "anneke.vos@example.org",
    ] {
        assert!(
            listed.contains(&expected),
            "{expected} must be proposed at the default threshold; got {listed:?}"
        );
    }

    // Untick the code name; tick everything else.
    let ticked: Vec<RedactionRule> = candidates
        .iter()
        .filter(|candidate| value_of(candidate) != "Kestrel")
        .map(rule_for)
        .collect();
    assert_eq!(ticked.len(), candidates.len() - 1);

    set_rules(ticked, &session).expect("the ticked rules are accepted");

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
                prefix: "REDACTED".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-candidates",
        &session,
    )
    .expect("the job runs");

    assert_eq!(
        response.match_count,
        candidates.len() - 1,
        "every ticked candidate must be replaced, and only those"
    );

    let xml = member_text(&output, "word/document.xml");

    for label in ["NAME", "PHONE", "EMAIL"] {
        assert!(
            xml.contains(&format!("[REDACTED-{label}-")),
            "a tag for the ticked {label} must be written; got: {xml}"
        );
    }

    assert!(
        !xml.contains("[REDACTED-CODE-"),
        "the unticked code name must not be tagged; got: {xml}"
    );
    assert!(
        xml.contains("Kestrel"),
        "the unticked value must survive in the document; got: {xml}"
    );

    // The output must not be reported as holding a value the job was asked to
    // remove. `Kestrel` was never asked for, so it is not a residual match.
    let report = response.verification.expect("a verification report");
    assert_eq!(
        report.remaining_matches, 0,
        "no ticked value may survive: {report:?}"
    );
}

#[test]
fn a_scan_then_redaction_keeps_the_document_well_formed() {
    // A tag that breaks the XML would make the output unopenable, which is a
    // worse failure than a missed value, so it is checked separately.
    let directory = tempfile::tempdir().expect("a temp directory");
    let input = directory.path().join("in.docx");
    write_minimal_docx(&input, DOCUMENT);

    let session = Session::with_folder(std::env::temp_dir());
    open_document_impl(&input.to_string_lossy(), &session).expect("the document opens");
    let candidates =
        scan_candidates_impl(CandidateOptions::default(), &session).expect("the scan runs");

    let rules: Vec<RedactionRule> = candidates.iter().map(rule_for).collect();
    set_rules(rules, &session).expect("the rules are accepted");

    let output = directory.path().join("out.docx");
    apply_redactions(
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
        "job-well-formed",
        &session,
    )
    .expect("the job runs");

    let xml = member_text(&output, "word/document.xml");
    assert!(
        xml.starts_with("<w:document") && xml.ends_with("</w:document>"),
        "the document part must still be a document: {xml}"
    );
    assert!(
        xml.matches("<w:p>").count() == xml.matches("</w:p>").count(),
        "every paragraph must still close: {xml}"
    );
}
