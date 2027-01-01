//! Run one manual-region job through the COMMAND PATH (TRD 80), for review.
//!
//! No rules: only the boxes. Irreversible. Counts only are printed.
//!
//!   REDACTIFY_IN       source PDF or image
//!   REDACTIFY_OUT      destination
//!   REDACTIFY_REGIONS  boxes as `page,x,y,width,height` fractions, `;`-separated
//!
//! Run with:
//!   $env:REDACTIFY_IN="..."; $env:REDACTIFY_OUT="out_review\x.pdf"
//!   $env:REDACTIFY_REGIONS="1,0.1,0.1,0.3,0.05"; cargo run --example regions_review

use std::path::PathBuf;

use redactify_lib::models::{RedactionMode, Region};
use redactify_lib::service::{apply_redactions, set_manual_regions, RedactionRequest, Session};

fn main() {
    let input = PathBuf::from(std::env::var("REDACTIFY_IN").expect("REDACTIFY_IN must be set"));
    let output = PathBuf::from(std::env::var("REDACTIFY_OUT").expect("REDACTIFY_OUT must be set"));
    let regions: Vec<Region> = std::env::var("REDACTIFY_REGIONS")
        .expect("REDACTIFY_REGIONS must be set")
        .split(';')
        .map(|text| {
            let n: Vec<f64> = text
                .split(',')
                .map(|v| v.trim().parse().expect("a number"))
                .collect();
            assert_eq!(n.len(), 5, "page,x,y,width,height");
            Region {
                page: n[0] as u32,
                x: n[1],
                y: n[2],
                width: n[3],
                height: n[4],
            }
        })
        .collect();
    assert!(input.is_file(), "no such input: {}", input.display());

    // D-179: the repository root is the chosen folder (inputs and out_review/).
    let session = Session::with_folder(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the repository root")
            .to_path_buf(),
    );
    let id = input.to_string_lossy().to_string();
    let held = set_manual_regions(&id, regions, &session).expect("regions");
    let response = apply_redactions(
        RedactionRequest {
            document_id: id,
            mode: RedactionMode::Irreversible,
            replacement_tag: "[RDT]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: None,
            ocr_enabled: false,
            placeholder_config: None,
            residual_warnings_enabled: false,
            residual_name_threshold: 2,
        },
        "regions-review",
        &session,
    )
    .expect("job");
    let verification = response.verification.as_ref();
    println!(
        "regions={held} verification_passed={:?} warnings={}",
        verification.map(|v| v.passed),
        verification.map_or(0, |v| v.warnings.len())
    );
    for warning in verification
        .map(|v| v.warnings.as_slice())
        .unwrap_or_default()
    {
        // Codes and the report's own sentences: they never carry content.
        println!(
            "  {} x{}: {}",
            warning.code,
            warning.count,
            warning.message.chars().take(160).collect::<String>()
        );
    }
}
