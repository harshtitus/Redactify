//! Placeholder data models (TRD 1.4 sections 41.1-41.4).
//!
//! `PlaceholderEntity.original_value` is sensitive information. It must stay
//! in the Rust backend and only ever be serialised into the encrypted
//! recovery payload; the frontend receives [`PlaceholderSummary`], which
//! carries counts and categories but never a value.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::models::DocumentLocation;

/// Schema version of the placeholder mapping inside a recovery payload
/// (TRD 1.4 sections 41.3 and 48.4).
pub const MAPPING_VERSION: u32 = 1;

/// One sensitive value and every place it was replaced (TRD 1.4 section 41.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceholderEntity {
    pub entity_id: String,
    pub placeholder: String,
    pub category: String,
    pub original_value: String,
    pub occurrences: Vec<PlaceholderOccurrence>,
}

/// One location where an entity appeared (TRD 1.4 section 41.2).
///
/// The location is format-aware: the pipeline records the adapter's own
/// location for each occurrence, falling back to the segment's location, and
/// never relies on raw character offsets alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceholderOccurrence {
    pub occurrence_id: String,
    pub location: DocumentLocation,
    pub segment_id: String,
    /// Hash of surrounding context, reserved as supporting evidence for a
    /// future matching strategy. `None` today: a context hash derived from
    /// text that can itself contain neighbouring sensitive values risks
    /// exposing them, so it is only computed when a consumer can prove it
    /// safe (TRD 1.4 section 41.2).
    #[serde(default)]
    pub original_context_hash: Option<String>,
    /// The exact text this occurrence replaced (TRD 1.4 section 41.2).
    ///
    /// An entity groups occurrences by their normalised value, so one
    /// entity can cover `Proposal` and `proposal`; restoring each occurrence
    /// from the entity's single `original_value` would change the case of the
    /// second. Each occurrence therefore carries its own text, and restoration
    /// uses it. Sensitive: it lives only inside the encrypted payload, like
    /// `original_value`. `None` in a container written before this field
    /// existed, where every occurrence of an entity had identical text.
    #[serde(default)]
    pub original_text: Option<String>,
}

/// TRD 53 (DEV-3): each occurrence holds its own copy of the value.
impl Drop for PlaceholderOccurrence {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.original_text.zeroize();
    }
}

/// The complete placeholder-to-entity mapping for one document
/// (TRD 1.4 section 41.3). Serialised only inside the encrypted payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceholderMapping {
    pub mapping_id: String,
    pub document_id: String,
    pub entities: Vec<PlaceholderEntity>,
    pub mapping_version: u32,
}

/// The frontend-safe representation of an entity (TRD 1.4 section 41.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceholderSummary {
    pub placeholder: String,
    pub category: String,
    pub occurrence_count: usize,
}

/// Configuration of the placeholder identifier format (TRD 1.4 section 40.2).
///
/// The default reproduces the recommended format: `RDT-PERSON-0001`. The
/// configuration contains no sensitive values, so it may travel over IPC and
/// be stored in ordinary settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaceholderConfig {
    /// The identifier prefix, such as `RDT`.
    pub prefix: String,
    /// The single-character separator between segments, such as `-`.
    pub separator: String,
    /// Zero-padded width of the sequence number.
    pub sequence_width: usize,
    /// Category labels, keyed by rule category name (lowercase) or the
    /// special key `default` for rules with no usable category.
    pub categories: HashMap<String, String>,
    /// Grouping policy: how identical text is assigned to entities.
    /// - `per_rule_value`: same normalised value = one entity, across rules
    ///   (default).
    /// - `per_occurrence`: each occurrence gets its own entity.
    /// - `per_rule`: same rule = one entity regardless of text.
    pub grouping_policy: String,
}

impl Default for PlaceholderConfig {
    fn default() -> Self {
        let categories: HashMap<String, String> = [
            ("person", "PERSON"),
            ("organisation", "ORG"),
            ("address", "ADDRESS"),
            ("contact", "EMAIL"),
            ("financial", "CURRENCY"),
            ("credential", "BANK"),
            ("pii", "ENTITY"),
            ("custom", "ENTITY"),
            ("default", "ENTITY"),
        ]
        .into_iter()
        .map(|(key, label)| (key.to_string(), label.to_string()))
        .collect();
        Self {
            prefix: "RDT".to_string(),
            separator: "-".to_string(),
            // TRD 1.4 section 41.3: the recommended default width is 4.
            sequence_width: 4,
            categories,
            grouping_policy: "per_rule_value".to_string(),
        }
    }
}

/// TRD 53 (DEV-3): wipe the original value when this is dropped. The
/// allocator may still hold an earlier copy, so this narrows retention; it
/// does not promise erasure (53).
impl Drop for PlaceholderEntity {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.original_value.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TRD 1.4 section 40.2: the default configuration reproduces the
    /// recommended format.
    #[test]
    fn the_default_configuration_matches_the_recommended_format() {
        let config = PlaceholderConfig::default();
        assert_eq!(config.prefix, "RDT");
        assert_eq!(config.separator, "-");
        assert_eq!(config.sequence_width, 4);
        assert_eq!(
            config.categories.get("default").map(String::as_str),
            Some("ENTITY")
        );
    }

    /// A summary never carries the original value: the struct has nowhere to
    /// put one, which is the requirement stated in TRD 1.4 section 41.4.
    #[test]
    fn a_summary_carries_only_counts_and_categories() {
        let summary = PlaceholderSummary {
            placeholder: "RDT-PERSON-0001".to_string(),
            category: "PERSON".to_string(),
            occurrence_count: 2,
        };
        let json = serde_json::to_string(&summary).unwrap();
        assert_eq!(
            json,
            r#"{"placeholder":"RDT-PERSON-0001","category":"PERSON","occurrence_count":2}"#
        );
    }
}
