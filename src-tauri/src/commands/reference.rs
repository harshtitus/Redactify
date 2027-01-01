//! Job-scoped reference lists (TRD 1.4 sections 10.1 and 59.6; DEF-3).
//!
//! A reference list is a file of known values (employees, customers, project
//! names) to redact as literal rules. It is held in the session for the open
//! document only: never written to disk, never logged, and never sent back to
//! the frontend, which receives only a list's name, label and count. Opening or
//! closing a document clears every list.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::document::Session;
use crate::error::{RedactifyError, Result};
use crate::models::{MatchType, RedactionRule, RuleCategory};

/// Limits, as in the Python reference engine (`redactify/reference_lists.py`).
pub const MAX_REFERENCE_VALUES: usize = 100_000;
/// The longest value a reference list may hold, in characters.
pub const MAX_REFERENCE_VALUE_CHARS: usize = 512;
/// A reference file larger than this is refused before it is read.
pub const MAX_REFERENCE_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// One list held in the session.
#[derive(Debug, Clone, Default)]
pub struct ReferenceList {
    pub label: String,
    /// Sorted and de-duplicated, so a rule id built from a position is stable.
    pub values: Vec<String>,
}

impl Drop for ReferenceList {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        for value in &mut self.values {
            value.zeroize();
        }
    }
}

/// What the frontend may know about a list: never its values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceListSummary {
    pub name: String,
    pub label: String,
    pub count: usize,
}

/// A request to load a reference list for the open document (TRD 59.6).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportReferenceListRequest {
    /// A `.txt` (one value per line) or `.csv` (first column) file.
    pub path: String,
    /// The label written into each tag, e.g. `NAME`.
    pub label: String,
}

/// Import a reference list from a file (DEF-3).
#[tauri::command(async)]
pub fn import_reference_list(
    request: ImportReferenceListRequest,
    session: State<'_, Session>,
) -> std::result::Result<ReferenceListSummary, crate::error::ErrorPayload> {
    import_reference_list_impl(&request, &session).map_err(Into::into)
}

/// Remove one list by name.
#[tauri::command]
pub fn clear_reference_list(
    name: String,
    session: State<'_, Session>,
) -> std::result::Result<Vec<ReferenceListSummary>, crate::error::ErrorPayload> {
    clear_reference_list_impl(&name, &session).map_err(Into::into)
}

/// The lists held for the open document.
#[tauri::command]
pub fn list_reference_lists(
    session: State<'_, Session>,
) -> std::result::Result<Vec<ReferenceListSummary>, crate::error::ErrorPayload> {
    list_reference_lists_impl(&session).map_err(Into::into)
}

/// Load a reference list for the open document. It is held in memory only
/// (TRD 59.6).
pub fn import_reference_list_impl(
    request: &ImportReferenceListRequest,
    session: &Session,
) -> Result<ReferenceListSummary> {
    if session
        .document
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .is_none()
    {
        // Job-scoped (TRD 59.6): a list belongs to the open document.
        return Err(RedactifyError::InvalidDocument);
    }
    let file = reference_file(&request.path)?;
    super::within_root(&file, super::session_root(session)?.as_deref())?;
    let label = request.label.trim().to_ascii_uppercase();
    if label.is_empty()
        || label.chars().count() > crate::engine::replacement::MAX_LABEL_LEN
        || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(RedactifyError::InvalidRule(
            "A reference-list label may contain only letters, digits and hyphens, up to 32 characters."
                .to_string(),
        ));
    }

    let size = std::fs::metadata(&file)
        .map_err(|_| RedactifyError::IoError)?
        .len();
    if size > MAX_REFERENCE_FILE_BYTES {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    let text = zeroize::Zeroizing::new(
        std::fs::read_to_string(&file).map_err(|_| RedactifyError::InvalidDocument)?,
    );
    let csv = file
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"));

    let mut values: BTreeSet<String> = BTreeSet::new();
    // F51: a byte-order mark is not part of the first value.
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let raw = if csv {
            first_csv_field(line)
        } else {
            line.to_string()
        };
        let value = raw.trim();
        if value.is_empty() {
            continue;
        }
        if value.chars().count() > MAX_REFERENCE_VALUE_CHARS {
            return Err(RedactifyError::ResourceLimitExceeded);
        }
        // The label is written into the document, so it must not print a value.
        if crate::engine::replacement::label_discloses_pattern(&label, value) {
            return Err(RedactifyError::InvalidRule(
                "The label would print a value from the list. Use a word for the kind of value."
                    .to_string(),
            ));
        }
        values.insert(value.to_string());
        if values.len() > MAX_REFERENCE_VALUES {
            return Err(RedactifyError::ResourceLimitExceeded);
        }
    }
    if values.is_empty() {
        return Err(RedactifyError::InvalidDocument);
    }

    let name = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("reference")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect::<String>();
    let name = if name.is_empty() {
        "reference".to_string()
    } else {
        name
    };
    let count = values.len();
    session
        .reference_lists
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .insert(
            name.clone(),
            ReferenceList {
                label: label.clone(),
                values: values.into_iter().collect(),
            },
        );
    Ok(ReferenceListSummary { name, label, count })
}

