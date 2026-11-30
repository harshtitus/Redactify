//! Placeholder management (TRD 1.3 section 40).
//!
//! A placeholder is a non-sensitive identifier (`RDT-PERSON-0001`) that
//! replaces a sensitive value in an AI-assisted reversible redaction. The
//! original value is recoverable only through the authenticated encrypted
//! recovery payload.
//!
//! The module is split along the responsibilities the requirements name:
//!
//! * [`mapping`] — the entity, occurrence and mapping data models, and the
//!   frontend-safe summary.
//! * [`identifier`] — identifier construction and syntax validation.
//! * [`generator`] — deterministic, collision-free generation.
//! * [`collision`] — scanning document content for existing identifiers.
//! * [`validation`] — configuration validation.

pub mod collision;
pub mod generator;
pub mod identifier;
pub mod mapping;
pub mod validation;

pub use generator::PlaceholderGenerator;
pub use mapping::{
    PlaceholderConfig, PlaceholderEntity, PlaceholderMapping, PlaceholderOccurrence,
    PlaceholderSummary, MAPPING_VERSION,
};
