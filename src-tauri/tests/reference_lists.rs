//! TRD 1.4 sections 10.1 and 59.6 (DEF-3): a reference list is
//! redacted by a job as literal rules carrying the list's label. Command path,
//! synthetic data only.

use redactify_lib::commands::document::Session;
use redactify_lib::commands::reference::{import_reference_list_impl, ImportReferenceListRequest};
use redactify_lib::engine::replacement::ReplacementMode;
use redactify_lib::models::RedactionMode;
use redactify_lib::service::{apply_redactions, open_document, RedactionRequest};

#[test]
fn a_job_redacts_the_values_of_an_imported_list_with_its_label() {
    let directory = tempfile::tempdir().expect("temp");
    let root = directory.path();
    let input = root.join("minutes.txt");
    std::fs::write(&input, "Ana Lima met Omar Haddad; Ana Lima took notes.\n").expect("input");
    let list = root.join("staff.txt");
    std::fs::write(&list, "Ana Lima\nOmar Haddad\n").expect("list");

    let session = Session::with_folder(std::env::temp_dir());
    *session.allowed_root.lock().expect("root") = Some(root.to_path_buf());
    open_document(input.to_str().expect("utf-8"), &session).expect("open");
    import_reference_list_impl(
        &ImportReferenceListRequest {
            path: list.to_string_lossy().to_string(),
            label: "NAME".to_string(),
        },
        &session,
    )
    .expect("import");

    // No ordinary rule: the reference list alone is enough to run a job.
    let output = root.join("out.txt");
    let response = apply_redactions(
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: RedactionMode::Irreversible,
            replacement_tag: "[RDT]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: None,
            format_options: Default::default(),
            replacement_mode: Some(ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            }),
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        },
        "job-def3",
        &session,
    )
    .expect("the job runs");

    assert_eq!(response.match_count, 3);
    assert!(response.verification.expect("a report").passed);
    let text = std::fs::read_to_string(&output).expect("output");
    assert_eq!(
        text,
        "[RDT-NAME-0001] met [RDT-NAME-0002]; [RDT-NAME-0001] took notes.\n"
    );
}
