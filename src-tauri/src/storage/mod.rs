//! Configuration and temporary-file management (TRD section 55).
//!
//! Settings live in the OS application configuration directory and never
//! contain a password, a key or a document value (PRD section 10.5).
//! Temporary files are created in an application-controlled directory with
//! unpredictable names and are removed when they are dropped.

use std::path::PathBuf;

use crate::error::{RedactifyError, Result};
use crate::models::{RedactionRule, Settings};

/// Directory name under the OS configuration root.
const APP_DIR: &str = "Redactify";

/// The application configuration directory.
///
/// `REDACTIFY_CONFIG_DIR` overrides it, which is how the tests keep preset
/// reads and writes out of the developer's real configuration. An empty value
/// is ignored.
pub fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("REDACTIFY_CONFIG_DIR").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let base = dirs_config_dir().ok_or(RedactifyError::IoError)?;
    Ok(base.join(APP_DIR))
}

/// The OS configuration root, resolved without a network lookup.
fn dirs_config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
}

/// Load settings, falling back to defaults when no file exists.
pub fn load_settings() -> Settings {
    let Ok(directory) = config_dir() else {
        return Settings::default();
    };
    let path = directory.join("settings.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Settings::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Persist settings.
///
/// The caller is responsible for not putting a password in `settings`; the
/// `Settings` type has no field that could hold one.
pub fn save_settings(settings: &Settings) -> Result<()> {
    let directory = config_dir()?;
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("settings.json");
    let text = serde_json::to_string_pretty(settings).map_err(|_| RedactifyError::IoError)?;
    std::fs::write(path, text)?;
    Ok(())
}

/// User-defined presets, keyed by name.
///
/// A missing or unreadable file yields an empty map rather than an error: a
/// user with no custom presets is the normal case, and a corrupt file must not
/// stop the application from starting.
pub fn load_custom_presets() -> std::collections::HashMap<String, Vec<RedactionRule>> {
    let Ok(directory) = config_dir() else {
        return std::collections::HashMap::new();
    };
    let path = directory.join("custom-presets.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return std::collections::HashMap::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Persist user-defined presets.
///
/// Only rules are stored. A preset holds no document value, no password and no
/// key, so the file is plain JSON like the settings file.
pub fn save_custom_presets(
    presets: &std::collections::HashMap<String, Vec<RedactionRule>>,
) -> Result<()> {
    let directory = config_dir()?;
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("custom-presets.json");
    let text = serde_json::to_string_pretty(presets).map_err(|_| RedactifyError::IoError)?;
    std::fs::write(path, text)?;
    Ok(())
}

/// An application-controlled temporary directory with an unpredictable name
/// (TRD 65, DEV-6), removed with everything in it on drop. Used for a
/// job's staged output, whose final name the adapter must choose.
pub struct SecureTempDir {
    inner: tempfile::TempDir,
}

impl SecureTempDir {
    /// A new, uniquely named temporary directory, removed when dropped (TRD 65).
    pub fn new() -> Result<Self> {
        let inner = tempfile::Builder::new()
            .prefix("redactify-")
            .tempdir()
            .map_err(|_| RedactifyError::IoError)?;
        Ok(Self { inner })
    }

    /// The directory's path.
    pub fn path(&self) -> &std::path::Path {
        self.inner.path()
    }
}

/// An application-controlled temporary file that removes itself on drop.
pub struct SecureTempFile {
    /// The containing directory is kept alive for as long as the file exists;
    /// dropping it first would delete the file before the caller could use it.
    _directory: tempfile::TempDir,
    inner: tempfile::NamedTempFile,
}

impl SecureTempFile {
    /// Create a temporary file with an unpredictable name.
    pub fn new(suffix: &str) -> Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("redactify-")
            .tempdir()
            .map_err(|_| RedactifyError::IoError)?;

        let inner = tempfile::Builder::new()
            .prefix("work-")
            .suffix(suffix)
            .tempfile_in(directory.path())
            .map_err(|_| RedactifyError::IoError)?;

        Ok(Self {
            _directory: directory,
            inner,
        })
    }

    /// The path of the temporary file.
    pub fn path(&self) -> &std::path::Path {
        self.inner.path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let settings = Settings::default();
        let json = serde_json::to_string(&settings).unwrap();
        let parsed: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.default_redaction_tag, "[RDT]");
        assert_eq!(parsed.schema_version, 1);
    }

    #[test]
    fn settings_has_no_secret_fields() {
        // Checked over field NAMES, recursively, so `api_key` or
        // `session_token` is caught while a value that merely mentions one of
        // these words is not.
        //
        // `json_keys` is the one name that legitimately contains a forbidden
        // word: it is a boolean saying whether JSON property names are
        // searched. It is allowed by exact name rather than by dropping "key"
        // from the list, which would stop the guard catching a real key field.
        const ALLOWED: &[&str] = &["json_keys"];

        fn check(value: &serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    for (name, child) in map {
                        if !ALLOWED.contains(&name.as_str()) {
                            let lowered = name.to_lowercase();
                            for forbidden in ["password", "secret", "key", "token", "salt", "nonce"]
                            {
                                assert!(
                                    !lowered.contains(forbidden),
                                    "settings must not contain a {forbidden} field, found `{name}`"
                                );
                            }
                        }
                        check(child);
                    }
                }
                serde_json::Value::Array(items) => {
                    for item in items {
                        check(item);
                    }
                }
                _ => {}
            }
        }

        let value: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&Settings::default()).unwrap()).unwrap();
        check(&value);
    }

    #[test]
    fn temp_file_is_removed_on_drop() {
        let path = {
            let temp = SecureTempFile::new(".tmp").unwrap();
            let path = temp.path().to_path_buf();
            assert!(path.exists());
            path
        };
        assert!(!path.exists(), "temporary file should be removed on drop");
    }
}
