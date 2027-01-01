//! Review harness for PDF rehydration (TRD 37.5), through the COMMAND PATH.
//!
//! 1. Redact `REDACTIFY_IN` (rules `proposal` and `total`, labelled tags,
//!    reversible) with `service::apply_redactions`.
//! 2. Simulate an external tool: rewrite the redacted text into a brand-new PDF
//!    with an embedded font, so none of Redactify's own content stream survives.
//! 3. Restore it with `restoration::ai_assisted_restore`.
//!
//! Outputs land in `REDACTIFY_OUT_DIR`: `redacted.pdf`, `returned.pdf`,
//! `restored.pdf`. Check them with an independent reader (pypdf).
//!
//!   $env:REDACTIFY_IN="..."; $env:REDACTIFY_OUT_DIR="out_review\rehydrate"
//!   cargo run --example rehydrate_pdf_review

use std::path::PathBuf;

use pdfium_render::prelude::*;
use redactify_lib::engine::pipeline::CancelToken;
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::formats::pdf_rehydrate::{library, PdfRehydrationAdapter};
use redactify_lib::formats::traits::DocumentAdapter;
use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::recovery::read_recovery_file;
use redactify_lib::restoration::{ai_assisted_restore, RestorationApproval};
use redactify_lib::service::{apply_redactions, set_rules, RedactionRequest, Session};

const PASSWORD: &str = "correct-horse-battery";

fn rule(id: &str, pattern: &str) -> RedactionRule {
    RedactionRule {
        id: id.to_string(),
        name: pattern.to_string(),
        pattern: pattern.to_string(),
        match_type: MatchType::Literal,
        enabled: true,
        category: RuleCategory::Custom,
        ..Default::default()
    }
}

fn page_texts(path: &std::path::Path) -> Vec<String> {
    let mut adapter = PdfRehydrationAdapter::new(path).expect("adapter");
    adapter.open().expect("opens");
    adapter
        .segments()
        .into_iter()
        .map(|segment| segment.content)
        .collect()
}

fn main() {
    let input = PathBuf::from(std::env::var("REDACTIFY_IN").expect("REDACTIFY_IN"));
    let out_dir = PathBuf::from(std::env::var("REDACTIFY_OUT_DIR").expect("REDACTIFY_OUT_DIR"));
    std::fs::create_dir_all(&out_dir).expect("out dir");
    let redacted = out_dir.join("redacted.pdf");
    let returned = out_dir.join("returned.pdf");
    let restored = out_dir.join("restored.pdf");

    // D-179: the repository root is the chosen folder (inputs and out_review/).
    let session = Session::with_folder(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the repository root")
            .to_path_buf(),
    );
    set_rules(
        vec![rule("rule-1", "total"), rule("rule-2", "proposal")],
        &session,
    )
    .expect("rules");
    let response = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Reversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: redacted.to_string_lossy().to_string(),
            password: Some(PASSWORD.into()),
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-rehydrate-review",
        &session,
    )
    .expect("redaction");
    println!("redacted: matches={}", response.match_count);

    // The external tool: new document, text only, embedded Arial.
    let pdfium = library().expect("PDFium");
    let mut document = pdfium.create_new_pdf().expect("new pdf");
    let bytes = std::fs::read("C:/Windows/Fonts/arial.ttf").expect("Arial");
    let font = document
        .fonts_mut()
        .load_true_type_from_bytes(&bytes, false)
        .expect("font");
    for text in page_texts(&redacted) {
        let mut page = document
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::a4())
            .expect("page");
        for (row, line) in text.lines().enumerate().take(60) {
            page.objects_mut()
                .create_text_object(
                    PdfPoints::new(40.0),
                    PdfPoints::new(800.0 - row as f32 * 12.5),
                    line,
                    font,
                    PdfPoints::new(9.0),
                )
                .expect("line");
        }
    }
    document.save_to_file(&returned).expect("returned");

    let payload = read_recovery_file(
        &PathBuf::from(format!("{}.rcpt", redacted.display())),
        PASSWORD,
    )
    .expect("container");
    let report = ai_assisted_restore(
        &returned,
        &restored,
        &payload,
        &[],
        &RestorationApproval::all(&payload),
        &CancelToken::new(),
    )
    .expect("restoration");
    println!(
        "restored: status={:?} verification_passed={} restored_occurrences={} unresolved={}",
        report.status,
        report.verification_passed,
        report.restored_occurrences,
        report.unresolved_entities
    );
    println!("output={}", restored.display());
}
