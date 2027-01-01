//! JSON adapter (TRD section 27).
//!
//! JSON is parsed into a structured representation. String values are always
//! searchable; property names are searchable only when asked for, because a
//! key is often a schema name rather than a secret (TRD section 27 lists
//! "redact values only" and "redact property names" as separate options).
//!
//! The output is re-serialised with `serde_json`, so it is always valid.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter, UnsupportedContent};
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
    /// F60: integers too large for 64 bits, which are read rounded.
    lossy_numbers: usize,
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
            lossy_numbers: 0,
        })
    }

    /// Collect the searchable strings under `value`, whose JSON Pointer
    /// (RFC 6901) is `pointer`.
    ///
    /// A pointer escapes `/` and `~` in a key, so every value has exactly one
    /// id, whatever its keys contain; the old dotted path confused a key with
    /// a dot in it for a nested key (audit 2026-12-22, fault 5). A key's own
    /// segment comes after the segments inside it, so its values are rewritten
    /// before the key is renamed.
    fn walk(&self, value: &Value, pointer: &str, segments: &mut Vec<ContentSegment>) {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    let child_pointer = format!("{pointer}/{}", escape(key));
                    self.walk(child, &child_pointer, segments);
                    if self.options.redact_keys {
                        segments.push(ContentSegment {
                            segment_id: format!("k:{child_pointer}"),
                            content: key.clone(),
                            location: DocumentLocation::TextOffset { start: 0, end: 0 },
                            segment_type: "json_key".to_string(),
                        });
                    }
                }
            }
            Value::Array(items) => {
                for (index, child) in items.iter().enumerate() {
                    self.walk(child, &format!("{pointer}/{index}"), segments);
                }
            }
            Value::String(text) => segments.push(ContentSegment {
                segment_id: format!("v:{pointer}"),
                content: text.clone(),
                location: DocumentLocation::TextOffset { start: 0, end: 0 },
                segment_type: "json_value".to_string(),
            }),
            // A number can hold a card or an account number (audit 2026-12-22,
            // fault 6, D-175). `n:` lets a restore put it back
            // as a number.
            Value::Number(number) => segments.push(ContentSegment {
                segment_id: format!("n:{pointer}"),
                content: number.to_string(),
                location: DocumentLocation::TextOffset { start: 0, end: 0 },
                segment_type: "json_number".to_string(),
            }),
            _ => {}
        }
    }

    /// The value a segment path names: a JSON Pointer, or the dotted `$` path
    /// that recovery files written before 2026-12-22 hold.
    fn target(&mut self, path: &str) -> Option<&mut Value> {
        if path.starts_with('$') {
            Self::lookup_mut(&mut self.value, path)
        } else {
            self.value.pointer_mut(path)
        }
    }
}

/// How many integer literals in `text`, outside strings, do not fit in 64
/// bits.
fn lossy_integers(text: &str) -> usize {
    let bytes = text.as_bytes();
    let (mut index, mut count) = (0, 0);
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                index += 1;
                while index < bytes.len() && bytes[index] != b'"' {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                index += 1;
            }
            b'-' | b'0'..=b'9' => {
                let end = bytes[index..]
                    .iter()
                    .position(|b| !matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                    .map_or(bytes.len(), |offset| index + offset);
                let token = &text[index..end];
                let integer = !token.contains(['.', 'e', 'E']);
                if integer && token.parse::<i64>().is_err() && token.parse::<u64>().is_err() {
                    count += 1;
                }
                index = end;
            }
            _ => index += 1,
        }
    }
    count
}

/// Escape one key for a JSON Pointer (RFC 6901 section 3).
fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// Undo [`escape`].
fn unescape(token: &str) -> String {
    token.replace("~1", "/").replace("~0", "~")
}