/// Drop one reference list and return those that remain.
pub fn clear_reference_list_impl(
    name: &str,
    session: &Session,
) -> Result<Vec<ReferenceListSummary>> {
    session
        .reference_lists
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .remove(name);
    list_reference_lists_impl(session)
}

/// The loaded reference lists: name, label and count, never the values.
pub fn list_reference_lists_impl(session: &Session) -> Result<Vec<ReferenceListSummary>> {
    let lists = session
        .reference_lists
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    Ok(lists
        .iter()
        .map(|(name, list)| ReferenceListSummary {
            name: name.clone(),
            label: list.label.clone(),
            count: list.values.len(),
        })
        .collect())
}

/// Drop every list: called when a document is opened or closed (TRD 59.6).
pub fn clear_all(session: &Session) -> Result<()> {
    session
        .reference_lists
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clear();
    Ok(())
}

/// The session's rules plus one literal rule per reference value. The rule id
/// is the value's position in its list, never computed from the value
/// (as in Python, TRD 73).
pub fn active_rules(session: &Session) -> Result<Vec<RedactionRule>> {
    let mut rules = session
        .rules
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    let lists = session
        .reference_lists
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    for (name, list) in lists.iter() {
        for (position, value) in list.values.iter().enumerate() {
            rules.push(RedactionRule {
                id: format!("reference:{name}:{position:08}"),
                name: format!("Reference value in {name}"),
                pattern: value.clone(),
                match_type: MatchType::Literal,
                case_sensitive: true,
                whole_word: false,
                enabled: true,
                category: RuleCategory::Custom,
                label: Some(list.label.clone()),
                reference_list: Some(name.clone()),
                ..Default::default()
            });
        }
    }
    Ok(rules)
}

/// Every reference value, for the residual-risk warnings (W1) and the
/// source-preview mask (TRD 54.6).
pub fn reference_values(session: &Session) -> Result<Vec<String>> {
    Ok(session
        .reference_lists
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .values()
        .flat_map(|list| list.values.iter().cloned())
        .collect())
}

/// The first field of a CSV line, honouring double quotes.
fn first_csv_field(line: &str) -> String {
    let line = line.trim_start_matches('\u{feff}');
    if let Some(rest) = line.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    out.push('"');
                    chars.next();
                } else {
                    break;
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        line.split(',').next().unwrap_or("").to_string()
    }
}

