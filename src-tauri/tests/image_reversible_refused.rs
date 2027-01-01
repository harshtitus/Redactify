//! TRD 43.4: a standalone image cannot be restored, so a reversible job on one is
//! refused and writes neither an output nor a recovery file.

use redactify_lib::models::{MatchType, RedactionMode, RedactionRule, RuleCategory};
use redactify_lib::service::{apply_redactions, set_rules, RedactionRequest, Session};

#[test]
fn a_reversible_image_job_is_refused_and_writes_nothing() {
    let dir = tempfile::tempdir().expect("temp dir");
    for name in ["a.png", "b.jpg"] {
        let input = dir.path().join(name);
        image::RgbImage::from_pixel(40, 20, image::Rgb([255, 255, 255]))
            .save(&input)
            .expect("image");
        let output = dir.path().join(format!("out-{name}"));

        let session = Session::with_folder(std::env::temp_dir());
        set_rules(
            vec![RedactionRule {
                id: "r".to_string(),
                name: "r".to_string(),
                pattern: "secret".to_string(),
                match_type: MatchType::Literal,
                enabled: true,
                category: RuleCategory::Custom,
                ..Default::default()
            }],
            &session,
        )
        .expect("rules");

        let error = apply_redactions(
            RedactionRequest {
                document_id: input.to_string_lossy().to_string(),
                mode: RedactionMode::Reversible,
                replacement_tag: "[RDT]".to_string(),
                output_path: output.to_string_lossy().to_string(),
                password: Some(redactify_lib::crypto::Secret::from(
                    "Correct-Horse-Battery-9".to_string(),
                )),
                format_options: Default::default(),
                replacement_mode: None,
                ocr_enabled: true,
                placeholder_config: None,
                residual_warnings_enabled: false,
                residual_name_threshold: 2,
            },
            "job-image",
            &session,
        )
        .expect_err("refused");

        assert!(error.to_string().contains("cannot be restored"), "{error}");
        assert!(!output.exists());
    }
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("dir").count(),
        2,
        "inputs only"
    );
}
