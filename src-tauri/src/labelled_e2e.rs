//! End-to-end check for labelled redaction (TRD sections 38 and 43).
//!
//! Runs against the reference `test.pdf` at the repository root, verified by
//! hash through [`crate::test_inputs`].
//!
//! It asserts on the OUTPUT file, never on `verification.passed`: verification
//! re-runs the rules over the redacted document, so a run that detected nothing
//! passes vacuously.

use std::path::Path;

use crate::engine::replacement::{ReplacementMode, DEFAULT_LABEL_PREFIX};
use crate::models::{MatchType, RedactionRule, RuleCategory};

fn labelled_rule(id: &str, pattern: &str, label: &str) -> RedactionRule {
    RedactionRule {
        id: id.to_string(),
        name: id.to_string(),
        pattern: pattern.to_string(),
        match_type: MatchType::Literal,
        case_sensitive: false,
        whole_word: false,
        enabled: true,
        replacement: None,
        category: RuleCategory::Custom,
        priority: 0,
        confidence: None,
        label: Some(label.to_string()),
        ..Default::default()
    }
}

/// Extract the text of a redacted PDF using the crate's own adapter.
fn text_of(path: &Path) -> String {
    let mut adapter = crate::formats::select_adapter(path).expect("an adapter");
    adapter.open().expect("the document opens");
    adapter
        .segments()
        .iter()
        .map(|segment| segment.content.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The editor's own rule shape: literal, case-insensitive, not whole-word.
///
/// This is what `createRuleDraft` produces when a user types a word and
/// presses Add. Replicating it exactly matters, because a difference here is
/// the difference between a word being redacted and not.
fn editor_rule(id: &str, pattern: &str) -> RedactionRule {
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

/// Run the whole command sequence with both reported words, in the editor's
/// own rule shape, and report what each step sees.
///
/// Uses the GUI command path: set_rules → scan_document → apply_redactions.
#[test]
fn both_reported_words_through_the_editor_shape() {
    use crate::models::RedactionMode;
    use crate::service::{apply_redactions, scan_document, set_rules, RedactionRequest, Session};

    let input = crate::test_inputs::test_pdf();
    let directory = tempfile::tempdir().expect("a temp directory");
    let output = directory.path().join("redactify-editor-shape.pdf");

    // Exactly what the editor produces for the two typed words.
    let rules = vec![
        editor_rule("rule-guidelines", "guidelines"),
        editor_rule("rule-total", "total"),
    ];

    let session = Session::default();
    set_rules(rules, &session).expect("the rules are accepted");

    let path = input.to_string_lossy().to_string();
    let scanned = scan_document(&path, "job-scan", &session)
        .expect("the scan runs")
        .matches
        .len();
    assert!(
        scanned > 0,
        "the scan found nothing, so Convert would be a no-op"
    );

    let response = apply_redactions(
        RedactionRequest {
            document_id: path,
            mode: RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-apply",
        &session,
    )
    .expect("the job runs");
    assert_eq!(scanned, response.match_count, "scan and apply disagree");

    let after = text_of(&output);
    let stripped = strip_tags(&after);

    println!("--- editor shape ---");
    println!("scan found:        {scanned}");
    println!("replacement_count: {}", response.match_count);
    println!("tags written:      {}", after.matches("[REDACTED").count());
    println!(
        "after (stripped):  total={} guidelines={}",
        stripped.to_lowercase().matches("total").count(),
        stripped.to_lowercase().matches("guidelines").count()
    );

    assert_eq!(
        stripped.to_lowercase().matches("total").count(),
        0,
        "`total` survived"
    );
    assert_eq!(
        stripped.to_lowercase().matches("guidelines").count(),
        0,
        "`guidelines` survived"
    );
}

/// The GUI's own command path, end to end, against the real document.
///
/// The rules go into `session.rules` through `set_rules`, the count comes from
/// `scan_document` and the output from `apply_redactions`, which are the
/// three commands the frontend calls. Passing rules straight to the pipeline
/// skips that state and the replacement-mode plumbing, so it can pass while
/// the GUI does not (AGENTS.md: reproduce through the command path).
#[test]
fn the_gui_command_path_removes_whole_word_matches() {
    use crate::models::RedactionMode;
    use crate::service::{apply_redactions, scan_document, set_rules, RedactionRequest, Session};

    let input = crate::test_inputs::test_pdf();
    let directory = tempfile::tempdir().expect("a temp directory");
    let output = directory.path().join("gui-path.pdf");

    // The rules the GUI registers: literal, whole-word, no label, which is
    // what the rule editor produces when the user types a word and leaves the
    // label blank.
    let mut guidelines = editor_rule("rule-1", "guidelines");
    guidelines.whole_word = true;
    let mut total = editor_rule("rule-2", "total");
    total.whole_word = true;

    let session = Session::default();
    set_rules(vec![guidelines, total], &session).expect("the rules are accepted");

    let path = input.to_string_lossy().to_string();
    let scanned = scan_document(&path, "job-scan", &session)
        .expect("the scan runs")
        .matches
        .len();
    assert!(
        scanned > 0,
        "the scan found nothing, so Convert would be a no-op"
    );

    let response = apply_redactions(
        RedactionRequest {
            document_id: path,
            mode: RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            // The GUI's default settings send `fixed`.
            replacement_mode: Some(ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-apply",
        &session,
    )
    .expect("the job runs");
    assert_eq!(scanned, response.match_count, "scan and apply disagree");

    // Checked on the output file, tags stripped: a tag is not a survivor.
    let after = text_of(&output);
    assert_eq!(
        after.matches("[REDACTED]").count(),
        response.match_count,
        "every match must be replaced by exactly one tag"
    );
    let stripped = strip_tags(&after).to_lowercase();
    // Whole-word rules: a standalone occurrence must not survive.
    let survivors = regex::Regex::new(r"\b(total|guidelines)\b").expect("a valid pattern");
    assert_eq!(
        survivors.find_iter(&stripped).count(),
        0,
        "a whole-word occurrence survived"
    );
}
/// Reproduce the reported case: the words `total` and `guidelines`, as literal
/// whole-word rules with labels, in Labelled mode.
///
/// Uses the GUI command path: set_rules → scan_document → apply_redactions.
#[test]
fn the_reported_words_are_removed() {
    use crate::models::RedactionMode;
    use crate::service::{apply_redactions, scan_document, set_rules, RedactionRequest, Session};

    let input = crate::test_inputs::test_pdf();
    let directory = tempfile::tempdir().expect("a temp directory");
    let output = directory.path().join("redactify-reported-case.pdf");

    let mut total = labelled_rule("r-total", "total", "AMOUNT");
    total.whole_word = true;
    let mut guidelines = labelled_rule("r-guidelines", "guidelines", "TERM");
    guidelines.whole_word = true;

    let session = Session::default();
    set_rules(vec![total, guidelines], &session).expect("the rules are accepted");

    let path = input.to_string_lossy().to_string();
    let scanned = scan_document(&path, "job-scan", &session)
        .expect("the scan runs")
        .matches
        .len();
    assert!(
        scanned > 0,
        "the scan found nothing, so Convert would be a no-op"
    );

    let response = apply_redactions(
        RedactionRequest {
            document_id: path,
            mode: RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            // Labelled mode with the default prefix (RDT, TRD 40.2)
            replacement_mode: Some(crate::engine::replacement::labelled_with_default_prefix()),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-apply",
        &session,
    )
    .expect("the job runs");
    assert_eq!(scanned, response.match_count, "scan and apply disagree");

    let before = text_of(&input);
    let after = text_of(&output);

    let before_total = before.to_lowercase().matches("total").count();
    let before_guidelines = before.to_lowercase().matches("guidelines").count();

    // The tags are stripped before counting, and this is the point of the
    // test: a tag such as `[REDACTED-TOTAL-0001]` contains the word `total`,
    // so a naive substring count reports the word as surviving when it has
    // been removed. That false reading is what made the redaction look broken.
    let stripped = strip_tags(&after);

    println!("--- reported case ---");
    println!("replacement_count: {}", response.match_count);
    println!("before: total={before_total} guidelines={before_guidelines}");
    println!(
        "after (tags stripped): total={} guidelines={}",
        stripped.to_lowercase().matches("total").count(),
        stripped.to_lowercase().matches("guidelines").count()
    );
    let opener = format!("[{DEFAULT_LABEL_PREFIX}");
    println!("tags written: {}", after.matches(&opener).count());

    assert!(
        before_total > 0 && before_guidelines > 0,
        "the source must contain both words, or this tests nothing"
    );
    assert!(
        after.matches(&opener).count() > 0,
        "no tags were written, so the output proves nothing"
    );
    assert_eq!(
        stripped.to_lowercase().matches("total").count(),
        0,
        "`total` survived redaction"
    );
    assert_eq!(
        stripped.to_lowercase().matches("guidelines").count(),
        0,
        "`guidelines` survived redaction"
    );
}

/// Remove every written tag from `text`.
///
/// Counting a word in the output without doing this is wrong: the tag names
/// the kind of value, so it can contain the very word that was removed.
fn strip_tags(text: &str) -> String {
    // The default label prefix is written by `labelled_with_default_prefix()`.
    // A fixed `[REDACTED]` tag is not stripped here: only tests that use
    // labelled mode call this helper on labelled output.
    let opener = format!("[{DEFAULT_LABEL_PREFIX}");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(start) = rest.find(&opener) {
        out.push_str(&rest[..start]);
        match rest[start..].find(']') {
            Some(end) => rest = &rest[start + end + 1..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

#[test]
fn labelled_end_to_end() {
    use crate::models::RedactionMode;
    use crate::service::{apply_redactions, scan_document, set_rules, RedactionRequest, Session};

    let input = crate::test_inputs::test_pdf();
    let directory = tempfile::tempdir().expect("a temp directory");
    let output = directory.path().join("redactify-labelled-e2e.pdf");

    let rules = vec![
        labelled_rule("r-guidelines", "guidelines", "TERM"),
        labelled_rule("r-ssn", "123-45-6789", "SSN"),
    ];

    let session = Session::default();
    set_rules(rules, &session).expect("the rules are accepted");

    let path = input.to_string_lossy().to_string();
    let scanned = scan_document(&path, "job-scan", &session)
        .expect("the scan runs")
        .matches
        .len();
    assert!(
        scanned > 0,
        "the scan found nothing, so Convert would be a no-op"
    );

    let response = apply_redactions(
        RedactionRequest {
            document_id: path,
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
        "job-apply",
        &session,
    )
    .expect("the job runs");
    assert_eq!(scanned, response.match_count, "scan and apply disagree");

    println!("--- pipeline outcome ---");
    println!("replacement_count: {}", response.match_count);

    // The whole point: redaction must actually have happened. A pass here with
    // zero replacements is the false-success trap.
    assert!(
        response.match_count > 0,
        "the pipeline replaced nothing, so the output proves nothing"
    );

    let before = text_of(&input);
    let after = text_of(&output);

    // Count case-insensitively, because the rule is case-insensitive: a
    // case-sensitive count would only see the lowercase occurrences and
    // understate the baseline the tags are measured against.
    let before_hits = before.to_lowercase().matches("guidelines").count();
    println!("occurrences before: {before_hits}");
    assert!(
        before_hits > 0,
        "the source must contain the value, or this tests nothing"
    );

    assert!(
        !after.to_lowercase().contains("guidelines"),
        "the value survived redaction"
    );

    let tags: Vec<&str> = after
        .split_whitespace()
        .filter(|word| word.starts_with("[REDACTED"))
        .collect();

    println!("--- tags written ---");
    for tag in tags.iter().take(20) {
        println!("{tag}");
    }
    println!("total tags: {}", tags.len());

    assert!(!tags.is_empty(), "no tags were written");
    assert!(
        tags.iter().all(|tag| tag.starts_with("[REDACTED-TERM-")),
        "every tag should name the TERM label: {:?}",
        &tags[..tags.len().min(5)]
    );

    // Every number is 4 digits.
    for tag in &tags {
        let inner = tag
            .trim_start_matches("[REDACTED-TERM-")
            .trim_end_matches(']');
        assert_eq!(inner.len(), 4, "not zero-padded to 4: {tag}");
        assert!(
            inner.chars().all(|c| c.is_ascii_digit()),
            "not numeric: {tag}"
        );
    }

    // A number identifies a value: every occurrence of one value shares a
    // number, and two different values never share one.
    let mut per_number: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for tag in &tags {
        *per_number
            .entry(&tag[tag.len() - 5..tag.len() - 1])
            .or_insert(0) += 1;
    }

    println!("distinct numbers: {}", per_number.len());
    println!("per number:       {per_number:?}");
    println!("total tags:       {}", tags.len());
    println!("occurrences:      {before_hits}");

    // Every occurrence in the source was replaced, and each got a tag.
    assert_eq!(
        tags.len(),
        before_hits,
        "every occurrence should have been replaced"
    );

    // One number identifies one distinct VALUE. The rule is case-insensitive,
    // so `Guidelines` and `guidelines` fold to the same comparison key and
    // share a number (TRD section 38.1.1.1, rule 4) -- the reader must not learn
    // that the document used two capitalisations.
    assert_eq!(
        per_number.len(),
        1,
        "a case-insensitive rule folds case variants into one number: {per_number:?}"
    );

    // The exact split, so a numbering bug cannot pass by coincidence: every
    // occurrence of the word, in either capitalisation, carries that number.
    let counts: Vec<usize> = per_number.values().copied().collect();
    assert_eq!(
        counts.iter().sum::<usize>(),
        tags.len(),
        "every tag belongs to exactly one number"
    );
    assert_eq!(
        counts.iter().sum::<usize>(),
        before_hits,
        "every occurrence was replaced"
    );
    assert!(
        counts.iter().all(|count| *count > 1),
        "a value appearing more than once must reuse its number: {counts:?}"
    );

    println!("\nRESULT: PASS");
}

/// The reported case: the words `total` and `change` with the label `NOUN`,
/// in `Labelled` mode. The expected result is that the tag is written IN
/// PLACE of the value, so the extracted lines read:
///
/// - page 3, `[REDACTED-NOUN-....]   requested funding: 500,000 $`
/// - page 3, `[REDACTED-NOUN-....]   co-funding: 500,000 $`
/// - page 7, `… subsets of a [REDACTED-NOUN-....]   of ~250 …`
///
/// The reported defect: the value's bytes were blanked and the tag was drawn
/// on top as an appended text object at the FIRST matching run's position, so
/// every tag drew at the running header's position and the extracted text
/// showed a gap. The tag must be written into the operand the value occupied.
///
/// Uses the GUI command path: set_rules → scan_document → apply_redactions.
#[test]
fn labelled_tag_is_written_in_place_of_the_value() {
    use crate::models::RedactionMode;
    use crate::service::{apply_redactions, scan_document, set_rules, RedactionRequest, Session};

    let input = crate::test_inputs::test_pdf();
    let directory = tempfile::tempdir().expect("a temp directory");
    let output = directory.path().join("redactify-labellel-in-place.pdf");

    let rules = vec![
        labelled_rule("rule-total", "total", "NOUN"),
        labelled_rule("rule-change", "change", "NOUN"),
    ];

    let session = Session::default();
    set_rules(rules, &session).expect("the rules are accepted");

    let path = input.to_string_lossy().to_string();
    let scanned = scan_document(&path, "job-scan", &session)
        .expect("the scan runs")
        .matches
        .len();
    assert!(
        scanned > 0,
        "the scan found nothing, so Convert would be a no-op"
    );

    let response = apply_redactions(
        RedactionRequest {
            document_id: path,
            mode: RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: Some(crate::engine::replacement::labelled_with_default_prefix()),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-apply",
        &session,
    )
    .expect("the job runs");
    assert_eq!(scanned, response.match_count, "scan and apply disagree");

    assert!(
        response.match_count > 0,
        "the pipeline replaced nothing, so the output proves nothing"
    );

    let after = text_of(&output);

    // The three expected lines. The tag's number depends on the document-order
    // numbering (TRD section 38.1.1.1), so each context is asserted on its SHAPE:
    // the tag immediately followed by the surviving text. A tag detached from
    // the line it replaced (the overlay defect) fails these.
    //
    // The checks run over the joined text, because `co-funding` and `of ~250`
    // are split across operands in the content stream and the adapter's
    // extraction continues them on the next line. The number is matched as
    // four digits, since it is document-order numbering.
    let joined = strip_tags_line_joins(&after);
    let tag = r"\[RDT-NOUN-\d{4}\]";
    let expected_contexts = [
        (
            format!("{tag}\\s+requested funding"),
            "page 3, Total requested funding",
        ),
        (
            format!("{tag}\\s+co\\s*-\\s*funding"),
            "page 3, Total co-funding",
        ),
        (
            format!("{tag}\\s+of ~"),
            "page 7, subsets of a total of ~250",
        ),
    ];
    for (pattern, name) in &expected_contexts {
        let regex = regex::Regex::new(pattern).expect("a valid pattern");
        let found = regex.find(&joined).map(|m| m.as_str().to_string());
        assert!(
            found.is_some(),
            "{name}: the tag must be written in place of the value; joined text has no {pattern}"
        );
        println!("in place ({name}): {:?}", found.expect("checked above"));
    }

    // And the values are gone everywhere.
    let stripped = strip_tags(&after);
    assert!(
        !stripped.to_lowercase().contains("total"),
        "`total` survived"
    );
    assert!(
        !stripped.to_lowercase().contains("change"),
        "`change` survived"
    );

    println!("\nRESULT: PASS");
}

/// Join the lines the adapter's extraction split across operand boundaries.
///
/// The extraction inserts a newline between separate text objects, so a line
/// such as `…[REDACTED-NOUN-0001]  co` continues with `-funding: …` on the
/// next. Collapsing the newline to a space restores the reading order the
/// document has on the page, which is what the in-place assertion needs.
fn strip_tags_line_joins(text: &str) -> String {
    text.split('\n')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}
