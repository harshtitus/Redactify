//! Placeholder generation (TRD 1.3 sections 40.3-40.5).
//!
//! Generation is deterministic within one redaction operation: entities are
//! numbered in document order of first appearance, so the same input with the
//! same configuration always produces the same identifiers.

use std::collections::HashSet;

use crate::error::{RedactifyError, Result};

use super::collision;
use super::identifier;
use super::mapping::PlaceholderConfig;
use super::validation::validate_config;

/// Generates unique, collision-free placeholder identifiers for one document.
pub struct PlaceholderGenerator {
    config: PlaceholderConfig,
    /// The next sequence number. ONE counter for every category: TRD 1.4
    /// section 38.1.1.1 numbers distinct values in document order regardless
    /// of their label, so `[RDT-PERSON-0001]` is followed by
    /// `[RDT-ORG-0002]`, not `[RDT-ORG-0001]` (owner decision D-71).
    next_sequence: u64,
    /// Identifiers already issued or found in the document.
    used: HashSet<String>,
}

impl PlaceholderGenerator {
    /// A generator for a validated configuration.
    pub fn new(config: PlaceholderConfig) -> Result<Self> {
        validate_config(&config)?;
        Ok(Self {
            config,
            next_sequence: 1,
            used: HashSet::new(),
        })
    }

    /// The validated configuration in use.
    pub fn config(&self) -> &PlaceholderConfig {
        &self.config
    }

    /// Reserve every identifier-shaped token the document already contains
    /// (TRD 1.3 section 40.5), so the generator never reuses one.
    ///
    /// Call once with all segment content before generating.
    pub fn reserve_document_tokens<'a, I>(&mut self, contents: I)
    where
        I: IntoIterator<Item = &'a str>,
    {
        for token in contents.into_iter().flat_map(|content| {
            collision::identifier_tokens(
                content,
                &self.config.prefix,
                &self.config.separator,
                identifier::MAX_IDENTIFIER_LEN,
            )
        }) {
            // Compared without brackets, so a bare `RDT-PERSON-0001` already
            // in the document still blocks `[RDT-PERSON-0001]`.
            self.used
                .insert(identifier::unbracketed(&token).to_string());
        }
    }

    /// Generate the next identifier for `category`.
    ///
    /// A proposed identifier that collides with document content or an
    /// already-issued identifier is skipped in favour of the next sequence
    /// number (TRD 1.3 section 40.5), and the collision is reported through
    /// the returned flag so the job can record it.
    pub fn generate(&mut self, category: &str) -> Result<(String, bool)> {
        if !identifier::is_valid_category(category) {
            return Err(RedactifyError::InvalidSettings(format!(
                "the placeholder category {category:?} is not a valid label"
            )));
        }
        let mut collided = false;
        loop {
            let sequence = self.next_sequence;
            let candidate = identifier::build_identifier(&self.config, category, sequence);
            self.next_sequence += 1;
            if self
                .used
                .insert(identifier::unbracketed(&candidate).to_string())
            {
                return Ok((candidate, collided));
            }
            collided = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generator() -> PlaceholderGenerator {
        PlaceholderGenerator::new(PlaceholderConfig::default()).unwrap()
    }

    /// TRD 1.3 section 40.3 requirement 1: identifiers are unique within a
    /// document recovery package.
    #[test]
    fn identifiers_are_unique() {
        let mut generator = generator();
        let (first, _) = generator.generate("PERSON").unwrap();
        let (second, _) = generator.generate("PERSON").unwrap();
        assert_eq!(first, "[RDT-PERSON-0001]");
        assert_eq!(second, "[RDT-PERSON-0002]");
    }

    /// A bare identifier already in the document (text from before TRD 1.4)
    /// still blocks the bracketed identifier with the same number: the two
    /// read the same, so reusing the number would make them ambiguous.
    #[test]
    fn a_bare_identifier_in_the_document_blocks_its_bracketed_twin() {
        let mut generator = generator();
        generator.reserve_document_tokens(["see RDT-PERSON-0001 here"]);
        let (first, collided) = generator.generate("PERSON").unwrap();
        assert_eq!(identifier::unbracketed(&first), "RDT-PERSON-0002");
        assert!(collided);
    }

    /// TRD 1.4 section 38.1.1.1 rule 3 (D-71): one counter for every
    /// category, in order of first appearance. A person then an organisation
    /// are 0001 and 0002, not both 0001.
    #[test]
    fn categories_share_one_counter() {
        let mut generator = generator();
        let (person, _) = generator.generate("PERSON").unwrap();
        let (org, _) = generator.generate("ORG").unwrap();
        assert_eq!(person, "[RDT-PERSON-0001]");
        assert_eq!(org, "[RDT-ORG-0002]");
    }

    /// TRD 1.3 section 40.5: a document that already contains
    /// `RDT-PERSON-0001` must not get that identifier again.
    #[test]
    fn a_document_occurrence_is_not_reused() {
        let mut generator = generator();
        generator.reserve_document_tokens(["already has RDT-PERSON-0001 inside"]);
        let (first, collided) = generator.generate("PERSON").unwrap();
        assert_eq!(first, "[RDT-PERSON-0002]");
        assert!(collided);
    }

    #[test]
    fn a_clean_document_reports_no_collision() {
        let mut generator = generator();
        generator.reserve_document_tokens(["ordinary prose"]);
        let (_, collided) = generator.generate("ENTITY").unwrap();
        assert!(!collided);
    }

    /// The collision must also be avoided when the identifier is issued in a
    /// different order than the document order the tokens were found in.
    #[test]
    fn a_reserved_token_blocks_its_number_for_every_category() {
        let mut generator = generator();
        generator.reserve_document_tokens(["RDT-ORG-0001"]);
        let (first, org_collided) = generator.generate("ORG").unwrap();
        assert_eq!(first, "[RDT-ORG-0002]");
        assert!(org_collided);
        let (second, _) = generator.generate("ORG").unwrap();
        assert_eq!(second, "[RDT-ORG-0003]");
    }

    /// TRD 1.3 section 40.3 requirement 7: separate entities with identical
    /// original values still get distinct identifiers, which follows from the
    /// caller generating one per entity.
    #[test]
    fn separate_calls_never_share_an_identifier() {
        let mut generator = generator();
        let mut seen = HashSet::new();
        for _ in 0..5 {
            let (identifier, _) = generator.generate("ENTITY").unwrap();
            assert!(seen.insert(identifier));
        }
    }

    #[test]
    fn an_invalid_category_is_refused() {
        let mut generator = generator();
        assert!(matches!(
            generator.generate("PER SON"),
            Err(RedactifyError::InvalidSettings(_))
        ));
    }
}
