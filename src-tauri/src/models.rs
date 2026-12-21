//! Domain models shared across the crate (TRD sections 12-17, 21, 70).
//!
//! Field names match the TypeScript types in `src/types/` and the JSON schema
//! documented in `docs/RECOVERY_FORMAT.md`.

use serde::{Deserialize, Serialize};

/// How a rule matches (TRD section 14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MatchType {
    #[default]
    Literal,
    Phrase,
    Regex,
    Preset,
}

/// What a rule is for (TRD section 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RuleCategory {
    #[default]
    Custom,
    Pii,
    Financial,
    Contact,
    Credential,
    Organisation,
    Legal,
    /// Project names and codes (TRD 1.4 sections 15 and 59.5; DEF-1).
    Project,
}

/// Reversible or irreversible redaction (TRD 1.4 section 38.2).
///
/// A reversible job always writes a rehydration-capable container when the
/// replacement mode allows it (labelled). Fixed and blank reversible jobs
/// restore strictly only and the interface states this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RedactionMode {
    Reversible,
    /// Irreversible is the safe default: a user who does not opt into
    /// recovery cannot be surprised by an original value being retained.
    #[default]
    Irreversible,
}

/// A single redaction rule (TRD section 13).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RedactionRule {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub pattern: String,
    #[serde(default)]
    pub match_type: MatchType,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub whole_word: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub replacement: Option<String>,
    #[serde(default)]
    pub category: RuleCategory,
    #[serde(default)]
    pub priority: u32,
    #[serde(default)]
    pub confidence: Option<f32>,
    /// A short generic noun naming the kind of value this rule matches.
    ///
    /// Used when the job's replacement mode is `Labelled`. `None` or an empty
    /// value means the rule has no label, and the job's fixed tag is written
    /// instead. Optional so a rule saved by an earlier version deserialises
    /// unchanged (TRD section 13).
    #[serde(default)]
    pub label: Option<String>,

    /// Rule version for schema evolution (TRD 1.4 §13.0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_version: Option<u32>,

    /// Whether this rule is marked high-risk (TRD 1.4 §13.0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_risk: Option<bool>,

    /// Whether this rule is eligible for rehydration (TRD 1.4 §13.0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rehydration_eligible: Option<bool>,

    /// Validator identifier (TRD 1.4 §13.0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validator: Option<String>,

    /// Job-scoped reference list name (TRD 1.4 §13.0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_list: Option<String>,

    /// Context rule for detection (TRD 1.4 §13.0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextRule>,
}

/// Context rule for detection (TRD 1.4 §13.0.2, §59.2.3).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ContextRule {
    pub keyword: String,
    pub window_size: usize,
    pub keyword_before: bool,
    pub label: String,
    pub confidence_boost: f32,
}

fn default_true() -> bool {
    true
}

/// Where a match was found (TRD section 12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DocumentLocation {
    TextOffset {
        start: usize,
        end: usize,
    },
    Pdf {
        page: u32,
        bounds: BoundingBox,
    },
    Spreadsheet {
        sheet: String,
        cell: String,
    },
    Word {
        paragraph: usize,
        run: usize,
    },
    PowerPoint {
        slide: usize,
        shape: usize,
    },
    Image {
        page: Option<u32>,
        bounds: BoundingBox,
    },
}

/// A rectangle the user drew on a page (TRD 80).
///
/// `page` is 1-based. The other four are fractions of the page as displayed,
/// origin top left, so a region does not depend on screen DPI or zoom.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// An axis-aligned rectangle, in the format's own coordinate space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoundingBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A match reported to the frontend (TRD section 17).
///
/// The original matched value is deliberately absent: the preview must not
/// need it, and sending it would put document content in frontend state
/// (PRD section 9.5).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchResult {
    pub match_id: String,
    pub rule_id: String,
    pub location: DocumentLocation,
    pub replacement: String,
    pub confidence: Option<f32>,
    /// TRD 17.1 (DEF-4): what the review shows for a match. Absent
    /// (skipped in JSON) where nothing was computed, e.g. in a job's result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<RuleCategory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_version: Option<u32>,
    /// `high` (confidence at least 0.90), `medium` (at least 0.75) or `low`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_band: Option<String>,
    /// Where the confidence came from: `rule` or `validator`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_kind: Option<String>,
}

