//! Output verification (TRD sections 69-70).
//!
//! Verification is a separate stage that runs *after* the output has been
//! saved. It re-opens the file and re-runs the original rules over **three**
//! inputs (TRD section 69):
//!
//! 1. the extracted content of every segment,
//! 2. every metadata field, and
//! 3. for container formats, the decoded bytes of every object, stream or
//!    archive member.
//!
//! A match in any of the three fails verification. Text extraction alone is
//! not sufficient: a document whose extracted text is clean can still carry
//! the original value in its Info dictionary.
//!
//! A document is only marked verified when every input was actually inspected
//! and nothing remains. An adapter that cannot expose its metadata or its
//! container bytes reports that it cannot, and the report says so rather than
//! claiming a pass it did not earn.

use std::path::Path;

use crate::engine::matcher::{find_matches_compiled, CompiledRules};
use crate::engine::pipeline::CancelToken;
use crate::error::Result;
use crate::formats::{select_adapter_with, FormatOptions};
use crate::models::{
    verification_warning_code, RedactionRule, VerificationReport, VerificationWarning,
};
use sha2::Digest;

/// How many container objects are scanned in total. Each is scanned in full;
/// its size is bounded where the adapter reads it
/// (`formats::MAX_MEMBER_BYTES`; TRD 70.1).
pub const MAX_RAW_OBJECTS: usize = 512;

/// What a job wrote, so verification can exempt exactly that and nothing
/// else (TRD 1.4 sections 38.1.1.2 and 69).
///
/// Recognition is never by a textual prefix (TRD section 38.1.1.2): a prefix
/// test fails for any custom or empty prefix and exempts original text that
/// merely begins with the default one. It is also no longer "every occurrence
/// of a recorded tag string": that exempted original text which happened to
/// equal a written tag. Instead:
///
/// * **Segment text, by position.** For each segment the job wrote, the
///   SHA-256 of the text as written and the exact `[start, end)` range of
///   every tag in it. When the re-extracted segment is byte-for-byte that text,
///   only those ranges are exempt.
/// * **Everything else, counted.** Metadata, annotations, raw container bytes,
///   and any segment whose re-extracted text differs from what was written:
///   each tag string is exempt at most as many times as the job wrote it. An
///   extra occurrence -- original text that looks like a tag -- is a residual
///   match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrittenTags {
    /// How many times the job wrote each tag.
    pub counts: std::collections::BTreeMap<String, usize>,
    /// Exact tag ranges per segment id, with the hash of the written text.
    pub segments: std::collections::HashMap<String, SegmentTags>,
}

/// The tags one segment carries, by exact position in its written text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentTags {
    /// SHA-256 (hex) of the segment text exactly as written.
    pub text_sha256: String,
    /// `[start, end)` byte ranges of every tag in that text, ascending.
    pub ranges: Vec<(usize, usize)>,
}

impl WrittenTags {
    /// A record with counts only: each listed tag is exempt as many times as
    /// it appears in `tags`. No positions. Used by callers that only know
    /// which tags were written.
    pub fn counted(tags: &[String]) -> Self {
        let mut counts = std::collections::BTreeMap::new();
        for tag in tags.iter().filter(|tag| !tag.is_empty()) {
            *counts.entry(tag.clone()).or_insert(0) += 1;
        }
        Self {
            counts,
            segments: std::collections::HashMap::new(),
        }
    }

    /// The distinct tags written.
    pub fn tags(&self) -> Vec<String> {
        self.counts.keys().cloned().collect()
    }
}

fn sha256_hex(text: &str) -> String {
    format!("{:x}", sha2::Sha256::digest(text.as_bytes()))
}

/// Exempt ranges found by counting: each tag in `budget` is matched at most
/// as many times as its remaining count, longest tags first so a tag that
/// contains a shorter one is not split. The budget is consumed.
fn counted_tag_ranges(
    content: &str,
    budget: &mut std::collections::BTreeMap<String, usize>,
) -> Vec<(usize, usize)> {
    let mut tags: Vec<String> = budget.keys().cloned().collect();
    tags.sort_by_key(|tag| std::cmp::Reverse(tag.len()));
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for tag in tags {
        let mut from = 0usize;
        while budget.get(&tag).copied().unwrap_or(0) > 0 && from < content.len() {
            let Some(offset) = content[from..].find(tag.as_str()) else {
                break;
            };
            let start = from + offset;
            let end = start + tag.len();
            from = end;
            if ranges.iter().any(|(a, b)| start < *b && *a < end) {
                continue;
            }
            ranges.push((start, end));
            if let Some(left) = budget.get_mut(&tag) {
                *left -= 1;
            }
        }
    }
    ranges.sort_unstable();
    ranges
}

