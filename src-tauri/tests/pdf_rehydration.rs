//! PDF rehydration (owner decision D-138, DEF-15): a PDF that an external tool
//! regenerated, with its fonts embedded as subsets, gets its approved
//! placeholders restored. Synthetic data only.
//!
//! The "external tool" is simulated by writing the redacted document's text
//! into a brand-new PDF with PDFium, which is what a tool that re-typesets the
//! document produces: none of Redactify's own content stream survives.

use std::path::Path;

use pdfium_render::prelude::*;
use redactify_lib::engine::pipeline::{run_pipeline, CancelToken, PipelineOptions};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::formats::pdf_rehydrate::{library, PdfRehydrationAdapter};
use redactify_lib::formats::traits::DocumentAdapter;
use redactify_lib::models::{MatchType, RedactionRule, RuleCategory};
use redactify_lib::placeholder::PlaceholderConfig;
use redactify_lib::recovery::{create_recovery_file, read_recovery_file};
use redactify_lib::restoration::{ai_assisted_restore, RestorationApproval, RestorationStatus};

const PASSWORD: &str = "correct horse battery staple";
const SECRET: &str = "TEST_SECRET_ALPHA";

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/pdf/multiple_occurrences.pdf")
}

fn text_of(path: &Path) -> Vec<String> {
    let mut adapter = PdfRehydrationAdapter::new(path).expect("adapter");
    adapter.open().expect("opens");
    adapter
        .segments()
        .into_iter()
        .map(|segment| segment.content)
        .collect()
}

/// A TrueType font every supported system has: Arial on Windows and macOS,
/// DejaVu Sans on Linux.
fn installed_font() -> Vec<u8> {
    [
        "C:/Windows/Fonts/arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|path| std::fs::read(path).ok())
    .expect("Arial or DejaVu Sans is installed")
}

/// Write `pages` (lines of text) as a new PDF, in an embedded subset of an
/// installed font or a standard, non-embedded font.
fn regenerate(pages: &[String], destination: &Path, embed_font: bool) {
    let pdfium = library().expect("the PDFium library is available");
    let mut document = pdfium.create_new_pdf().expect("new document");
    let font = if embed_font {
        let bytes = installed_font();
        document
            .fonts_mut()
            .load_true_type_from_bytes(&bytes, false)
            .expect("embedded font")
    } else {
        document.fonts_mut().helvetica()
    };
    for text in pages {
        let mut page = document
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::a4())
            .expect("page");
        for (row, line) in text.lines().enumerate() {
            page.objects_mut()
                .create_text_object(
                    PdfPoints::new(50.0),
                    PdfPoints::new(780.0 - row as f32 * 20.0),
                    line,
                    font,
                    PdfPoints::new(12.0),
                )
                .expect("text object");
        }
    }
    document.save_to_file(destination).expect("saved");
}

fn redact(
    directory: &Path,
) -> (
    std::path::PathBuf,
    redactify_lib::recovery::RecoveryPayload,
    Vec<String>,
) {
    let input = directory.join("in.pdf");
    std::fs::copy(fixture(), &input).expect("copy the fixture");
    let output = directory.join("sanitised.pdf");
    let options = PipelineOptions {
        replacement_mode: ReplacementMode::Fixed {
            value: "[REDACTED]".to_string(),
        },
        reversible: true,
        rehydration_capable: true,
        placeholder_config: PlaceholderConfig::default(),
        ..Default::default()
    };
    let rules = vec![RedactionRule {
        id: "r".to_string(),
        name: "secret".to_string(),
        pattern: SECRET.to_string(),
        match_type: MatchType::Literal,
        enabled: true,
        category: RuleCategory::Custom,
        label: Some("PERSON".to_string()),
        ..Default::default()
    }];
    let outcome =
        run_pipeline(&input, &output, &rules, &options, &CancelToken::new()).expect("redaction");
    let container = directory.join("sanitised.rcpt");
    create_recovery_file(
        &container,
        &outcome.recovery_mapping.expect("mapping"),
        PASSWORD,
    )
    .expect("container");
    let payload = read_recovery_file(&container, PASSWORD).expect("payload");
    let tags = outcome
        .placeholders
        .iter()
        .map(|p| p.placeholder.clone())
        .collect();
    (output, payload, tags)
}

fn round_trip(embed_font: bool) {
    let directory = tempfile::tempdir().expect("temp dir");
    let (output, payload, tags) = redact(directory.path());
    assert_eq!(tags.len(), 1);

    // The redacted PDF is rendered by Redactify's own writer; what the tool
    // returns is a different file.
    let returned = directory.path().join("returned.pdf");
    regenerate(&text_of(&output), &returned, embed_font);
    let returned_text = text_of(&returned).join("\n");
    assert!(
        returned_text.contains(&tags[0]),
        "the returned PDF carries the tag"
    );
    assert!(!returned_text.contains(SECRET));

    let restored = directory.path().join("restored.pdf");
    let report = ai_assisted_restore(
        &returned,
        &restored,
        &payload,
        &[],
        &RestorationApproval::all(&payload),
        &CancelToken::new(),
    )
    .expect("the restoration runs");

    assert_eq!(report.status, RestorationStatus::Complete, "{report:?}");
    assert!(report.verification_passed);
    assert_eq!(report.restored_occurrences, 3);

    let restored_text = text_of(&restored).join("\n");
    assert_eq!(
        restored_text.matches(SECRET).count(),
        3,
        "{restored_text:?}"
    );
    assert!(!restored_text.contains(&tags[0]), "no tag is left");
    assert!(restored_text.contains("first") && restored_text.contains("third"));
}

#[test]
fn a_regenerated_pdf_with_an_embedded_subset_font_is_restored() {
    round_trip(true);
}

#[test]
fn a_regenerated_pdf_with_a_standard_font_is_restored() {
    round_trip(false);
}

/// The user keeps the second occurrence as a tag: only the other two are restored,
/// and the kept one is not mistaken for a restored one.
#[test]
fn a_kept_occurrence_stays_a_tag_in_a_regenerated_pdf() {
    let directory = tempfile::tempdir().expect("temp dir");
    let (output, payload, tags) = redact(directory.path());
    let returned = directory.path().join("returned.pdf");
    regenerate(&text_of(&output), &returned, true);

    let mut approval = RestorationApproval::all(&payload);
    approval
        .excluded_occurrences
        .push(redactify_lib::restoration::OccurrenceRef {
            placeholder: tags[0].clone(),
            index: 1,
        });
    let restored = directory.path().join("restored.pdf");
    let report = ai_assisted_restore(
        &returned,
        &restored,
        &payload,
        &[],
        &approval,
        &CancelToken::new(),
    )
    .expect("the restoration runs");

    assert_eq!(report.status, RestorationStatus::Complete, "{report:?}");
    assert_eq!(report.restored_occurrences, 2);
    let lines: Vec<String> = text_of(&restored)
        .join(
            "
",
        )
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].starts_with(SECRET) && lines[0].ends_with("first"));
    assert!(lines[1].starts_with(&tags[0]) && lines[1].ends_with("second"));
    assert!(lines[2].starts_with(SECRET) && lines[2].ends_with("third"));
}
