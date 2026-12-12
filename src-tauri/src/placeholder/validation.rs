//! Placeholder configuration validation (TRD 1.4 sections 40.2 and 40.3).
//!
//! A user-configured format must not be able to bypass collision detection
//! (TRD 1.4 section 76 constraint 16) or produce an identifier that cannot be
//! recognised again on import, so the whole configuration is validated before
//! a job runs.

use crate::error::{RedactifyError, Result};

use super::identifier::{is_valid_category, MAX_IDENTIFIER_LEN};
use super::mapping::PlaceholderConfig;

/// Validate a placeholder configuration.
///
/// Every constraint produces [`RedactifyError::InvalidSettings`]: the format
/// is a setting, not a rule, and TRD 1.4 section 12.1's rule for tag prefixes
/// carries over.
/// The locked configuration (TRD 1.4 sections 40.2 and 40.4; DEV-11, DEV-12):
/// one syntax and one identity policy. A job's configuration may differ from
/// the built-in one only in its prefix, which must equal the labelled job's
/// own prefix. An empty category map means the built-in one; any other value
/// of a locked field is refused with `INVALID_SETTINGS`. Returns the
/// configuration the job runs with.
pub fn locked_config(requested: &PlaceholderConfig, job_prefix: &str) -> Result<PlaceholderConfig> {
    let builtin = PlaceholderConfig::default();
    if requested.prefix != job_prefix {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder prefix must equal the labelled tag prefix".to_string(),
        ));
    }
    if requested.separator != builtin.separator
        || requested.sequence_width != builtin.sequence_width
        || requested.grouping_policy != builtin.grouping_policy
        || !(requested.categories.is_empty() || requested.categories == builtin.categories)
    {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder format is fixed: separator '-', four digits, one tag per value \
             and the built-in labels (TRD 40.2)"
                .to_string(),
        ));
    }
    let config = PlaceholderConfig {
        prefix: job_prefix.to_string(),
        ..builtin
    };
    validate_config(&config)?;
    Ok(config)
}