/// The confidence band of a score (TRD 17, 17.1; DEF-4).
pub fn confidence_band(confidence: f32) -> &'static str {
    if confidence >= 0.90 {
        "high"
    } else if confidence >= 0.75 {
        "medium"
    } else {
        "low"
    }
}

/// Supporting evidence for one match, on explicit request (TRD 17.1). Never
/// carries a value: a literal rule's pattern IS the value, so it is withheld,
/// and the context excerpt has every match masked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchEvidence {
    pub match_id: String,
    pub rule_id: String,
    /// `literal`, `phrase`, `regex` or `preset`.
    pub pattern_kind: String,
    /// The regular expression of a regex or preset rule; `None` for a literal
    /// or phrase rule.
    pub pattern: Option<String>,
    /// The validator a preset rule ran (`luhn`, `tfn`, `abn`, `bsb`) and its
    /// result.
    pub validator: Option<String>,
    pub validator_passed: Option<bool>,
    /// At most 40 characters each side, every match in the segment masked.
    pub context_excerpt: String,
    pub ocr_confidence: Option<f32>,
}

/// Verification outcome (TRD section 70).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationReport {
    pub passed: bool,
    pub checked_rules: usize,
    pub remaining_matches: usize,
    /// Whether metadata was inspected and re-scanned (TRD section 69).
    pub metadata_checked: bool,
    /// Whether the decoded bytes of every object, stream or archive member
    /// were inspected and re-scanned (TRD section 69).
    pub raw_content_checked: bool,
    /// Whether every image in the document was read by the bundled OCR engine
    /// (TRD section 70).
    ///
    /// Reported separately from `passed` because the interface shows an OCR
    /// row of its own, and without this it had to hardcode NOT INSPECTED: a
    /// document whose pictures really were read looked exactly like one whose
    /// were not.
    pub ocr_checked: bool,
    /// Whether the output file existed and was re-opened with its parser for verification.
    pub output_reopened: bool,
    /// Whether annotations and comments were inspected (TRD section 29).
    pub annotations_checked: bool,
    /// SHA-256 hash of the saved output, for the integrity row (UI section 14).
    pub output_sha256: Option<String>,
    pub warnings: Vec<VerificationWarning>,
}

/// One coded verification warning (TRD section 70).
///
/// A code and a count, so the frontend can group and localise them, plus the
/// human-readable text the interface shows. The codes the requirements define
/// are listed in [`VerificationWarningCode`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationWarning {
    /// The machine-readable code, e.g. `LAYOUT_ADJUSTED`.
    pub code: String,
    /// How many times the condition occurred. At least 1.
    pub count: usize,
    /// A sentence for the user, containing no document value.
    pub message: String,
}

/// The warning codes the requirements define (TRD section 70).
///
pub mod verification_warning_code {
    /// An embedded object the format adapter cannot inspect.
    pub const UNSUPPORTED_OBJECT: &str = "UNSUPPORTED_OBJECT";
    /// A PDF line whose geometry, spacing or font size differs from the
    /// original (TRD section 29.1). One warning per line.
    pub const LAYOUT_ADJUSTED: &str = "LAYOUT_ADJUSTED";
    /// A PDF font replaced by a metric-compatible substitute (TRD section
    /// 29.1). One warning per substitution.
    pub const FONT_SUBSTITUTED: &str = "FONT_SUBSTITUTED";
    /// A condition with no more specific code.
    pub const GENERAL: &str = "GENERAL";
    /// Information about a job; no verification step was skipped.
    pub const NOTICE: &str = "NOTICE";
}