impl DocumentAdapter for JsonAdapter {
    fn format_name(&self) -> &'static str {
        "json"
    }

    fn open(&mut self) -> Result<()> {
        let text = std::fs::read_to_string(&self.path)?;
        self.trailing_newline = text.ends_with('\n');
        self.value = serde_json::from_str(&text).map_err(|_| RedactifyError::CorruptedDocument)?;
        self.lossy_numbers = lossy_integers(&text);
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        let mut segments = Vec::new();
        self.walk(&self.value, "", &mut segments);
        segments
    }

    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        let (kind, path) = segment_id
            .split_once(':')
            .ok_or(RedactifyError::InvalidDocument)?;

        if kind == "k" {
            // Renaming a key requires rebuilding the object, because serde_json
            // has no key-mutation API.
            let (parent_path, key) = if path.starts_with('$') {
                let (parent, key) = path
                    .rsplit_once('.')
                    .ok_or(RedactifyError::InvalidDocument)?;
                (parent.to_string(), key.to_string())
            } else {
                let (parent, key) = path
                    .rsplit_once('/')
                    .ok_or(RedactifyError::InvalidDocument)?;
                (parent.to_string(), unescape(key))
            };
            let Some(Value::Object(map)) = self.target(&parent_path) else {
                return Err(RedactifyError::InvalidDocument);
            };
            let value = map.remove(&key).ok_or(RedactifyError::InvalidDocument)?;
            // Two keys given the same tag must not merge: the second would
            // silently replace the first one's value.
            let mut name = new_content.to_string();
            let mut copy = 2;
            while map.contains_key(&name) {
                name = format!("{new_content} ({copy})");
                copy += 1;
            }
            map.insert(name, value);
            return Ok(());
        }

        let target = self.target(path).ok_or(RedactifyError::InvalidDocument)?;
        *target = match serde_json::from_str::<serde_json::Number>(new_content) {
            Ok(number) if kind == "n" => Value::Number(number),
            _ => Value::String(new_content.to_string()),
        };
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        Ok(())
    }

    fn unsupported_content(&self) -> Vec<UnsupportedContent> {
        if self.lossy_numbers == 0 {
            return Vec::new();
        }
        vec![UnsupportedContent::new(
            self.lossy_numbers,
            "integers too large for 64 bits are read rounded, so no rule can match their digits",
        )]
    }

    /// No metadata fields exist outside the document itself, so enumerating
    /// zero is complete (TRD section 69, input (2)).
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
    /// Resolve a dotted/bracketed `$` path, as recovery files written before
    /// 2026-12-22 record it, to a mutable value.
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

    /// F60: an integer too large for 64 bits is read rounded, so no rule sees
    /// its digits; it is reported, and one inside a string is not.
    #[test]
    fn an_integer_too_large_to_read_exactly_is_reported() {
        let big = adapter(
            r#"{"card": 123456789012345678901234, "s": "99999999999999999999999"}"#,
            JsonOptions::default(),
        );
        assert_eq!(big.unsupported_content().len(), 1);
        let fine = adapter(
            r#"{"n": 18446744073709551615, "f": 1.5e300}"#,
            JsonOptions::default(),
        );
        assert!(fine.unsupported_content().is_empty());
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
    fn booleans_and_nulls_are_left_alone() {
        // A boolean or null holds no text a rule can match.
        let text = r#"{"ok":true,"nothing":null}"#;
        assert!(adapter(text, JsonOptions::default()).segments().is_empty());
    }

    /// Audit 2026-12-22, fault 6: a card number stored as a JSON number was
    /// never searched.
    #[test]
    fn numbers_are_searched_become_text_tags_and_restore_as_numbers() {
        let mut json = adapter(
            r#"{"card":4111111111111111,"count":42}"#,
            JsonOptions::default(),
        );
        let segments = json.segments();
        assert!(segments
            .iter()
            .any(|s| s.segment_type == "json_number" && s.content == "4111111111111111"));

        let value = redact_all(&mut json, "4111111111111111", "[CARD_1]");
        assert_eq!(value["card"], Value::String("[CARD_1]".into()));
        assert_eq!(value["count"], 42);

        json.restore_segment("n:/card", "4111111111111111", &[])
            .unwrap();
        assert_eq!(json.value["card"], 4111111111111111u64);
    }

    /// Replace every segment whose content contains `secret` with `tag`, in
    /// segment order, the way the pipeline does.
    fn redact_all(adapter: &mut JsonAdapter, secret: &str, tag: &str) -> Value {
        for segment in adapter.segments() {
            if segment.content.contains(secret) {
                let new = segment.content.replace(secret, tag);
                adapter.replace_segment(&segment.segment_id, &new).unwrap();
            }
        }
        adapter.value.clone()
    }

    /// Audit 2026-12-22, fault 5: a match in a top-level or nested array, or
    /// under a key with a dot, was refused or written to the wrong key.
    #[test]
    fn every_value_is_found_and_rewritten_in_place_whatever_its_path() {
        let cases = [
            (r#"["s@x.io"]"#, r#"["[R]"]"#),
            (r#"[["s@x.io"]]"#, r#"[["[R]"]]"#),
            (r#"{"a.b":"s@x.io"}"#, r#"{"a.b":"[R]"}"#),
            (r#"{"a/b~c":["s@x.io"]}"#, r#"{"a/b~c":["[R]"]}"#),
            (
                r#"{"a":{"b":"keep"},"a.b":"s@x.io"}"#,
                r#"{"a":{"b":"keep"},"a.b":"[R]"}"#,
            ),
        ];
        for (input, expected) in cases {
            let mut adapter = adapter(input, JsonOptions::default());
            let out = redact_all(&mut adapter, "s@x.io", "[R]");
            assert_eq!(
                out,
                serde_json::from_str::<Value>(expected).unwrap(),
                "{input}"
            );
        }
    }

    /// With property names searched, a matched key holding a matched value is
    /// rewritten in both, and two keys given the same tag keep both values.
    #[test]
    fn matched_keys_keep_their_values_and_never_merge() {
        let options = JsonOptions { redact_keys: true };
        let mut adapter = adapter(r#"{"s@x.io":"s@x.io","t s@x.io":"keep"}"#, options);
        for segment in adapter.segments() {
            if segment.content.contains("s@x.io") {
                adapter.replace_segment(&segment.segment_id, "[R]").unwrap();
            }
        }
        let map = adapter.value.as_object().unwrap();
        assert_eq!(map.len(), 2, "{map:?}");
        let values: Vec<&Value> = map.values().collect();
        assert!(values.contains(&&Value::String("[R]".into())));
        assert!(values.contains(&&Value::String("keep".into())));
    }

    /// A recovery file written before pointers were used still names its value.
    #[test]
    fn a_dotted_path_from_an_older_recovery_file_still_resolves() {
        let mut adapter = adapter(r#"{"a":{"b":["x"]}}"#, JsonOptions::default());
        adapter.replace_segment("v:$.a.b[0]", "y").unwrap();
        assert_eq!(adapter.value, serde_json::json!({"a":{"b":["y"]}}));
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
