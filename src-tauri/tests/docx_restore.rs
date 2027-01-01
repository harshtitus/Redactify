//! Restore of a reversible DOCX job (TRD sections 38.1.2 and 52).
//!
//! Two defects made restoring a real document fail, and both are covered here.
//! Each one hid the other: the first aborted the run before the second could be
//! reached, so fixing the first only changed the message.
//!
//! * The guard that skips a run with no `w:t` tested the element name as a
//!   PREFIX. `<w:tab/>` satisfies `<w:t`, so a run holding a tab was read as a
//!   text run, the `</w:t>` it does not have was searched for, and the restore
//!   gave up with `INVALID_DOCUMENT` -- whatever the password or the container.
//! * Two values redacted out of the SAME source run share the fragment the
//!   fitter wrote between them, and both merge groups claimed that fragment.
//!   The two merge ranges then overlapped, and applying them right to left cut
//!   a span that had already shifted: the part lost text, tags included, and
//!   the restore failed with `RecoveryHashMismatch`.
//!
//! The document is built here rather than loaded from a fixture, so the test
//! needs nothing on disk.

use std::io::{Read, Write as _};
use std::path::Path;

use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{
    apply_redactions, restore_document, set_rules, RedactionRequest, RestoreRequest, Session,
};
use regex::Regex;

/// The editor's own rule shape: literal, case-insensitive, not whole-word, no
/// label, so the label is derived rather than supplied.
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

/// A minimal but structurally valid DOCX whose body is `body`.
///
/// The same shape the crate's adapter tests build, so no fixture file is
/// needed and the test cannot drift from what the adapter accepts.
fn write_docx(path: &Path, body: &str) {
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

    let document =
        format!("<?xml version=\"1.0\"?><w:document><w:body>{body}</w:body></w:document>");
    writer
        .start_file("word/document.xml", options)
        .expect("member");
    writer.write_all(document.as_bytes()).expect("document");
    writer.finish().expect("finish");
}

/// The raw bytes of a member, as text.
fn member_raw(path: &Path, name: &str) -> String {
    let file = std::fs::File::open(path).expect("the package opens");
    let mut archive = zip::ZipArchive::new(file).expect("a zip archive");
    let mut entry = archive.by_name(name).expect("the member exists");
    let mut raw = String::new();
    entry.read_to_string(&mut raw).expect("the member is UTF-8");
    raw
}

/// The text of every `w:t` in a member, in document order.
fn member_text(path: &Path, name: &str) -> String {
    let file = std::fs::File::open(path).expect("the package opens");
    let mut archive = zip::ZipArchive::new(file).expect("a zip archive");
    let mut entry = archive.by_name(name).expect("the member exists");
    let mut raw = String::new();
    entry.read_to_string(&mut raw).expect("the member is UTF-8");

    // The element name must END at `w:t`: `<w:t>`, `<w:t ...>` or `<w:t/>`,
    // never `<w:tab/>`. `<w:t[^>]*>` accepts a tab, which is the very prefix
    // mistake this file's product fix is about -- a probe that repeats it
    // reports a tab as text and reads the runs around it as one.
    let text = Regex::new(r"(?s)<w:t(?:\s[^>]*)?>(.*?)</w:t>").expect("a valid pattern");
    text.captures_iter(&raw)
        .map(|capture| capture[1].to_string())
        .collect()
}

/// Redact `input` into `output` with `rules`, reversibly and labelled, and
/// return the recovery container the job wrote beside it.
fn redact_reversibly(input: &Path, output: &Path, rules: Vec<RedactionRule>) -> std::path::PathBuf {
    let session = Session::with_folder(std::env::temp_dir());
    set_rules(rules, &session).expect("the rules are accepted");

    let response = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: Some("correct-horse-battery".into()),
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "REDACTED".to_string(),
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

    assert_eq!(response.status, "Completed");
    output.with_extension("docx.rcpt")
}

/// Restore `redacted` from `container` into `restored`.
fn restore(redacted: &Path, container: &Path, restored: &Path) -> usize {
    let session = Session::with_folder(std::env::temp_dir());
    restore_document(
        RestoreRequest {
            redacted_path: redacted.to_string_lossy().to_string(),
            recovery_path: container.to_string_lossy().to_string(),
            password: "correct-horse-battery".into(),
            output_path: restored.to_string_lossy().to_string(),
        },
        &session,
    )
    .expect("the restore runs")
    .restored_count
}