/// The exempt ranges for one re-extracted segment: its recorded positions
/// when the text is exactly what was written (consuming those tags from the
/// budget), otherwise the counted fallback.
fn segment_tag_ranges(
    segment_id: &str,
    content: &str,
    written: &WrittenTags,
    budget: &mut std::collections::BTreeMap<String, usize>,
) -> Vec<(usize, usize)> {
    if let Some(record) = written.segments.get(segment_id) {
        if record.text_sha256 == sha256_hex(content) {
            for (start, end) in &record.ranges {
                if let Some(left) = content
                    .get(*start..*end)
                    .and_then(|tag| budget.get_mut(tag))
                {
                    *left = left.saturating_sub(1);
                }
            }
            return record.ranges.clone();
        }
    }
    counted_tag_ranges(content, budget)
}

/// True when a match lies entirely inside a range a written tag occupies.
///
/// `ranges` are ascending and do not overlap, so only the last one that opens
/// at or before the match can hold it.
fn span_is_inside_ranges(ranges: &[(usize, usize)], start: usize, end: usize) -> bool {
    let after = ranges.partition_point(|(open, _)| *open <= start);
    after > 0 && end <= ranges[after - 1].1
}

/// Count the matches in one text input that are not inside a written tag.
///
/// Returns `None` when a rule could not be re-evaluated, which is a failure
/// rather than a clean result.
fn residual_matches_in(
    text: &str,
    rules: &CompiledRules<'_>,
    ranges: &[(usize, usize)],
    cancel: &CancelToken,
) -> Option<usize> {
    let spans = find_matches_compiled(text, rules, cancel).ok()?;
    if spans.is_empty() {
        return Some(0);
    }
    Some(
        spans
            .iter()
            .filter(|span| !span_is_inside_ranges(ranges, span.start, span.end))
            .count(),
    )
}

/// Re-open, re-extract and re-scan a saved output document.
///
/// Verification re-opens the file and re-runs the original rules over **three**
/// inputs (TRD section 69):
///
/// 1. the extracted content of every segment,
/// 2. every metadata field, and
/// 3. for container formats, the decoded bytes of every object, stream or
///    archive member.
///
/// A match in any of the three fails verification. Text extraction alone is
/// not sufficient: a document whose extracted text is clean can still carry
/// the original value in its Info dictionary.
///
/// A document is only marked verified when every input was actually inspected
/// and nothing remains. An adapter that cannot expose its metadata or its
/// container bytes reports that it cannot, and the report says so rather than
/// claiming a pass it did not earn.
pub fn verify_output(
    path: &Path,
    rules: &[RedactionRule],
    written: &[String],
) -> Result<VerificationReport> {
    verify_output_with(
        path,
        rules,
        &WrittenTags::counted(written),
        FormatOptions::default(),
        true,
        &CancelToken::new(),
    )
}