impl VerificationWarning {
    /// A warning carrying a defined code and a count.
    pub fn new(code: &str, count: usize, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            count: count.max(1),
            message: message.into(),
        }
    }

    /// Information the user must see. Unlike [`Self::general`], it does not
    /// mean a verification step could not run (TRD section 70.1).
    pub fn notice(message: impl Into<String>) -> Self {
        Self::new(verification_warning_code::NOTICE, 1, message)
    }

    /// A warning with no more specific code.
    pub fn general(message: impl Into<String>) -> Self {
        Self::new(verification_warning_code::GENERAL, 1, message)
    }
}

/// Application settings (TRD section 56).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub schema_version: u32,
    pub default_redaction_tag: String,
    /// How a new job replaces matches, as a bare mode name: `fixed`,
    /// `labelled` or `blank`.
    ///
    /// A plain string rather than the full mode object, because the settings
    /// file has nowhere to put a per-job tag or fill character and TRD
    /// section 56 specifies this shape. A missing value means `fixed`, so a
    /// settings file written by an earlier version keeps its behaviour.
    #[serde(default)]
    pub default_replacement_mode: DefaultReplacementMode,
    pub default_mode: RedactionMode,
    /// The single OCR switch (TRD section 56): whether the bundled engine reads
    /// the text inside pictures.
    ///
    /// A missing value means **on**. The engine is a core capability (TRD
    /// section 2.1), so an absent field must not leave every picture
    /// uninspected for a user who upgraded, and serde's own `bool` default
    /// would mean exactly that.
    #[serde(default = "default_ocr_enabled")]
    pub ocr_enabled: bool,
    pub ocr_language: String,
    pub theme: String,
    pub default_output_directory: Option<String>,
    /// Whether a new rule starts case-sensitive (TRD section 7).
    #[serde(default)]
    pub case_sensitive_default: bool,
    /// Show supporting evidence for matches on request (TRD 17.1, DEF-4).
    /// Off by default.
    #[serde(default)]
    pub show_match_evidence: bool,
    /// SHA-256 pins of preset files the user chose to trust (TRD 1.4 section
    /// 59.6; DEF-17 option A). Changed only by the trust commands.
    #[serde(default)]
    pub trusted_preset_hashes: Vec<String>,
    /// What a search covers for each format (TRD sections 27 and 28).
    ///
    /// Persisted so a per-format choice survives a restart. These options were
    /// previously held by the frontend store but written down nowhere, and no
    /// screen could change them, so six documented settings were unreachable.
    #[serde(default)]
    pub format_options: crate::formats::FormatOptions,
    /// What a labelled tag starts with (TRD section 56). Missing means the
    /// default `REDACTED`, so an older settings file keeps its behaviour.
    #[serde(default = "default_label_prefix")]
    pub default_label_prefix: String,
    /// Whether a job reports residual-risk warnings (TRD 1.4 section 59.7).
    /// Missing means on, matching the interface's reduction-risk statement.
    #[serde(default = "default_residual_enabled")]
    pub residual_warnings_enabled: bool,
    /// How many times a surviving person-like value must appear before the
    /// residual pass flags it (TRD 1.4 section 59.7). Missing means 2.
    #[serde(default = "default_person_threshold")]
    pub residual_name_threshold: usize,
}

fn default_label_prefix() -> String {
    crate::engine::replacement::DEFAULT_LABEL_PREFIX.to_string()
}

fn default_residual_enabled() -> bool {
    true
}

fn default_person_threshold() -> usize {
    2
}

fn default_ocr_enabled() -> bool {
    true
}

/// The replacement mode names a settings file may hold (TRD section 56).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DefaultReplacementMode {
    /// A fixed tag such as `[REDACTED]`.
    #[default]
    Fixed,
    /// `[REDACTED-<LABEL>-<NNNN>]`.
    Labelled,
    /// One blank per character, preserving length.
    Blank,
}

