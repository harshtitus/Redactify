//! Review harness for restoring a returned (edited) document, through the
//! COMMAND PATH the GUI's Restore Document dialog uses:
//!
//! 1. `restore_document` (strict). An edited document is refused with
//!    `RECOVERY_HASH_MISMATCH`; anything else is reported as is.
//! 2. `reconcile_document`, then `preview_rehydration` (the review window).
//! 3. `ai_assisted_restore`, approving every eligible category the preview
//!    offers and confirming each Altered row's single candidate, as a user
//!    ticking every box would. Ambiguous rows stay as tags.
//!
//! Prints counts and statuses only, never a restored value.
//!
//!   $env:REDACTIFY_RETURNED="...docx"; $env:REDACTIFY_RCPT="...rcpt"
//!   $env:REDACTIFY_PASSWORD="..."; $env:REDACTIFY_OUT="out_review\restored.docx"
//!   cargo run --example restore_review

use redactify_lib::commands::ai_assisted::{
    ai_assisted_restore_impl, preview_rehydration_impl, reconcile_document_impl, AiRestoreRequest,
    ReconcileRequest,
};
use redactify_lib::commands::document::Session;
use redactify_lib::reconciliation::PlaceholderStatus;
use redactify_lib::restoration::{ConflictDecision, RestorationApproval, RestorationDecision};
use redactify_lib::service::{restore_document, RestoreRequest};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn main() {
    let returned = env("REDACTIFY_RETURNED");
    let rcpt = env("REDACTIFY_RCPT");
    let password = env("REDACTIFY_PASSWORD");
    let output = env("REDACTIFY_OUT");
    // D-179: the repository root is the chosen folder (inputs and out_review/).
    let session = Session::with_folder(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the repository root")
            .to_path_buf(),
    );

    match restore_document(
        RestoreRequest {
            redacted_path: returned.clone(),
            recovery_path: rcpt.clone(),
            password: password.as_str().into(),
            output_path: output.clone(),
        },
        &session,
    ) {
        Ok(response) => {
            println!("strict restore: restored_count={}", response.restored_count);
            return;
        }
        Err(error) => println!("strict restore: refused: {error:?}"),
    }

    let reconcile = ReconcileRequest {
        returned_path: returned.clone(),
        recovery_path: rcpt.clone(),
        password: password.as_str().into(),
    };
    let report = reconcile_document_impl(&reconcile, &session)
        .expect("reconcile_document")
        .report;
    println!(
        "reconcile: status={:?} expected={} exact={} missing={} unknown={} altered={} duplicated={} ambiguous={} unsupported={}",
        report.status,
        report.total_expected_placeholders,
        report.exact_matches,
        report.missing_placeholders,
        report.unknown_placeholders,
        report.altered_placeholders,
        report.duplicated_occurrences,
        report.ambiguous_placeholders,
        report.unsupported_locations
    );
    for result in &report.results {
        println!(
            "  {} {:?} expected={} actual={} review={} candidates={:?}",
            result.placeholder,
            result.status,
            result.expected_occurrences,
            result.actual_occurrences,
            result.requires_user_review,
            result.candidate_matches
        );
    }
    for warning in &report.warnings {
        println!("reconcile warning: {warning}");
    }
    if let Some(diagnostic) = &report.diagnostic {
        println!("reconcile diagnostic: {diagnostic}");
    }

    let preview = preview_rehydration_impl(&reconcile, &session)
        .expect("preview_rehydration")
        .preview;
    let mut approval = RestorationApproval::default();
    for group in &preview.groups {
        println!(
            "preview group: category={} high_risk={} eligible={} placeholders={}",
            group.category,
            group.high_risk,
            group.eligible,
            group.placeholders.len()
        );
        if !group.eligible {
            continue;
        }
        approval.categories.push(group.category.clone());
        if group.high_risk {
            approval.high_risk_categories.push(group.category.clone());
        }
    }

    let restored = ai_assisted_restore_impl(
        &AiRestoreRequest {
            returned_path: returned,
            recovery_path: rcpt,
            password: password.as_str().into(),
            output_path: output,
            // The review window's "confirm" on each Altered row with its one
            // reported candidate (D-68). Ambiguous rows stay unresolved.
            decisions: report
                .results
                .iter()
                .filter(|result| {
                    result.status == PlaceholderStatus::Altered
                        && result.candidate_matches.len() == 1
                })
                .map(|result| RestorationDecision {
                    placeholder: result.placeholder.clone(),
                    candidate: result.candidate_matches.first().cloned(),
                    decision: ConflictDecision::ConfirmAssociation,
                })
                .collect(),
            approval,
        },
        "job-restore-review",
        &session,
    )
    .expect("ai_assisted_restore");
    let r = &restored.report;
    println!(
        "restore: status={:?} verification_passed={} expected={} found={} restored_entities={} restored_occurrences={} unresolved={} unapproved={} ineligible={} missing={} altered={}",
        r.status,
        r.verification_passed,
        r.expected_placeholders,
        r.found_placeholders,
        r.restored_entities,
        r.restored_occurrences,
        r.unresolved_entities,
        r.unapproved_entities,
        r.ineligible_entities,
        r.missing_placeholders,
        r.altered_placeholders
    );
    println!("output={}", restored.output_path);
}