/// [`verify_output`] with the job's own format options and OCR switch.
///
/// Verification re-opens the OUTPUT, so it has to re-open it the same way the
/// redaction opened the input. With OCR on for the job and off for the report,
/// the output's pictures were re-flagged as uninspected and the warning the
/// job had just cleared came straight back -- a correct, fully inspected
/// document reported as not fully sanitised.
pub fn verify_output_with(
    path: &Path,
    rules: &[RedactionRule],
    written: &WrittenTags,
    options: FormatOptions,
    ocr_enabled: bool,
    cancel: &crate::engine::pipeline::CancelToken,
) -> Result<VerificationReport> {
    let owned: Vec<RedactionRule> = rules
        .iter()
        .filter(|rule| rule.enabled)
        .map(|rule| (*rule).clone())
        .collect();
    let checked_rules = owned.len();
    // Compiled once for every input the re-scan reads.
    let compiled = CompiledRules::new(&owned);

    let failed = |remaining: usize,
                  metadata_checked: bool,
                  raw_content_checked: bool,
                  warning: VerificationWarning|
     -> VerificationReport {
        VerificationReport {
            passed: false,
            checked_rules,
            remaining_matches: remaining,
            metadata_checked,
            raw_content_checked,
            // A report that could not be produced inspected nothing, so the
            // OCR scan cannot be claimed either.
            ocr_checked: false,
            output_reopened: false,
            output_sha256: None,
            annotations_checked: false,
            warnings: vec![warning],
        }
    };

    // F35: a part the job's scope skipped is still searched, so a value left
    // there fails verification instead of passing unseen.
    let options = FormatOptions {
        markdown_code: true,
        markdown_urls: true,
        markdown_front_matter: true,
        json_keys: true,
        ..options
    };
    let mut adapter = match select_adapter_with(path, options, ocr_enabled) {
        Ok(adapter) => adapter,
        Err(_) => {
            return Ok(failed(
                0,
                false,
                false,
                VerificationWarning::general(
                    "The output document could not be re-opened for verification, so it is \
                         not marked as verified.",
                ),
            ))
        }
    };

    adapter.set_cancel_token(cancel);

    if let Err(e) = adapter.open() {
        if matches!(e, crate::error::RedactifyError::Cancelled) {
            return Err(crate::error::RedactifyError::Cancelled);
        }
        return Ok(failed(
            0,
            false,
            false,
            VerificationWarning::general(
                "The output document could not be parsed for verification, so it is not marked \
                 as verified.",
            ),
        ));
    }
    let output_reopened = true;
    let output_sha256 = std::fs::read(path)
        .ok()
        .map(|bytes| format!("{:x}", sha2::Sha256::digest(&bytes)));
    let annotations_checked = adapter.annotations_inspectable();

    let mut remaining = 0usize;

    // (1) The extracted content of every segment.
    cancel.check()?;
    // One budget per input kind: segment positions and the counted fallback
    // share it, so a tag exempted by position cannot be exempted again.
    let mut segment_budget = written.counts.clone();
    let mut found_apart: std::collections::HashMap<String, usize> = Default::default();
    for segment in adapter.segments() {
        let ranges = segment_tag_ranges(
            &segment.segment_id,
            &segment.content,
            written,
            &mut segment_budget,
        );
        match residual_matches_in(&segment.content, &compiled, &ranges, cancel) {
            Some(found) => {
                remaining += found;
                found_apart.insert(segment.segment_id.clone(), found);
            }
            None => {
                return Ok(failed(
                    0,
                    false,
                    false,
                    VerificationWarning::general(
                        "A rule could not be re-evaluated during verification, so the output is \
                         not marked as verified.",
                    ),
                ));
            }
        }
    }

    // (1b) F38 (D-184): the same pages with pieces the pen never moved
    // between read joined. Only matches the apart reading did not count add.
    for (segment_id, view) in adapter.joined_views() {
        cancel.check()?;
        let joined = view.text;
        let ranges = counted_tag_ranges(&joined, &mut written.counts.clone());
        let Some(found) = residual_matches_in(&joined, &compiled, &ranges, cancel) else {
            return Ok(failed(
                0,
                false,
                false,
                VerificationWarning::general(
                    "A rule could not be re-evaluated during verification, so the output is \
                     not marked as verified.",
                ),
            ));
        };
        remaining += found.saturating_sub(found_apart.get(&segment_id).copied().unwrap_or(0));
    }

    // (2) Every metadata field. An adapter that cannot expose its metadata
    // reports `false` here, and the report says NOT INSPECTED rather than
    // claiming a pass (TRD section 69).
    cancel.check()?;
    let metadata_checked = adapter.metadata_inspectable();
    // Metadata and annotations share one counted budget.
    let mut field_budget = written.counts.clone();
    for value in adapter.metadata_fields() {
        cancel.check()?;
        let ranges = counted_tag_ranges(&value, &mut field_budget);
        match residual_matches_in(&value, &compiled, &ranges, cancel) {
            Some(found) => remaining += found,
            None => {
                return Ok(failed(
                    remaining,
                    metadata_checked,
                    false,
                    VerificationWarning::general(
                        "A rule could not be re-evaluated against the document metadata, so the \
                         output is not marked as verified.",
                    ),
                ));
            }
        }
    }

    // (2b) Annotation and comment values (TRD section 29). Annotations are
    // content no segment extraction reaches -- a PDF job removes every
    // non-`/Link` annotation, but a link's own tooltip text survives -- so a
    // value that reached the output through one has to be scanned here.
    cancel.check()?;
    for value in adapter.annotations_fields() {
        cancel.check()?;
        let ranges = counted_tag_ranges(&value, &mut field_budget);
        match residual_matches_in(&value, &compiled, &ranges, cancel) {
            Some(found) => remaining += found,
            None => {
                return Ok(failed(
                    remaining,
                    metadata_checked,
                    false,
                    VerificationWarning::general(
                        "A rule could not be re-evaluated against the document's annotations, so \
                         the output is not marked as verified.",
                    ),
                ));
            }
        }
    }

    // (3) The decoded bytes of every container object, stream or archive
    // member. This is what catches a value that survives in a part of the file
    // no segment extraction reaches.
    //
    // An error here means the container could not be fully enumerated (an
    // archive member beyond the resource limit, an unreadable file), so the
    // report fails rather than scanning a partial listing and claiming a pass
    // over content it never saw.
    cancel.check()?;
    let raw_content_checked = adapter.raw_content_inspectable();
    let (raw, unreadable) = match adapter.raw_container_scan() {
        Ok(scan) => scan,
        Err(_) => {
            return Ok(failed(
                remaining,
                metadata_checked,
                raw_content_checked,
                VerificationWarning::general(
                    "The file contents could not be fully enumerated during verification, so the \
                     output is not marked as verified.",
                ),
            ));
        }
    };
    let truncated = raw.len().saturating_sub(MAX_RAW_OBJECTS);
    // The raw container bytes share one counted budget across every member.
    let mut raw_budget = written.counts.clone();
    for bytes in raw.iter().take(MAX_RAW_OBJECTS) {
        cancel.check()?;
        let text = String::from_utf8_lossy(bytes);
        let ranges = counted_tag_ranges(&text, &mut raw_budget);
        match residual_matches_in(&text, &compiled, &ranges, cancel) {
            Some(found) => remaining += found,
            None => {
                return Ok(failed(
                    remaining,
                    metadata_checked,
                    raw_content_checked,
                    VerificationWarning::general(
                        "A rule could not be re-evaluated against the decoded file contents, so \
                         the output is not marked as verified.",
                    ),
                ));
            }
        }
    }

    // Warnings: whatever the adapter could not inspect, plus the layout and
    // font substitutions a PDF job records (TRD section 70).
    let mut warnings: Vec<VerificationWarning> = adapter
        .unsupported_content()
        .into_iter()
        .map(|item| {
            VerificationWarning::new(
                verification_warning_code::UNSUPPORTED_OBJECT,
                item.count,
                item.message,
            )
        })
        .collect();

    if truncated > 0 {
        warnings.push(VerificationWarning::new(
            verification_warning_code::UNSUPPORTED_OBJECT,
            truncated,
            "Some container objects were not scanned because the document holds more than the \
             verification limit.",
        ));
    }

    if unreadable > 0 {
        warnings.push(VerificationWarning::new(
            verification_warning_code::UNSUPPORTED_OBJECT,
            unreadable,
            "Some data inside the file could not be decoded, so it was not fully searched \
             during verification.",
        ));
    }

    warnings.extend(adapter.verification_warnings());

    // A document is verified only when nothing remains, every input was
    // inspected, and nothing was left uninspected.
    let uninspected = !metadata_checked
        || !raw_content_checked
        || warnings
            .iter()
            .any(|warning| warning.code == verification_warning_code::UNSUPPORTED_OBJECT);

    Ok(VerificationReport {
        passed: remaining == 0 && !uninspected,
        checked_rules,
        remaining_matches: remaining,
        metadata_checked,
        raw_content_checked,
        // What the adapter actually did with the images, not what was asked of
        // it: a member it could not decode leaves this false.
        ocr_checked: adapter.ocr_checked(),
        output_reopened,
        annotations_checked,
        output_sha256,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MatchType, RuleCategory};

    fn rule(pattern: &str) -> RedactionRule {
        RedactionRule {
            id: "secret".to_string(),
            name: "secret".to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Literal,
            case_sensitive: true,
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

    /// Shadow of the fallible function; the tests never cancel, so this always
    /// succeeds and the call sites do not need `.expect(...)`.
    fn verify_output_with(
        path: &Path,
        rules: &[RedactionRule],
        written: &[String],
        options: FormatOptions,
        ocr_enabled: bool,
    ) -> VerificationReport {
        super::verify_output_with(
            path,
            rules,
            &super::WrittenTags::counted(written),
            options,
            ocr_enabled,
            &CancelToken::new(),
        )
        .expect("verification runs")
    }

    fn verify_output(
        path: &Path,
        rules: &[RedactionRule],
        written: &[String],
    ) -> VerificationReport {
        super::verify_output(path, rules, written).expect("verification runs")
    }

    #[test]
    fn a_clean_output_has_no_residual_matches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(
            &path,
            "The \u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588} code",
        )
        .unwrap();
        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert_eq!(report.remaining_matches, 0);
    }

    /// C30: html5ever keeps only the first of a repeated attribute, so the
    /// second value is no segment; the raw scan must still find it.
    #[test]
    fn a_value_in_a_repeated_html_attribute_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.html");
        std::fs::write(
            &path,
            "<html><body><a href=\"/ok\" href=\"/x?t=SECRET\">link</a></body></html>",
        )
        .unwrap();
        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(!report.passed);
    }

    /// F35: a part the job's scope skipped is still searched by verification.
    #[test]
    fn a_match_in_a_skipped_part_fails() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("out.md");
        std::fs::write(&md, "Text\n\n```\nSECRET\n```\n").unwrap();
        let report = verify_output(&md, &[rule("SECRET")], &[]);
        assert!(!report.passed);
        let json = dir.path().join("out.json");
        std::fs::write(&json, "{\"SECRET\": \"ok\"}").unwrap();
        let report = verify_output(&json, &[rule("SECRET")], &[]);
        assert!(!report.passed);
    }

    /// F38 (D-184): a value drawn as two back-to-back pieces is read apart, so
    /// no rule matches it there; verification also reads the pieces joined.
    #[test]
    fn a_value_split_across_two_text_pieces_fails() {
        use lopdf::{dictionary, Document, Object, Stream};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pdf");
        let mut d = Document::with_version("1.7");
        let pages = d.new_object_id();
        let font = d.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier",
            "Encoding" => "WinAnsiEncoding",
        });
        let content = d.add_object(Stream::new(
            dictionary! {},
            b"BT /F1 12 Tf 1 0 0 1 40 750 Tm (SEC) Tj (RET) Tj ET".to_vec(),
        ));
        let page = d.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => content,
        });
        d.objects.insert(
            pages,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            }),
        );
        let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        d.trailer.set("Root", catalog);
        d.save(&path).unwrap();
        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(!report.passed);
        assert_eq!(report.remaining_matches, 1);
    }

    #[test]
    fn residual_match_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "The SECRET code").unwrap();
        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(!report.passed);
        assert_eq!(report.remaining_matches, 1);
    }

    #[test]
    fn unreadable_output_is_not_verified() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.txt");
        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(!report.passed);
    }

    /// A written tag is not residual content.
    ///
    /// `[REDACTED-CARD-NO-0001]` contains `CARD`. If a rule matches it, every
    /// labelled job fails verification and the user is told their correct
    /// output is wrong.
    #[test]
    fn a_written_tag_is_not_reported_as_a_residual_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "Value: [REDACTED-CARD-NO-0001]").unwrap();

        let mut card = rule("CARD");
        card.case_sensitive = true;

        let report = verify_output(&path, &[card], &["[REDACTED-CARD-NO-0001]".to_string()]);
        assert_eq!(
            report.remaining_matches, 0,
            "a written tag must not count as a residual match: {:?}",
            report.warnings
        );
    }

    /// B25 (TRD 1.4 sections 38.1.1.2 and 69): a tag is exempt only as often
    /// as the job wrote it. Original text that happens to equal a written tag
    /// is an EXTRA occurrence and counts as a residual match; it used to be
    /// exempted with every other occurrence of the string.
    #[test]
    fn an_extra_occurrence_of_a_written_tag_is_a_residual_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "[RDT-CARD-0001] and [RDT-CARD-0001]").unwrap();
        let mut card = rule("CARD");
        card.case_sensitive = true;

        // Written once: one occurrence exempt, the other is residual.
        let once = verify_output(&path, &[card.clone()], &["[RDT-CARD-0001]".to_string()]);
        assert_eq!(once.remaining_matches, 1, "{:?}", once.warnings);
        assert!(!once.passed);

        // Written twice: both exempt.
        let twice = verify_output(
            &path,
            &[card],
            &["[RDT-CARD-0001]".to_string(), "[RDT-CARD-0001]".to_string()],
        );
        assert_eq!(twice.remaining_matches, 0, "{:?}", twice.warnings);
    }

    /// B25: with a position record, ONLY the recorded range is exempt, even
    /// when the job wrote the same tag text once and the document carries a
    /// second, original copy elsewhere in the same segment. And when the
    /// re-extracted text is not what was written, the positions are not
    /// trusted and the counted fallback applies.
    #[test]
    fn recorded_positions_exempt_only_the_written_range() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        let text = "[RDT-CARD-0001] then [RDT-CARD-0001]";
        std::fs::write(&path, text).unwrap();
        let mut adapter = crate::formats::select_adapter(&path).unwrap();
        adapter.open().unwrap();
        let segment_id = adapter.segments()[0].segment_id.clone();
        let content = adapter.segments()[0].content.clone();
        let mut card = rule("CARD");
        card.case_sensitive = true;

        let positioned = |ranges: Vec<(usize, usize)>, hash: String| {
            let mut written = WrittenTags::counted(&["[RDT-CARD-0001]".to_string()]);
            written.segments.insert(
                segment_id.clone(),
                SegmentTags {
                    text_sha256: hash,
                    ranges,
                },
            );
            written
        };

        // The SECOND occurrence is the written one; the first is original text.
        let second = content.rfind("[RDT-CARD-0001]").unwrap();
        let written = positioned(vec![(second, second + 15)], sha256_hex(&content));
        let report = super::verify_output_with(
            &path,
            &[card.clone()],
            &written,
            FormatOptions::default(),
            true,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(
            report.remaining_matches, 1,
            "only the written range is exempt"
        );

        // A hash that does not match the re-extracted text: positions are
        // ignored, and the counted fallback exempts exactly one occurrence.
        let stale = positioned(vec![(0, 15), (second, second + 15)], "0".repeat(64));
        let report = super::verify_output_with(
            &path,
            &[card],
            &stale,
            FormatOptions::default(),
            true,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(
            report.remaining_matches, 1,
            "fallback: one written, one residual"
        );
    }

    /// The prefix is not what identifies a tag.
    ///
    /// A job with a custom prefix writes `[X-CARD-0001]`, which contains no
    /// `[REDACTED`. Recognising tags by prefix would report this correct
    /// output as still containing matches (TRD section 38.1.1.2).
    #[test]
    fn a_custom_prefix_is_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "Value: [X-CARD-0001]").unwrap();

        let report = verify_output(&path, &[rule("CARD")], &["[X-CARD-0001]".to_string()]);
        assert_eq!(report.remaining_matches, 0);
    }

    /// An empty prefix writes `[CARD-0001]`, which also has no `[REDACTED`.
    #[test]
    fn an_empty_prefix_is_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "Value: [CARD-0001]").unwrap();

        let report = verify_output(&path, &[rule("CARD")], &["[CARD-0001]".to_string()]);
        assert_eq!(report.remaining_matches, 0);
    }

    /// Original text that merely begins with the default prefix is still
    /// checked, because only the job's own recorded tags are excluded.
    #[test]
    fn original_text_resembling_a_tag_is_still_scanned() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "The [REDACTED-CARD-9999] note").unwrap();

        // The job wrote a *different* tag, so this text is not exempt.
        let report = verify_output(
            &path,
            &[rule("CARD")],
            &["[REDACTED-CARD-0001]".to_string()],
        );
        assert_eq!(report.remaining_matches, 1);
        assert!(!report.passed);
    }

    /// A tag only exempts a match that lies inside it, not one beside it.
    #[test]
    fn a_match_beside_a_tag_is_still_counted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "[REDACTED-CARD-0001] and CARD").unwrap();

        let report = verify_output(
            &path,
            &[rule("CARD")],
            &["[REDACTED-CARD-0001]".to_string()],
        );
        assert_eq!(report.remaining_matches, 1);
    }

    /// A format that carries no metadata and is not a container has nothing
    /// beyond its content to inspect: enumerating zero metadata fields and
    /// zero container objects IS the complete inspection (TRD section 69 --
    /// input (3) applies "for container formats"). Failing such a document
    /// anyway would mark every plain-text output as unverifiable and, through
    /// the UI's Export gate, unexportable.
    #[test]
    fn a_format_without_metadata_or_container_is_verified_when_clean() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "nothing sensitive").unwrap();

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(
            report.passed,
            "a clean text file has no metadata and no container, so its inspection is complete: \
             {:?}",
            report.warnings
        );
        assert_eq!(report.remaining_matches, 0);
    }

    /// An adapter that declares content it could not inspect must not be
    /// marked verified, even when the text that WAS extracted is clean. A DOCX
    /// holding a media part (an image or embedded object) is the standing
    /// example: pixels are not text, and a value can be visible in them.
    #[test]
    fn a_document_with_uninspected_content_is_not_verified() {
        use std::io::Write as _;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        let file = std::fs::File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        zip.start_file("[Content_Types].xml", options).unwrap();
        zip.write_all(
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
        )
        .unwrap();
        zip.start_file("word/document.xml", options).unwrap();
        zip.write_all(
            br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>nothing sensitive</w:t></w:r></w:p></w:body></w:document>"#,
        )
        .unwrap();
        // The part no text extraction reaches.
        zip.start_file("word/media/image1.png", options).unwrap();
        zip.write_all(b"\x89PNG\r\n\x1a\nnot-inspectable").unwrap();
        zip.finish().unwrap();

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(
            !report.passed,
            "a document carrying content that was not inspected must not be marked verified: \
             {:?}",
            report.warnings
        );
    }

    /// The other side of the same coin: a DOCX whose pictures WERE read is
    /// fully verified, and the report says the OCR scan ran.
    ///
    /// This is the defect the whole change exists for. Every document holding
    /// an image used to end `VERIFIED_WITH_WARNINGS`, because no OCR engine
    /// was bundled and the picture could never be inspected (TRD sections 2.1
    /// and 34).
    #[test]
    fn a_document_whose_images_were_read_is_verified() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        let mut png = Vec::new();
        crate::formats::ocr::test_support::text_image("secret")
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        crate::formats::test_support::write_docx(
            &path,
            crate::formats::test_support::MINIMAL_DOCUMENT,
            &[("word/media/image1.png".to_string(), png)],
        );

        // The picture's word is lower case, so the case-sensitive rule does
        // not match it: the point of the test is the inspection, not a match.
        let report = verify_output_with(
            &path,
            &[rule("SECRET")],
            &[],
            crate::formats::FormatOptions::default(),
            true,
        );
        assert!(
            report.ocr_checked,
            "the picture was read, so the OCR scan must be reported: {:?}",
            report.warnings
        );
        assert!(
            report.passed,
            "a document whose pictures were read is fully inspected: {:?}",
            report.warnings
        );
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    /// The panel's "Annotations & comments" row reports what the backend
    /// actually did. A DOCX enumerates its comment parts, so the row must not
    /// stay hardcoded NOT INSPECTED for it.
    #[test]
    fn a_docx_reports_that_its_comments_were_inspected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        let comments =
            "<w:comments><w:comment><w:p><w:r><w:t>nothing sensitive</w:t></w:r></w:p></w:comment></w:comments>";
        crate::formats::test_support::write_docx(
            &path,
            crate::formats::test_support::MINIMAL_DOCUMENT,
            &[(
                "word/comments.xml".to_string(),
                comments.as_bytes().to_vec(),
            )],
        );

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(
            report.annotations_checked,
            "the comment parts were enumerated, so the report must say so"
        );
        assert_eq!(report.remaining_matches, 0, "{:?}", report.warnings);
    }

    /// Write a minimal OOXML package from the given members.
    fn write_ooxml(path: &Path, members: &[(&str, &[u8])]) {
        use std::io::Write as _;
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        for (name, bytes) in members {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    /// An XLSX reads `xl/comments*` as content, so its comment cells are
    /// inspected and the row must say so.
    #[test]
    fn an_xlsx_reports_that_its_comments_were_inspected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.xlsx");
        write_ooxml(
            &path,
            &[
                ("[Content_Types].xml", b"<?xml version=\"1.0\"?><Types/>"),
                ("xl/workbook.xml", b"<?xml version=\"1.0\"?><workbook/>"),
                (
                    "xl/comments1.xml",
                    b"<?xml version=\"1.0\"?><comments><comment><text>nothing sensitive</text></comment></comments>",
                ),
            ],
        );

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(
            report.annotations_checked,
            "the comment parts were enumerated, so the report must say so: {:?}",
            report.warnings
        );
        assert_eq!(report.remaining_matches, 0, "{:?}", report.warnings);
    }

    /// A PPTX reads `ppt/comments` as content, so the same holds for it.
    #[test]
    fn a_pptx_reports_that_its_comments_were_inspected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pptx");
        crate::formats::test_support::write_pptx(
            &path,
            "<p:sld><p:cSld><p:spTree><a:p><a:r><a:t>nothing sensitive</a:t></a:r></a:p></p:spTree></p:cSld></p:sld>",
            &[(
                "ppt/comments/comment1.xml".to_string(),
                b"<?xml version=\"1.0\"?><p:cmLst><p:cm><p:text>nothing sensitive</p:text></p:cm></p:cmLst>"
                    .to_vec(),
            )],
        );

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(
            report.annotations_checked,
            "the comment parts were enumerated, so the report must say so: {:?}",
            report.warnings
        );
        assert_eq!(report.remaining_matches, 0, "{:?}", report.warnings);
    }

    /// A format that cannot enumerate its annotations reports NOT INSPECTED
    /// rather than a pass it did not earn (TRD section 69). Plain text is the
    /// standing example.
    #[test]
    fn a_format_without_annotations_reports_them_as_uninspected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        std::fs::write(&path, "nothing sensitive").unwrap();

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert!(
            !report.annotations_checked,
            "a text file has no annotations to enumerate, so the row is NOT INSPECTED"
        );
    }

    /// The `count` on an `UNSUPPORTED_OBJECT` warning is the number of parts
    /// that were not inspected, not the number of warning entries.
    ///
    /// TRD section 70 defines the count as how many times the condition
    /// occurred, and the interface shows that number to the user ("N part(s)
    /// of the file could not be inspected"). Hardcoding 1 told a document with
    /// four images that one part was uninspected, understating the exposure on
    /// every package that carries more than one media member.
    #[test]
    fn the_unsupported_object_count_is_the_number_of_uninspected_parts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        let media: Vec<(String, Vec<u8>)> = (1..=4)
            .map(|index| {
                (
                    format!("word/media/image{index}.png"),
                    b"\x89PNG\r\n\x1a\nnot-inspectable".to_vec(),
                )
            })
            .collect();
        crate::formats::test_support::write_docx(
            &path,
            crate::formats::test_support::MINIMAL_DOCUMENT,
            &media,
        );

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        let warning = report
            .warnings
            .iter()
            .find(|warning| {
                warning.code == crate::models::verification_warning_code::UNSUPPORTED_OBJECT
            })
            .expect("a package with uninspected media must warn");
        assert_eq!(
            warning.count, 4,
            "the count is the number of uninspected parts, not the number of warnings: {:?}",
            report.warnings
        );
        assert!(
            warning.message.contains("word/media/image4.png"),
            "the message must still name the parts: {:?}",
            warning.message
        );
    }

    /// Defect 5. An XML element name is markup, not content. `docProps/app.xml`
    /// holds `<TotalTime>0</TotalTime>`, and a case-insensitive rule `total`
    /// matched the element name -- a false residual match the user could never
    /// remove, which left every clean document marked as unverified.
    #[test]
    fn an_xml_element_name_is_not_a_residual_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        crate::formats::test_support::write_docx(
            &path,
            crate::formats::test_support::MINIMAL_DOCUMENT,
            &[(
                "docProps/app.xml".to_string(),
                b"<Properties><TotalTime>0</TotalTime></Properties>".to_vec(),
            )],
        );

        let mut total = rule("total");
        total.case_sensitive = false;

        let report = verify_output(&path, &[total], &[]);
        assert_eq!(
            report.remaining_matches, 0,
            "an element name is markup, not a value: {:?}",
            report.warnings
        );
    }

    /// The other half of the same change: a genuine value in a member no
    /// segment extraction reaches is still caught, even when it sits in an
    /// attribute value rather than a text node.
    #[test]
    fn a_value_in_an_attribute_is_still_a_residual_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        crate::formats::test_support::write_docx(
            &path,
            crate::formats::test_support::MINIMAL_DOCUMENT,
            &[(
                "word/settings.xml".to_string(),
                b"<w:settings><w:x w:val=\"SECRET\"/></w:settings>".to_vec(),
            )],
        );

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert_eq!(
            report.remaining_matches, 1,
            "a value in an attribute of a member no segment reaches must still be found: {:?}",
            report.warnings
        );
    }

    /// A value in a text node of an unscanned member is still caught too.
    #[test]
    fn a_value_in_a_text_node_is_still_a_residual_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        crate::formats::test_support::write_docx(
            &path,
            crate::formats::test_support::MINIMAL_DOCUMENT,
            &[(
                "docProps/app.xml".to_string(),
                b"<Properties><Company>SECRET</Company></Properties>".to_vec(),
            )],
        );

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert_eq!(report.remaining_matches, 1, "{:?}", report.warnings);
    }

    /// A keyword riding in a relationship target (`word/_rels/document.xml.rels`,
    /// e.g. a `mailto:` or hyperlink `Target`) is caught by the leak check. No
    /// segment extraction reads `.rels`, but the raw container scan decodes
    /// every member, so the run is reported as not verified.
    #[test]
    fn a_value_in_a_rels_hyperlink_target_is_caught() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        crate::formats::test_support::write_docx(
            &path,
            crate::formats::test_support::MINIMAL_DOCUMENT,
            &[(
                "word/_rels/document.xml.rels".to_string(),
                br#"<Relationships><Relationship Target="mailto:SECRET@example.com" TargetMode="External"/></Relationships>"#.to_vec(),
            )],
        );

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert_eq!(
            report.remaining_matches, 1,
            "a keyword in a relationship target must be found: {:?}",
            report.warnings
        );
        assert!(!report.passed);
    }

    /// C16: the places DOCX redaction does not reach must still fail
    /// verification, so a value left there is never reported as clean.
    #[test]
    fn values_docx_redaction_does_not_reach_still_fail_verification() {
        type Case<'a> = (&'a str, Vec<(String, Vec<u8>)>);
        let cases: [Case; 4] = [
            ("<w:p><w:del><w:r><w:delText>SECRET</w:delText></w:r></w:del></w:p>", vec![]),
            ("<w:p><w:r><w:drawing><wp:docPr id=\"1\" name=\"p\" descr=\"SECRET\"/></w:drawing></w:r></w:p>", vec![]),
            ("<w:p><w:r><w:t>&#83;ECRET</w:t></w:r></w:p>", vec![]),
            (
                "<w:p><w:r><w:t>hello</w:t></w:r></w:p>",
                vec![(
                    "word/glossary/document.xml".to_string(),
                    b"<w:glossaryDocument><w:p><w:r><w:t>SECRET</w:t></w:r></w:p></w:glossaryDocument>".to_vec(),
                )],
            ),
        ];
        for (index, (body, extra)) in cases.iter().enumerate() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("out.docx");
            crate::formats::test_support::write_docx(
                &path,
                &format!("<w:document><w:body>{body}</w:body></w:document>"),
                extra,
            );
            let report = verify_output(&path, &[rule("SECRET")], &[]);
            assert!(!report.passed, "case {index} passed verification");
        }
    }

    /// C18: PPTX parts redaction does not reach must still fail verification.
    #[test]
    fn values_pptx_redaction_does_not_reach_still_fail_verification() {
        let slide = "<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>hello</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>";
        let parts = [
            (
                "ppt/slideLayouts/slideLayout1.xml",
                "<p:sldLayout><a:t>SECRET</a:t></p:sldLayout>",
            ),
            (
                "ppt/slideMasters/slideMaster1.xml",
                "<p:sldMaster><a:t>SECRET</a:t></p:sldMaster>",
            ),
            (
                "ppt/charts/chart1.xml",
                "<c:chartSpace><c:v>SECRET</c:v></c:chartSpace>",
            ),
            (
                "ppt/diagrams/data1.xml",
                "<dgm:dataModel><a:t>SECRET</a:t></dgm:dataModel>",
            ),
            (
                "ppt/comments/comment1.xml",
                "<p:cmLst><p:cm><p:text>SECRET</p:text></p:cm></p:cmLst>",
            ),
            (
                "ppt/slides/slide2.xml",
                "<p:sld><p:cNvPr id=\"2\" name=\"p\" descr=\"SECRET\"/></p:sld>",
            ),
        ];
        for (name, xml) in parts {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("out.pptx");
            crate::formats::test_support::write_pptx(
                &path,
                slide,
                &[(name.to_string(), xml.as_bytes().to_vec())],
            );
            let report = verify_output(&path, &[rule("SECRET")], &[]);
            assert!(!report.passed, "{name} passed verification");
        }
    }

    /// A keyword in a field code (`w:instrText`) is caught too. A field code is
    /// not a `<w:t>` run, so segment extraction never reads it, but the raw
    /// container scan decodes `word/document.xml` itself as well.
    #[test]
    fn a_value_in_a_field_code_is_caught() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.docx");
        crate::formats::test_support::write_docx(
            &path,
            concat!(
                "<w:document><w:body><w:p>",
                "<w:r><w:t>hello</w:t></w:r>",
                "<w:r><w:instrText>HYPERLINK \"mailto:SECRET@example.com\"</w:instrText></w:r>",
                "</w:p></w:body></w:document>"
            ),
            &[],
        );

        let report = verify_output(&path, &[rule("SECRET")], &[]);
        assert_eq!(
            report.remaining_matches, 1,
            "a keyword in a field code must be found: {:?}",
            report.warnings
        );
        assert!(!report.passed);
    }
}