impl DefaultReplacementMode {
    /// The mode to run with, given the job's configured tag and prefix.
    ///
    /// The settings file names a mode but cannot carry the tag or the prefix,
    /// so the job's settings supply them. `blank` uses a space, per TRD
    /// section 38.1.
    #[cfg(test)] // housekeeping 2026-11-29: only tests call this
    pub fn to_mode(self, tag: &str, prefix: &str) -> crate::engine::replacement::ReplacementMode {
        use crate::engine::replacement::ReplacementMode;
        match self {
            Self::Fixed => ReplacementMode::Fixed {
                value: tag.to_string(),
            },
            Self::Labelled => ReplacementMode::Labelled {
                prefix: prefix.to_string(),
            },
            Self::Blank => ReplacementMode::Blank { fill: ' ' },
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            // TRD 1.4 sections 38.1 and 56. A settings file that names a tag
            // explicitly (for example `[REDACTED]` from an earlier version)
            // keeps it; only the default changes.
            default_redaction_tag: crate::engine::replacement::DEFAULT_TAG.to_string(),
            default_replacement_mode: DefaultReplacementMode::Labelled,
            default_mode: RedactionMode::Irreversible,
            ocr_enabled: true,
            ocr_language: "eng".to_string(),
            theme: "system".to_string(),
            default_output_directory: None,
            case_sensitive_default: false,
            show_match_evidence: false,
            trusted_preset_hashes: Vec::new(),
            // Every per-format option off, matching `FormatOptions::default`.
            // The conservative reading: code, URLs, property names and comments
            // are left alone unless the user asks for them, because including
            // them changes what the document means to a reader.
            format_options: crate::formats::FormatOptions::default(),
            default_label_prefix: default_label_prefix(),
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings example from TRD section 56, verbatim.
    const TRD_SETTINGS: &str = r#"{
        "schema_version": 1,
        "default_redaction_tag": "[REDACTED]",
        "default_replacement_mode": "fixed",
        "default_mode": "irreversible",
        "ocr_enabled": true,
        "ocr_language": "eng",
        "theme": "system",
        "default_output_directory": null
    }"#;

    #[test]
    fn the_trd_settings_example_deserialises() {
        let settings: Settings =
            serde_json::from_str(TRD_SETTINGS).expect("the TRD example must load");

        assert_eq!(settings.schema_version, 1);
        assert_eq!(settings.default_redaction_tag, "[REDACTED]");
        assert_eq!(
            settings.default_replacement_mode,
            DefaultReplacementMode::Fixed
        );
        assert!(settings.ocr_enabled);
        assert!(settings.default_output_directory.is_none());
    }

    /// TRD section 56 carries one OCR switch and the bundled engine is a core
    /// capability (TRD section 2.1), so the default is on: a missing value must
    /// not leave every picture uninspected for a user who upgraded.
    #[test]
    fn a_settings_file_without_the_ocr_switch_defaults_to_ocr_on() {
        let json = r#"{
            "schema_version": 1,
            "default_redaction_tag": "[REDACTED]",
            "default_mode": "irreversible",
            "ocr_language": "eng",
            "theme": "system",
            "default_output_directory": null
        }"#;

        let settings: Settings = serde_json::from_str(json).expect("an older settings file");

        assert!(settings.ocr_enabled, "a missing ocr_enabled must mean on");
    }

    #[test]
    fn the_default_settings_have_ocr_on() {
        assert!(Settings::default().ocr_enabled);
    }

    /// One switch, at the top level. The per-format options no longer hold a
    /// second one that the interface had to keep in step (TRD section 56).
    #[test]
    fn the_settings_file_carries_a_single_ocr_switch() {
        let json = serde_json::to_string(&Settings::default()).expect("the settings serialise");

        assert_eq!(
            json.matches("ocr_enabled").count(),
            1,
            "exactly one ocr_enabled key may be written: {json}"
        );
    }

    /// D-166: a new installation starts with labelled tags.
    #[test]
    fn the_default_settings_use_labelled_tags() {
        assert_eq!(
            Settings::default().default_replacement_mode,
            DefaultReplacementMode::Labelled
        );
    }

