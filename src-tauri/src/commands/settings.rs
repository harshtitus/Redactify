//! Settings commands (TRD section 8, PRD section 10.2).
//!
//! Settings never contain a password, a key or a document value. The
//! `Settings` type has no field that could hold one.

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::document::Session;
use crate::error::{RedactifyError, Result};
use crate::models::Settings;

/// Settings together with the directories the UI displays.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplicationSettings {
    pub settings: Settings,
    pub config_directory: Option<String>,
}

/// Read the current settings (PRD FR-004).
#[tauri::command]
pub fn get_application_settings(
    _session: State<'_, Session>,
) -> std::result::Result<ApplicationSettings, crate::error::ErrorPayload> {
    // The interface first asks for this after its first render, so the line tells
    // `tools/launch_app.py` that the window is not blank.
    log::info!("frontend ready");
    get_application_settings_impl(&_session).map_err(Into::into)
}

/// Read the current settings (PRD FR-004).
pub fn get_application_settings_impl(_session: &Session) -> Result<ApplicationSettings> {
    Ok(ApplicationSettings {
        settings: crate::storage::load_settings(),
        config_directory: crate::storage::config_dir()
            .ok()
            .map(|path| path.to_string_lossy().to_string()),
    })
}

/// Persist settings (PRD section 10.2).
#[tauri::command]
pub fn update_application_settings(
    settings: Settings,
    _session: State<'_, Session>,
) -> std::result::Result<(), crate::error::ErrorPayload> {
    update_application_settings_impl(settings, &_session).map_err(Into::into)
}

/// Persist settings (PRD section 10.2).
pub fn update_application_settings_impl(mut settings: Settings, _session: &Session) -> Result<()> {
    // D-129: the trust pins change only through the trust commands, so a
    // settings write that does not carry them cannot drop them.
    settings.trusted_preset_hashes = crate::storage::load_settings().trusted_preset_hashes;
    validate_settings(&settings)?;
    crate::storage::save_settings(&settings)
}

/// The most trust pins kept (D-129).
pub const MAX_TRUSTED_PRESETS: usize = 200;

/// Reject a settings value that would weaken a security control.
///
/// Called before persisting, so a crafted IPC payload cannot disable metadata
/// sanitisation or enable a network feature that does not exist.
pub fn validate_settings(settings: &Settings) -> Result<()> {
    // TRD 13.0.1 and 56 (DEV-22, D-111): a bad setting is INVALID_SETTINGS.
    if settings.default_redaction_tag.trim().is_empty() {
        return Err(RedactifyError::InvalidSettings(
            "The default redaction tag must not be empty.".to_string(),
        ));
    }
    crate::engine::replacement::validate_label_prefix(&settings.default_label_prefix)?;
    if settings.schema_version != 1 {
        return Err(RedactifyError::InvalidSettings(
            "Unsupported settings schema version.".to_string(),
        ));
    }
    if !matches!(settings.theme.as_str(), "light" | "dark" | "system") {
        return Err(RedactifyError::InvalidSettings(
            "The theme must be light, dark or system.".to_string(),
        ));
    }
    if settings.trusted_preset_hashes.len() > MAX_TRUSTED_PRESETS
        || !settings.trusted_preset_hashes.iter().all(|pin| {
            pin.len() == 64
                && pin
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        })
    {
        return Err(RedactifyError::InvalidSettings(
            "A trusted preset pin is a lower-case SHA-256 (64 hexadecimal characters), at most 200.".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_tag_is_rejected() {
        let settings = Settings {
            default_redaction_tag: "   ".to_string(),
            ..Default::default()
        };
        assert!(validate_settings(&settings).is_err());
    }

    #[test]
    fn an_invalid_label_prefix_is_rejected() {
        let settings = Settings {
            default_label_prefix: "BAD]".to_string(),
            ..Default::default()
        };
        assert!(validate_settings(&settings).is_err());
    }

    #[test]
    fn a_settings_file_without_a_prefix_uses_the_default() {
        let json = serde_json::to_value(Settings::default()).expect("serialise");
        let mut object = json.as_object().expect("object").clone();
        object.remove("default_label_prefix");
        let settings: Settings = serde_json::from_value(object.into()).expect("deserialise");
        assert_eq!(settings.default_label_prefix, "RDT");
    }

    #[test]
    fn default_settings_are_valid() {
        assert!(validate_settings(&Settings::default()).is_ok());
    }

    /// The validation is ENFORCED on the persist path, not merely available:
    /// the command's doc comment claimed it ran before persisting, but the
    /// old command body called `save_settings` directly, so a crafted IPC
    /// payload could have persisted a weakened control.
    #[test]
    fn an_invalid_setting_is_not_persisted() {
        let session = Session::default();
        let settings = Settings {
            default_redaction_tag: "   ".to_string(),
            ..Default::default()
        };
        assert!(update_application_settings_impl(settings, &session).is_err());
    }
}

#[cfg(test)]
mod dev22_settings_errors {
    //! TRD 1.4 sections 13.0.1 and 56 (DEV-22, D-111).
    use super::*;

    fn code(settings: Settings) -> &'static str {
        validate_settings(&settings).unwrap_err().code()
    }

    #[test]
    fn every_bad_setting_is_invalid_settings() {
        assert_eq!(
            code(Settings {
                default_redaction_tag: " ".to_string(),
                ..Default::default()
            }),
            "INVALID_SETTINGS"
        );
        assert_eq!(
            code(Settings {
                default_label_prefix: "BAD]".to_string(),
                ..Default::default()
            }),
            "INVALID_SETTINGS"
        );
        assert_eq!(
            code(Settings {
                schema_version: 2,
                ..Default::default()
            }),
            "INVALID_SETTINGS"
        );
        assert_eq!(
            code(Settings {
                theme: "neon".to_string(),
                ..Default::default()
            }),
            "INVALID_SETTINGS"
        );
    }

    #[test]
    fn the_three_themes_are_accepted() {
        for theme in ["light", "dark", "system"] {
            assert!(
                validate_settings(&Settings {
                    theme: theme.to_string(),
                    ..Default::default()
                })
                .is_ok(),
                "{theme}"
            );
        }
    }
}