/// A reference file is a plain existing `.txt` or `.csv` file, with no `..`.
fn reference_file(path: &str) -> Result<PathBuf> {
    let file = PathBuf::from(path);
    if file.components().any(|component| {
        matches!(
            component,
            std::path::Component::ParentDir | std::path::Component::CurDir
        )
    }) {
        return Err(RedactifyError::PathNotPermitted);
    }
    let ext = file
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !file.is_file() || !(ext == "txt" || ext == "csv") {
        return Err(RedactifyError::InvalidDocument);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::document::open_document_impl;

    fn session_with_document(dir: &std::path::Path) -> Session {
        let doc = dir.join("doc.txt");
        std::fs::write(&doc, "Ana met Omar.").unwrap();
        let session = Session::in_temp();
        open_document_impl(&doc.to_string_lossy(), &session).unwrap();
        session
    }

    fn import(
        session: &Session,
        dir: &std::path::Path,
        name: &str,
        body: &str,
        label: &str,
    ) -> Result<ReferenceListSummary> {
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        import_reference_list_impl(
            &ImportReferenceListRequest {
                path: path.to_string_lossy().to_string(),
                label: label.to_string(),
            },
            session,
        )
    }

    /// D-179: with a folder chosen, a list outside it is refused.
    #[test]
    fn a_list_outside_the_chosen_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let session = session_with_document(dir.path());
        *session.allowed_root.lock().unwrap() = Some(dir.path().to_path_buf());
        let result = import(&session, outside.path(), "l.txt", "alpha\n", "NAMES");
        assert!(matches!(result, Err(RedactifyError::PathNotPermitted)));
        assert!(import(&session, dir.path(), "l.txt", "alpha\n", "NAMES").is_ok());
    }

    #[test]
    fn a_txt_list_imports_deduplicated_and_returns_no_values() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_with_document(dir.path());
        let summary = import(
            &session,
            dir.path(),
            "staff.txt",
            "Ana\n\nOmar\nAna\n",
            "name",
        )
        .unwrap();
        assert_eq!(
            summary,
            ReferenceListSummary {
                name: "staff".into(),
                label: "NAME".into(),
                count: 2
            }
        );
        let json = serde_json::to_string(&list_reference_lists_impl(&session).unwrap()).unwrap();
        assert!(!json.contains("Ana") && !json.contains("Omar"), "{json}");
    }

    #[test]
    fn a_csv_list_reads_the_first_column_with_quotes() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_with_document(dir.path());
        import(
            &session,
            dir.path(),
            "c.csv",
            "\"Smith, Ana\",x\nOmar,y\n",
            "NAME",
        )
        .unwrap();
        let rules = active_rules(&session).unwrap();
        let patterns: Vec<&str> = rules.iter().map(|r| r.pattern.as_str()).collect();
        assert_eq!(patterns, ["Omar", "Smith, Ana"]);
        assert_eq!(rules[0].id, "reference:c:00000000");
        assert_eq!(rules[0].label.as_deref(), Some("NAME"));
    }

    /// F51: a byte-order mark must not stick to the first value.
    #[test]
    fn a_byte_order_mark_is_not_part_of_the_first_value() {
        for name in ["b.txt", "b.csv"] {
            let dir = tempfile::tempdir().unwrap();
            let session = session_with_document(dir.path());
            import(&session, dir.path(), name, "\u{FEFF}Ana\nOmar\n", "NAME").unwrap();
            let rules = active_rules(&session).unwrap();
            let patterns: Vec<&str> = rules.iter().map(|r| r.pattern.as_str()).collect();
            assert_eq!(patterns, ["Ana", "Omar"], "{name}");
        }
    }

    #[test]
    fn limits_labels_and_paths_are_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let session = session_with_document(dir.path());
        let long = "x".repeat(MAX_REFERENCE_VALUE_CHARS + 1);
        assert_eq!(
            import(&session, dir.path(), "a.txt", &long, "NAME")
                .unwrap_err()
                .code(),
            "RESOURCE_LIMIT_EXCEEDED"
        );
        assert_eq!(
            import(&session, dir.path(), "b.txt", "Ana", "NA ME")
                .unwrap_err()
                .code(),
            "INVALID_RULE"
        );
        assert_eq!(
            import(&session, dir.path(), "c.txt", "Project\n", "PROJECT")
                .unwrap_err()
                .code(),
            "INVALID_RULE"
        );
        assert_eq!(
            import(&session, dir.path(), "d.json", "Ana", "NAME")
                .unwrap_err()
                .code(),
            "INVALID_DOCUMENT"
        );
    }

    #[test]
    fn a_list_needs_an_open_document_and_is_cleared_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let empty = Session::in_temp();
        assert_eq!(
            import(&empty, dir.path(), "a.txt", "Ana", "NAME")
                .unwrap_err()
                .code(),
            "INVALID_DOCUMENT"
        );
        let session = session_with_document(dir.path());
        import(&session, dir.path(), "a.txt", "Ana", "NAME").unwrap();
        crate::commands::document::close_document_impl(&session).unwrap();
        assert!(list_reference_lists_impl(&session).unwrap().is_empty());
    }
}