/// Two values redacted out of ONE source run: the fragment between them is the
/// suffix of the first value's run and the prefix of the second's, so both
/// merge groups claim it and the ranges overlap unless a run can be absorbed
/// once only.
#[test]
fn two_values_redacted_from_one_run_restore() {
    let directory = tempfile::tempdir().expect("a temp directory");
    let input = directory.path().join("in.docx");
    write_docx(&input, "<w:p><w:r><w:t>wheat and drought</w:t></w:r></w:p>");

    let output = directory.path().join("out.docx");
    let container = redact_reversibly(
        &input,
        &output,
        vec![rule("rule-1", "wheat"), rule("rule-2", "drought")],
    );

    let redacted = member_text(&output, "word/document.xml");
    assert!(
        redacted.contains("REDACTED-"), // TRD 40.2: the job prefix is used
        "both values must be tagged: {redacted}"
    );

    let restored_path = directory.path().join("restored.docx");
    let restored_count = restore(&output, &container, &restored_path);
    assert_eq!(restored_count, 2, "both values must be put back");

    let restored = member_raw(&restored_path, "word/document.xml");
    assert_eq!(
        member_text(&restored_path, "word/document.xml"),
        "wheat and drought",
        "the part must read exactly as the source did"
    );
    assert!(
        !restored.contains("[REDACTED"),
        "no tag may be left behind: {restored}"
    );
    assert!(
        !restored.contains("redactify:fit"),
        "every fit marker must be undone: {restored}"
    );
    assert!(
        !restored.contains("<w:rPr>"),
        "the properties the fit created must be removed again: {restored}"
    );
}

/// One value redacted out of one run comes back byte-for-byte.
///
/// This is the shape the fit was written for, and the shape almost every
/// redaction has: the tag's run is split out of the value's run and both are
/// undone.
#[test]
fn one_value_redacted_from_one_run_restores_byte_for_byte() {
    let directory = tempfile::tempdir().expect("a temp directory");
    let input = directory.path().join("in.docx");
    write_docx(&input, "<w:p><w:r><w:t>the wheat yield</w:t></w:r></w:p>");

    let output = directory.path().join("out.docx");
    let container = redact_reversibly(&input, &output, vec![rule("rule-1", "wheat")]);

    let restored_path = directory.path().join("restored.docx");
    assert_eq!(restore(&output, &container, &restored_path), 1);

    assert_eq!(
        member_raw(&restored_path, "word/document.xml"),
        member_raw(&input, "word/document.xml"),
        "the part must come back byte-for-byte, fit markers and all"
    );
}

/// A run holding only a `<w:tab/>` has no `w:t`, so it holds no value and no
/// tag. It must not stop the restore.
#[test]
fn a_run_holding_a_tab_does_not_stop_the_restore() {
    let directory = tempfile::tempdir().expect("a temp directory");
    let input = directory.path().join("in.docx");
    write_docx(
        &input,
        concat!(
            "<w:p><w:r><w:t>wheat</w:t></w:r>",
            "<w:r><w:tab/></w:r>",
            "<w:r><w:t>drought</w:t></w:r></w:p>"
        ),
    );

    let output = directory.path().join("out.docx");
    let container = redact_reversibly(
        &input,
        &output,
        vec![rule("rule-1", "wheat"), rule("rule-2", "drought")],
    );

    // The tab run survives the redaction, which is what puts the restore on
    // the path that used to fail.
    let redacted = member_text(&output, "word/document.xml");
    assert!(
        redacted.contains("REDACTED-"), // TRD 40.2: the job prefix is used
        "both values must be tagged: {redacted}"
    );

    let restored_path = directory.path().join("restored.docx");
    let restored_count = restore(&output, &container, &restored_path);
    assert_eq!(restored_count, 2, "both values must be put back");

    let restored = member_raw(&restored_path, "word/document.xml");
    assert!(
        restored.contains("<w:tab/>"),
        "the tab run must survive the round trip: {restored}"
    );
    assert_eq!(
        member_text(&restored_path, "word/document.xml"),
        "wheatdrought",
        "both values must be put back in their own runs"
    );
    assert_eq!(
        restored,
        member_raw(&input, "word/document.xml"),
        "the part must come back byte-for-byte"
    );
}
