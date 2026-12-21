//! Placeholder identifier construction and syntax validation
//! (TRD 1.4 section 40.3).

use crate::error::{RedactifyError, Result};

use super::mapping::PlaceholderConfig;

/// The longest identifier the engine accepts, so a user-supplied format
/// cannot produce a tag that dominates the text it replaces
/// (TRD 1.4 section 40.3 requirement 10).
pub const MAX_IDENTIFIER_LEN: usize = 64;

/// The longest category label a segment accepts.
pub const MAX_CATEGORY_LEN: usize = 32;

/// Build an identifier from the configured format.
///
/// `category` must already be a validated label segment; the generator
/// validates it before calling here.
///
/// The identifier is bracketed, `[RDT-PERSON-0001]`: TRD 1.4 section 40.2
/// defines one tag syntax, `[<PREFIX>-<LABEL>-<NNNN>]`, and withdraws the
/// unbracketed 1.3 form. Brackets also keep a placeholder visibly separate
/// from the words around it. Recovery files written before this change hold
/// unbracketed identifiers; restoration looks identifiers up by the exact
/// stored string, so those still restore (see [`unbracketed`]).
pub fn build_identifier(config: &PlaceholderConfig, category: &str, sequence: u64) -> String {
    format!("[{}]", build_bare_identifier(config, category, sequence))
}

/// The identifier without its brackets: `RDT-PERSON-0001`.
fn build_bare_identifier(config: &PlaceholderConfig, category: &str, sequence: u64) -> String {
    if config.prefix.is_empty() {
        format!(
            "{category}{separator}{sequence:0>width$}",
            separator = config.separator,
            sequence = sequence,
            width = config.sequence_width
        )
    } else {
        format!(
            "{prefix}{separator}{category}{separator}{sequence:0>width$}",
            prefix = config.prefix,
            separator = config.separator,
            category = category,
            sequence = sequence,
            width = config.sequence_width
        )
    }
}

/// `identifier` with one pair of surrounding brackets removed, if it has
/// them: `[RDT-PERSON-0001]` and `RDT-PERSON-0001` both give
/// `RDT-PERSON-0001`. A lone bracket on one side is not stripped.
pub fn unbracketed(identifier: &str) -> &str {
    identifier
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(identifier)
}

/// Whether `text` is a valid label segment: 1..=[`MAX_CATEGORY_LEN`] ASCII
/// letters, digits and hyphens.
pub fn is_valid_category(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_CATEGORY_LEN
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Validate an identifier against the configured format and the length limit
/// (TRD 1.4 section 40.3 requirements 4, 9 and 10).
///
/// A syntactically invalid identifier is never written into a document, so a
/// malformed identifier can never be restored by accident.
pub fn validate_identifier(identifier: &str, config: &PlaceholderConfig) -> Result<()> {
    if identifier.is_empty() {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder identifier is empty".to_string(),
        ));
    }
    if identifier.len() > MAX_IDENTIFIER_LEN {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder identifier exceeds the configured length limit".to_string(),
        ));
    }
    // The bracketed form is what new jobs write; the unbracketed form is what
    // recovery files from before TRD 1.4 hold. Both are validated the same way
    // inside the brackets.
    let identifier = unbracketed(identifier);
    let separator = config.separator.as_str();
    let expected_prefix = if config.prefix.is_empty() {
        String::new()
    } else {
        format!(
            "{prefix}{separator}",
            prefix = config.prefix,
            separator = separator
        )
    };
    let Some(rest) = identifier.strip_prefix(&expected_prefix) else {
        return Err(RedactifyError::InvalidSettings(
            "the placeholder identifier does not start with the configured prefix".to_string(),
        ));
    };
    // The sequence is the last segment: a label such as `AU-POSTCODE` holds
    // the separator itself.
    let (category, sequence) = rest
        .rsplit_once(separator)
        .ok_or_else(|| invalid("the placeholder identifier has no sequence segment"))?;
    // `PERSON-0001-9` is a finished identifier with something added, not a
    // label: a written sequence is never shorter than the configured width.
    let continued = category
        .rsplit_once(separator)
        .is_some_and(|(_, last)| !last.is_empty() && last.chars().all(|c| c.is_ascii_digit()));
    if continued && sequence.len() < config.sequence_width {
        return Err(invalid("the placeholder identifier has too many segments"));
    }
    if !is_valid_category(category) {
        return Err(invalid(
            "the placeholder identifier category is not a valid label",
        ));
    }
    if sequence.is_empty() || !sequence.chars().all(|c| c.is_ascii_digit()) {
        return Err(invalid(
            "the placeholder identifier sequence must be digits",
        ));
    }
    Ok(())
}

fn invalid(message: &str) -> RedactifyError {
    RedactifyError::InvalidSettings(message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> PlaceholderConfig {
        PlaceholderConfig::default()
    }

    #[test]
    fn builds_the_recommended_format() {
        assert_eq!(
            build_identifier(&config(), "PERSON", 1),
            "[RDT-PERSON-0001]"
        );
        assert_eq!(
            build_identifier(&config(), "PERSON", 42),
            "[RDT-PERSON-0042]"
        );
    }

    #[test]
    fn honours_a_configured_prefix_separator_and_width() {
        let mut config = config();
        config.prefix = "X".to_string();
        config.separator = "_".to_string();
        config.sequence_width = 5;
        assert_eq!(build_identifier(&config, "ORG", 7), "[X_ORG_00007]");
    }

    #[test]
    fn an_empty_prefix_omits_the_leading_separator() {
        let mut config = config();
        config.prefix = String::new();
        assert_eq!(build_identifier(&config, "ORG", 7), "[ORG-0007]");
    }

    #[test]
    fn a_well_formed_identifier_is_accepted() {
        assert!(validate_identifier("RDT-PERSON-0001", &config()).is_ok());
        assert!(validate_identifier("RDT-ENTITY-0999", &config()).is_ok());
    }

    #[test]
    fn malformed_identifiers_are_rejected() {
        let config = config();
        for bad in [
            "",
            "RDT-PERSON-",
            "RDT--001",
            "PERSON-001",
            "RDT-PERSON-0001-9",
            "RDT-PERSON-AB",
            "RDT-PER SON-001",
        ] {
            assert!(
                validate_identifier(bad, &config).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    /// TRD 1.4 section 40.2: one tag syntax, `[<PREFIX>-<LABEL>-<NNNN>]`. A
    /// new identifier is bracketed; an unbracketed identifier from a recovery
    /// file written before 1.4 still validates, so it can still be restored.
    #[test]
    fn new_identifiers_are_bracketed_and_old_ones_still_validate() {
        let config = config();
        let built = build_identifier(&config, "ENTITY", 1);
        assert!(built.starts_with('[') && built.ends_with(']'), "{built}");
        assert_eq!(unbracketed(&built), "RDT-ENTITY-0001");
        assert!(validate_identifier(&built, &config).is_ok());
        assert!(validate_identifier("RDT-ENTITY-0001", &config).is_ok());
        // One bracket on its own is malformed, not a bracketed identifier.
        assert!(validate_identifier("[RDT-ENTITY-0001", &config).is_err());
        assert!(validate_identifier("RDT-ENTITY-0001]", &config).is_err());
    }

    /// TRD 1.4 section 40.3 requirement 10: an identifier beyond the length
    /// limit is refused rather than written into a document.
    #[test]
    fn an_over_long_identifier_is_rejected() {
        let config = config();
        let long = format!("RDT-{}-001", "A".repeat(MAX_IDENTIFIER_LEN));
        assert!(validate_identifier(&long, &config).is_err());
    }
}