/// Refuse a placeholder configuration that could write a broken tag (TRD 13.0.1).
pub fn validate_config(config: &PlaceholderConfig) -> Result<()> {
    // The prefix follows the same rule as the labelled-tag prefix (TRD 1.4
    // section 13.0.1): empty is allowed -- the tag is then
    // `[SSN-0001]` -- and at most 32 letters, digits and hyphens. The earlier
    // rule here (non-empty, at most 16) disagreed with the settings check, so
    // a prefix the settings accepted could fail the job.
    if config.prefix.len() > 32 {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder prefix must be at most 32 characters".to_string(),
        ));
    }
    if !config
        .prefix
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder prefix may contain only letters, digits and hyphens".to_string(),
        ));
    }

    let mut separator = config.separator.chars();
    match (separator.next(), separator.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() || c == '-' || c == '_' => {}
        _ => {
            return Err(RedactifyError::InvalidSettings(
                "the placeholder separator must be exactly one letter, digit, hyphen or underscore"
                    .to_string(),
            ))
        }
    }

    if config.sequence_width == 0 || config.sequence_width > 6 {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder sequence width must be between 1 and 6".to_string(),
        ));
    }

    const VALID_POLICIES: [&str; 3] = ["per_rule_value", "per_occurrence", "per_rule"];
    if !VALID_POLICIES.contains(&config.grouping_policy.as_str()) {
        return Err(RedactifyError::InvalidSettings(format!(
            "the grouping policy must be one of {}",
            VALID_POLICIES.join(", ")
        )));
    }

    for (key, label) in &config.categories {
        if key != "default" && *key != key.to_lowercase() {
            return Err(RedactifyError::InvalidSettings(
                "placeholder category keys must be lowercase".to_string(),
            ));
        }
        if !is_valid_category(label) {
            return Err(RedactifyError::InvalidSettings(format!(
                "the placeholder category label {label:?} is not a valid label"
            )));
        }
    }

    // The widest label the configuration can produce, plus the fixed parts,
    // must stay inside the identifier length limit, or the generator would
    // produce identifiers it then refuses to validate.
    let widest = config
        .categories
        .values()
        .map(|label| label.len())
        .max()
        .unwrap_or(0);
    let widest_identifier = config.prefix.len()
        + config.separator.len()
        + widest
        + config.separator.len()
        + config.sequence_width;
    if widest_identifier > MAX_IDENTIFIER_LEN {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder format can produce identifiers beyond the length limit; shorten the prefix, a category label or the sequence width"
                .to_string(),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_configuration_is_valid() {
        assert!(validate_config(&PlaceholderConfig::default()).is_ok());
    }

    /// TRD 1.4 sections 13.0.1 and 38.1: an empty prefix is valid and
    /// writes `[SSN-0001]`; the prefix limit is 32 characters, the same as the
    /// labelled-tag prefix in the settings.
    #[test]
    fn an_empty_prefix_is_accepted_and_the_limit_is_32() {
        let mut config = PlaceholderConfig {
            prefix: String::new(),
            ..Default::default()
        };
        assert!(validate_config(&config).is_ok());
        assert_eq!(
            crate::placeholder::identifier::build_identifier(&config, "SSN", 1),
            "[SSN-0001]"
        );
        config.prefix = "A".repeat(32);
        assert!(validate_config(&config).is_ok());
        config.prefix = "A".repeat(33);
        assert!(matches!(
            validate_config(&config),
            Err(RedactifyError::InvalidSettings(_))
        ));
    }

    #[test]
    fn a_multi_character_separator_is_refused() {
        let config = PlaceholderConfig {
            separator: "--".to_string(),
            ..Default::default()
        };
        assert!(validate_config(&config).is_err());
    }

    #[test]
    fn a_zero_or_over_wide_sequence_width_is_refused() {
        for width in [0usize, 7] {
            let config = PlaceholderConfig {
                sequence_width: width,
                ..Default::default()
            };
            assert!(validate_config(&config).is_err(), "width {width}");
        }
    }

    #[test]
    fn a_category_label_that_is_not_a_label_is_refused() {
        let mut config = PlaceholderConfig::default();
        config
            .categories
            .insert("person".to_string(), "PER SON".to_string());
        assert!(validate_config(&config).is_err());
    }

    /// TRD 1.4 section 76 constraint 16: a user format cannot make the
    /// generator produce identifiers the validator would refuse.
    #[test]
    fn a_format_that_overflows_the_length_limit_is_refused() {
        let mut config = PlaceholderConfig::default();
        config
            .categories
            .insert("person".to_string(), "A".repeat(MAX_IDENTIFIER_LEN));
        assert!(validate_config(&config).is_err());
    }
}

#[cfg(test)]
mod locked_config {
    //! TRD 1.4 sections 40.2 and 40.4 (DEV-11, DEV-12).
    use super::*;

    #[test]
    fn the_builtin_config_with_the_job_prefix_is_accepted_and_an_empty_map_means_builtin() {
        let requested = PlaceholderConfig {
            prefix: "ACME".to_string(),
            categories: Default::default(),
            ..PlaceholderConfig::default()
        };
        let config = locked_config(&requested, "ACME").unwrap();
        assert_eq!(config.prefix, "ACME");
        assert_eq!(config.categories, PlaceholderConfig::default().categories);
    }

    #[test]
    fn a_prefix_other_than_the_job_prefix_is_refused() {
        let error = locked_config(&PlaceholderConfig::default(), "ACME").unwrap_err();
        assert_eq!(error.code(), "INVALID_SETTINGS");
    }

    #[test]
    fn every_other_knob_is_locked() {
        let base = PlaceholderConfig::default();
        let variants = [
            PlaceholderConfig {
                separator: "_".to_string(),
                ..base.clone()
            },
            PlaceholderConfig {
                sequence_width: 6,
                ..base.clone()
            },
            PlaceholderConfig {
                grouping_policy: "per_occurrence".to_string(),
                ..base.clone()
            },
            PlaceholderConfig {
                categories: [("default".to_string(), "THING".to_string())]
                    .into_iter()
                    .collect(),
                ..base.clone()
            },
        ];
        for variant in variants {
            assert_eq!(
                locked_config(&variant, "RDT").unwrap_err().code(),
                "INVALID_SETTINGS",
                "{variant:?}"
            );
        }
    }
}
