//! JSON adapter (TRD section 25).
//!
//! JSON is parsed into a structured representation. String values are always
//! searchable; property names are searchable only when asked for, because a
//! key is often a schema name rather than a secret (TRD section 25 lists
//! "redact values only" and "redact property names" as separate options).
//!
//! The output is re-serialised with `serde_json`, so it is always valid.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter};
use crate::models::DocumentLocation;

/// What a JSON search covers.
///
/// Off by default. A key such as `email` describes the data rather than
/// being part of it, and renaming it changes the document's schema, which a
/// consumer of the file will not expect.
#[derive(Debug, Clone, Copy, Default)]
pub struct JsonOptions {
    /// Search property names as well as string values.
    pub redact_keys: bool,
}

/// Adapter for `.json` files.
pub struct JsonAdapter {
    path: PathBuf,
    value: Value,
    trailing_newline: bool,
    options: JsonOptions,
}

impl JsonAdapter {
    /// Build an adapter for `path`, searching string values only.
    pub fn new(path: &Path) -> Result<Self> {
        Self::with_options(path, JsonOptions::default())
    }

    /// Build an adapter that searches what `options` names.
    pub fn with_options(path: &Path, options: JsonOptions) -> Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            value: Value::Null,
            trailing_newline: true,
            options,
        })
    }

    fn walk(&self, value: &Value, path: &str, segments: &mut Vec<ContentSegment>) {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    if self.options.redact_keys {
                        segments.push(ContentSegment {
                            segment_id: format!("k:{path}.{key}"),
                            content: key.clone(),
                            location: DocumentLocation::TextOffset { start: 0, end: 0 },
                            segment_type: "json_key".to_string(),
                        });
                    }
                    self.walk(child, &format!("{path}.{key}"), segments);
                }
            }
            Value::Array(items) => {
                for (index, child) in items.iter().enumerate() {
                    self.walk(child, &format!("{path}[{index}]"), segments);
                }
            }
            Value::String(text) => segments.push(ContentSegment {
                segment_id: format!("v:{path}"),
                content: text.clone(),
                location: DocumentLocation::TextOffset { start: 0, end: 0 },
                segment_type: "json_value".to_string(),
            }),
            _ => {}
        }
    }
}

impl DocumentAdapter for JsonAdapter {
    fn format_name(&self) -> &'static str {
        "json"
    }

    fn open(&mut self) -> Result<()> {
        let text = std::fs::read_to_string(&self.path)?;
        self.trailing_newline = text.ends_with('\n');
        self.value = serde_json::from_str(&text).map_err(|_| RedactifyError::CorruptedDocument)?;
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        let mut segments = Vec::new();
        self.walk(&self.value, "$", &mut segments);
        segments
    }

    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        let (kind, path) = segment_id
            .split_once(':')
            .ok_or(RedactifyError::InvalidDocument)?;

        if kind == "k" {
            // Renaming a key requires rebuilding the object, because serde_json
            // has no key-mutation API.
            let (parent_path, key) = path
                .rsplit_once('.')
                .ok_or(RedactifyError::InvalidDocument)?;
            let parent = Self::lookup_mut(&mut self.value, parent_path)
                .ok_or(RedactifyError::InvalidDocument)?;
            if let Value::Object(map) = parent {
                let value = map.remove(key).ok_or(RedactifyError::InvalidDocument)?;
                map.insert(new_content.to_string(), value);
                return Ok(());
            }
            return Err(RedactifyError::InvalidDocument);
        }

        let target =
            Self::lookup_mut(&mut self.value, path).ok_or(RedactifyError::InvalidDocument)?;
        *target = Value::String(new_content.to_string());
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        Ok(())
    }

    /// No metadata fields exist outside the document itself, so enumerating
    /// zero is complete (TRD section 57, input (2)).
    fn metadata_inspectable(&self) -> bool {
        true
    }

    /// JSON is not a container format, so there are no decoded objects to
    /// scan.
    fn raw_content_inspectable(&self) -> bool {
        true
    }

    fn save(&self, destination: &Path) -> Result<()> {
        super::ensure_parent_dir(destination)?;
        let mut text =
            serde_json::to_string_pretty(&self.value).map_err(|_| RedactifyError::IoError)?;
        if self.trailing_newline {
            text.push('\n');
        }
        std::fs::write(destination, text)?;
        Ok(())
    }
}

