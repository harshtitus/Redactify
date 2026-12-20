//! Format-independent redaction engine (TRD sections 16-20).
//!
//! Matching is deliberately separated from document parsing: a format adapter
//! produces text segments, this module finds and resolves matches, and the
//! adapter writes the result back. That is what lets a new format be added
//! without touching the matcher.

pub mod candidates;
pub mod labelling;
pub mod matcher;
pub mod normalize;
pub mod overlap;
pub mod pipeline;
pub mod replacement;
pub mod residual;
pub mod semantic;

pub use labelling::LabelNumbers;
pub use matcher::{find_matches, find_matches_compiled, CompiledRules, MatchSpan};
pub use overlap::resolve_overlaps;
pub use pipeline::run_pipeline;
pub use replacement::{apply_spans, ReplacementMode};
