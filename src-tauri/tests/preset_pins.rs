//! TRD 1.4 section 59.6 (DEF-17 option A): SHA-256 pins for preset
//! files. One test in its own binary, because it points the process at a
//! temporary configuration directory. Synthetic files only.

use redactify_lib::commands::document::Session;
use redactify_lib::commands::rules::{
    inspect_preset_file_impl, trust_preset_file_impl, untrust_preset_hash_impl,
};
use redactify_lib::commands::settings::{update_application_settings_impl, validate_settings};
use redactify_lib::models::Settings;

#[test]
fn a_pinned_file_is_trusted_until_it_changes_or_is_unpinned() {
    let config = tempfile::tempdir().expect("config");
    std::env::set_var("REDACTIFY_CONFIG_DIR", config.path());
    let files = tempfile::tempdir().expect("files");
    let pack = files.path().join("pack.json");
    std::fs::write(&pack, r#"{"schema":1,"name":"Pack","rules":[]}"#).expect("pack");
    let path = pack.to_str().unwrap();

    let session = Session::with_folder(std::env::temp_dir());
    let first = inspect_preset_file_impl(path, &session).expect("inspect");
    assert_eq!(first.sha256.len(), 64);
    assert!(!first.trusted, "nothing is trusted by default");

    assert!(
        trust_preset_file_impl(path, &session)
            .expect("trust")
            .trusted
    );
    assert!(inspect_preset_file_impl(path, &session).unwrap().trusted);

    // A settings write that does not carry the pins cannot drop them.
    update_application_settings_impl(
        Settings::default(),
        &Session::with_folder(std::env::temp_dir()),
    )
    .expect("settings");
    assert!(
        inspect_preset_file_impl(path, &session).unwrap().trusted,
        "the pin survives a settings write"
    );

    // One changed byte is a different file.
    std::fs::write(&pack, r#"{"schema":1,"name":"Pack!","rules":[]}"#).expect("edit");
    assert!(!inspect_preset_file_impl(path, &session).unwrap().trusted);

    untrust_preset_hash_impl(&first.sha256).expect("untrust");
    std::fs::write(&pack, r#"{"schema":1,"name":"Pack","rules":[]}"#).expect("restore");
    assert!(
        !inspect_preset_file_impl(path, &session).unwrap().trusted,
        "unpinned"
    );

    // Malformed pins are refused.
    let bad = Settings {
        trusted_preset_hashes: vec!["ABC".to_string()],
        ..Default::default()
    };
    assert_eq!(
        validate_settings(&bad).unwrap_err().code(),
        "INVALID_SETTINGS"
    );

    std::env::remove_var("REDACTIFY_CONFIG_DIR");
}