impl JsonAdapter {
    /// Resolve a dotted/bracketed path to a mutable value.
    fn lookup_mut<'a>(value: &'a mut Value, path: &str) -> Option<&'a mut Value> {
        let mut current = value;
        let mut remainder = path.strip_prefix('$').unwrap_or(path);
        remainder = remainder.strip_prefix('.').unwrap_or(remainder);

        if remainder.is_empty() {
            return Some(current);
        }

        for part in remainder.split('.') {
            if part.is_empty() {
                continue;
            }
            if let Some((name, index)) = part.split_once('[') {
                let index: usize = index.trim_end_matches(']').parse().ok()?;
                current = current.get_mut(name)?.get_mut(index)?;
            } else {
                current = current.get_mut(part)?;
            }
        }
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_stays_valid_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        std::fs::write(&path, r#"{"user":{"ssn":"123-45-6789"},"public":"ok"}"#).unwrap();

        let mut adapter = JsonAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        adapter.replace_segment("v:$.user.ssn", "REDACTED").unwrap();

        let out = dir.path().join("b.json");
        adapter.save(&out).unwrap();

        let parsed: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(parsed["user"]["ssn"], "REDACTED");
        assert_eq!(parsed["public"], "ok");
    }

    #[test]
    fn invalid_json_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        std::fs::write(&path, r#"{"unterminated": [1, 2, "#).unwrap();
        let mut adapter = JsonAdapter::new(&path).unwrap();
        assert!(adapter.open().is_err());
    }

    /// Build an adapter over `text` with the given options.
    fn adapter(text: &str, options: JsonOptions) -> JsonAdapter {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        std::fs::write(&path, text).unwrap();
        let mut adapter = JsonAdapter::with_options(&path, options).unwrap();
        adapter.open().unwrap();
        adapter
    }

    /// The segment types present in a document.
    fn types(text: &str, options: JsonOptions) -> Vec<String> {
        adapter(text, options)
            .segments()
            .into_iter()
            .map(|segment| segment.segment_type)
            .collect()
    }

    #[test]
    fn string_values_are_always_searchable() {
        let text = r#"{"ssn":"123-45-6789"}"#;
        let found = types(text, JsonOptions::default());

        assert!(found.contains(&"json_value".to_string()));
    }

    #[test]
    fn property_names_are_not_searchable_by_default() {
        // A key names the data rather than being part of it, so it is left
        // alone unless the caller asks for it.
        let text = r#"{"email":"a@b.invalid"}"#;
        let found = types(text, JsonOptions::default());

        assert!(
            !found.contains(&"json_key".to_string()),
            "a key must not be searched by default"
        );
    }

    #[test]
    fn property_names_are_searchable_when_asked() {
        let text = r#"{"email":"a@b.invalid"}"#;
        let options = JsonOptions { redact_keys: true };
        let found = types(text, options);

        assert!(found.contains(&"json_key".to_string()));
    }

    #[test]
    fn nested_objects_and_arrays_are_walked() {
        let text = r#"{"a":{"b":[{"c":"deep-value"}]}}"#;
        let content: Vec<String> = adapter(text, JsonOptions::default())
            .segments()
            .into_iter()
            .map(|segment| segment.content)
            .collect();

        assert!(
            content.iter().any(|value| value == "deep-value"),
            "a value nested in an array inside an object must be found"
        );
    }

    #[test]
    fn non_string_scalars_are_left_alone() {
        // A number or a boolean is not text a rule can sensibly match, and
        // rewriting one would change its type.
        let text = r#"{"count":42,"ok":true,"nothing":null}"#;
        assert!(adapter(text, JsonOptions::default()).segments().is_empty());
    }

    #[test]
    fn renaming_a_key_keeps_the_document_valid() {
        let text = r#"{"email":"a@b.invalid","other":"x"}"#;
        let options = JsonOptions { redact_keys: true };
        let mut adapter = adapter(text, options);

        let key = adapter
            .segments()
            .into_iter()
            .find(|segment| segment.segment_type == "json_key")
            .expect("a key segment");

        adapter
            .replace_segment(&key.segment_id, "REDACTED")
            .unwrap();

        let out = serde_json::to_string(&adapter.value).unwrap();
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert!(parsed.get("REDACTED").is_some());
        assert!(parsed.get("other").is_some());
    }
}