    #[test]
    fn a_settings_file_without_a_replacement_mode_means_fixed() {
        // TRD section 56: "A missing value means `fixed`, so a settings file
        // written by an earlier version keeps its behaviour."
        let json = r#"{
            "schema_version": 1,
            "default_redaction_tag": "[REDACTED]",
            "default_mode": "irreversible",
            "ocr_enabled": false,
            "ocr_language": "eng",
            "theme": "system",
            "default_output_directory": null
        }"#;

        let settings: Settings = serde_json::from_str(json).expect("an older settings file");

        assert_eq!(
            settings.default_replacement_mode,
            DefaultReplacementMode::Fixed
        );
    }

    #[test]
    fn the_three_mode_names_the_trd_lists_are_accepted() {
        // TRD section 56: "accepts `fixed`, `labelled` or `blank`".
        for (name, expected) in [
            ("fixed", DefaultReplacementMode::Fixed),
            ("labelled", DefaultReplacementMode::Labelled),
            ("blank", DefaultReplacementMode::Blank),
        ] {
            let json = format!(
                r#"{{"schema_version":1,"default_redaction_tag":"[REDACTED]",
                     "default_replacement_mode":"{name}","default_mode":"irreversible",
                     "ocr_enabled":false,"ocr_language":"eng","theme":"system",
                     "default_output_directory":null}}"#
            );
            let settings: Settings = serde_json::from_str(&json)
                .unwrap_or_else(|error| panic!("{name} should be accepted: {error}"));

            assert_eq!(settings.default_replacement_mode, expected, "{name}");
        }
    }

    #[test]
    fn an_unknown_mode_name_is_rejected() {
        // Silently accepting a typo would run a mode the user did not choose.
        let json = r#"{"schema_version":1,"default_redaction_tag":"[REDACTED]",
                       "default_replacement_mode":"character","default_mode":"irreversible",
                       "ocr_enabled":false,"ocr_language":"eng","theme":"system",
                       "default_output_directory":null}"#;

        assert!(serde_json::from_str::<Settings>(json).is_err());
    }

    #[test]
    fn a_fixed_setting_carries_the_configured_tag() {
        let mode = DefaultReplacementMode::Fixed.to_mode("[GONE]", "REDACTED");
        assert_eq!(
            mode,
            crate::engine::replacement::ReplacementMode::Fixed {
                value: "[GONE]".to_string()
            }
        );
    }

    #[test]
    fn a_blank_setting_uses_a_space() {
        let mode = DefaultReplacementMode::Blank.to_mode("[REDACTED]", "REDACTED");
        assert_eq!(
            mode,
            crate::engine::replacement::ReplacementMode::Blank { fill: ' ' }
        );
    }

    #[test]
    fn a_rule_without_a_label_deserialises() {
        // A rule file written before labels existed must still load, and must
        // behave exactly as it did: no label, so the fixed tag is used.
        let json = r#"{
            "id": "rule-1",
            "name": "Project",
            "pattern": "Falcon",
            "match_type": "literal",
            "case_sensitive": false,
            "whole_word": false,
            "enabled": true,
            "replacement": null,
            "category": "custom",
            "priority": 0,
            "confidence": null
        }"#;

        let rule: RedactionRule = serde_json::from_str(json).expect("must deserialise");
        assert_eq!(rule.label, None);
    }

    #[test]
    fn a_rule_with_a_label_deserialises() {
        let json = r#"{
            "id": "rule-1",
            "name": "Project",
            "pattern": "Falcon",
            "match_type": "literal",
            "case_sensitive": false,
            "whole_word": false,
            "enabled": true,
            "replacement": null,
            "category": "custom",
            "priority": 0,
            "confidence": null,
            "label": "PROJECT"
        }"#;

        let rule: RedactionRule = serde_json::from_str(json).expect("must deserialise");
        assert_eq!(rule.label.as_deref(), Some("PROJECT"));
    }
}
