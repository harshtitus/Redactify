//! The document adapter interface (TRD section 11).
//!
//! Each format implements the same five operations so the engine, the recovery
//! layer and the verifier never need format-specific knowledge.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::engine::residual::LowConfidenceOcrWord;
use crate::error::Result;
use crate::models::DocumentLocation;

/// One piece of content an adapter could not inspect, and how much it covers.
///
/// The count is separate from the message because the message groups: a
/// package format reports ONE sentence for every media member it holds, and
/// the interface shows the number to the user ("N part(s) of the file could
/// not be inspected"). Deriving the count from the number of messages told a
/// document with four images that one part was uninspected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsupportedContent {
    /// How many parts of the document this describes. At least 1.
    pub count: usize,
    /// A sentence for the user, containing no document value.
    pub message: String,
}

impl UnsupportedContent {
    /// One condition covering `count` parts.
    pub fn new(count: usize, message: impl Into<String>) -> Self {
        Self {
            count: count.max(1),
            message: message.into(),
        }
    }

    /// One condition covering a single part.
    pub fn one(message: impl Into<String>) -> Self {
        Self::new(1, message)
    }
}

/// One searchable unit of a document (TRD section 12).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentSegment {
    pub segment_id: String,
    pub content: String,
    pub location: DocumentLocation,
    pub segment_type: String,
}

/// One value removed from a segment, and the exact text written in its place.
///
/// This exists because a format that edits a binary container in place cannot
/// recover the replacement from the finished text. The PDF adapter, for
/// example, writes bytes into a content stream and never sees the tag as text
/// to insert, so it is told here what replaced what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaggedReplacement {
    /// The original value, exactly as it appeared in the segment.
    pub value: String,
    /// The text that replaced it, e.g. `[REDACTED-SSN-0001]`.
    pub replacement: String,
    /// Character offset of the value within the segment, before any
    /// replacement shifted it.
    pub start: usize,
    /// Character offset one past the end of the value.
    pub end: usize,
}

/// One replacement to undo: the tag now in the document and the value to put
/// back in its place.
///
/// A tag is a different length to the value it replaced, so a format that edits
/// a binary container in place cannot recover the value from the finished text
/// alone. The pair is what lets it write the value back at the tag's position
/// (TRD sections 39 and 43).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestorePair {
    /// The tag currently in the document, e.g. `[REDACTED-SSN-0001]`.
    pub tag: String,
    /// The original value to write back in its place.
    pub original: String,
}

/// Common interface for every format adapter.
pub trait DocumentAdapter {
    /// Canonical format name.
    fn format_name(&self) -> &'static str;

    /// Set a cancellation token for long-running operations (e.g. OCR).
    ///
    /// The default does nothing. Adapters that perform cancellable work
    /// (currently only `ImageAdapter`) override this to store the token.
    fn set_cancel_token(&mut self, _cancel: &crate::engine::pipeline::CancelToken) {}

    /// Parse the document. Must raise on malformed input rather than
    /// returning a partially populated adapter.
    fn open(&mut self) -> Result<()>;

    /// The number of pages, for a format that has them. `None` for a format
    /// without pages (text, Word, spreadsheets), whose segments are lines or
    /// paragraphs and must not be reported as pages.
    fn page_count(&self) -> Option<u32> {
        None
    }

    /// The searchable segments of the document.
    fn segments(&self) -> Vec<ContentSegment>;

    /// Resolve the location of a match at byte `offset` within the named
    /// segment's content (TRD section 12: for Word, the run a match came
    /// from). The default returns `None`, meaning the segment's own
    /// `location` is the whole story -- correct for every format whose
    /// segments are atomic. An adapter that can say more overrides this.
    fn location_for_offset(&self, _segment_id: &str, _offset: usize) -> Option<DocumentLocation> {
        None
    }

    /// Replace the content of one segment.
    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()>;

    /// Replace one segment, told which tag replaced which value.
    ///
    /// The default ignores the per-value detail and defers to
    /// [`DocumentAdapter::replace_segment`], which is correct for every format
    /// that writes the finished text verbatim. A format that edits a binary
    /// container in place overrides this, because it cannot derive the tags
    /// from `new_content` alone: a tag is a different length to the value it
    /// replaced, so diffing the two strings is ambiguous.
    fn replace_segment_tagged(
        &mut self,
        segment_id: &str,
        new_content: &str,
        _replacements: &[TaggedReplacement],
    ) -> Result<()> {
        self.replace_segment(segment_id, new_content)
    }

    /// Put original values back in place of the tags a reversible job wrote.
    ///
    /// The default rebuilds the segment from `restored_text`, which is correct
    /// for every format whose content is rewritten as text. A format that edits
    /// a binary container in place overrides this: the tag is a different
    /// length to the value it replaced, so the value cannot be recovered by
    /// diffing the finished text, and the caller supplies the pairs instead.
    fn restore_segment(
        &mut self,
        segment_id: &str,
        restored_text: &str,
        _pairs: &[RestorePair],
    ) -> Result<()> {
        self.replace_segment(segment_id, restored_text)
    }

    /// Remove everything inside each region the user drew (TRD 80).
    ///
    /// Only a format that can say where content is on a page does this: PDF and
    /// the standalone images. The default refuses, so a format that cannot
    /// remove content by position never claims to have.
    fn apply_regions(&mut self, _regions: &[crate::models::Region]) -> Result<()> {
        Err(crate::error::RedactifyError::UnsupportedFileType)
    }

    /// Strip metadata that could carry a sensitive value.
    fn sanitize_metadata(&mut self) -> Result<()>;

    /// Drop the bookkeeping this format wrote for a restore, when nothing will
    /// restore the document.
    ///
    /// A format that fits a tag into the width of the value it replaced records
    /// what it did, so a reversible job can undo the fit exactly. An
    /// irreversible job is never restored, so that record is an artifact of the
    /// redaction left in a document the user believes is clean -- DOCX writes
    /// it as an XML comment in every part the fit reached, headers and footers
    /// included.
    ///
    /// The default does nothing: a format that writes no such record has
    /// nothing to drop. Called immediately before [`DocumentAdapter::save`], so
    /// what is written is what the caller asked for.
    fn finalise_for_output(&mut self, _reversible: bool) {}

    /// Write the document to `destination`.
    fn save(&self, destination: &Path) -> Result<()>;

    /// Content that could not be inspected, so the caller can warn rather than
    /// claim complete sanitisation (PRD section 5.2).
    ///
    /// Each item carries the number of parts it covers, because one sentence
    /// can describe many parts and the interface reports that number to the
    /// user. See [`UnsupportedContent`].
    fn unsupported_content(&self) -> Vec<UnsupportedContent> {
        Vec::new()
    }

    /// The sentences alone, for the warning list a redaction response carries.
    fn unsupported_content_messages(&self) -> Vec<String> {
        self.unsupported_content()
            .into_iter()
            .map(|item| item.message)
            .collect()
    }

    /// Every OCR word read below `` confidence (TRD 1.4 section 59.7, W3).
    ///
    /// Low-confidence OCR text is a residual risk: the detector is least
    /// reliable exactly where the recognition was weakest, so a value can be
    /// missed there. The default is empty - a format that never runs OCR has
    /// nothing to report.
    fn low_confidence_ocr_words(&self, _threshold: f32) -> Vec<LowConfidenceOcrWord> {
        Vec::new()
    }

    /// Every metadata field value the format carries, for verification.
    ///
    /// Verification re-runs the rules over three inputs, and this is the
    /// second: metadata is a place a value survives when the body text is
    /// clean, which is why extracting the text alone does not satisfy
    /// TRD section 69.
    ///
    /// The default is empty. An adapter that cannot enumerate its metadata
    /// must also report [`DocumentAdapter::metadata_inspectable`] as `false`,
    /// so the report says NOT INSPECTED rather than claiming a pass.
    fn metadata_fields(&self) -> Vec<String> {
        Vec::new()
    }

    /// Whether this adapter can enumerate its metadata fields.
    fn metadata_inspectable(&self) -> bool {
        false
    }

    /// Whether annotations and comments were inspected (TRD section 29).
    ///
    /// The default is `false`: an adapter that does not inspect annotations
    /// cannot claim the scan ran.
    fn annotations_inspectable(&self) -> bool {
        false
    }

    /// The annotation and comment field values the format carries, for verification.
    ///
    /// The default is empty. An adapter that cannot enumerate its annotations
    /// must also report [`DocumentAdapter::annotations_inspectable`] as `false`,
    /// so the report says NOT INSPECTED rather than claiming a pass.
    fn annotations_fields(&self) -> Vec<String> {
        Vec::new()
    }

    /// Segments whose pieces are kept apart, read with the pieces joined, by
    /// segment id (F38, D-184). Rules run over both readings. Empty for a
    /// format that never keeps pieces apart.
    fn joined_views(
        &self,
    ) -> std::collections::HashMap<String, crate::engine::matcher::JoinedView> {
        Default::default()
    }

    /// The decoded bytes of every object, stream or archive member, for
    /// verification.
    ///
    /// This is the third input of TRD section 69: a value can survive in a
    /// part of a container file that no segment extraction reaches, so the
    /// decoded bytes are scanned as text.
    ///
    /// The default is empty, and an adapter that cannot enumerate its
    /// container must report [`DocumentAdapter::raw_content_inspectable`] as
    /// `false`.
    ///
    /// Returns an error when the container cannot be fully enumerated -- for
    /// example an archive member whose decompressed size exceeds the
    /// resource limit. Verification treats that as a failure rather than
    /// scanning a partial listing and claiming a pass over content it never
    /// saw (fail closed, spec section 49).
    fn raw_container_bytes(&self) -> Result<Vec<Vec<u8>>> {
        Ok(Vec::new())
    }

    /// [`DocumentAdapter::raw_container_bytes`], with the number of objects
    /// that could not be read completely and so were not fully searched
    /// (TRD 70.1). Verification reports any such object as not inspected.
    fn raw_container_scan(&self) -> Result<(Vec<Vec<u8>>, usize)> {
        Ok((self.raw_container_bytes()?, 0))
    }

    /// Whether this adapter can enumerate its decoded container bytes.
    fn raw_content_inspectable(&self) -> bool {
        false
    }

    /// Whether every image in this document was read by the bundled OCR
    /// engine (TRD section 70).
    ///
    /// The verification report carries this so the interface can stop
    /// hardcoding "NOT INSPECTED" against the OCR row: a document whose
    /// pictures really were read used to look exactly like one whose were not.
    ///
    /// The default is `false`: an adapter that does not read images cannot
    /// claim the scan ran.
    fn ocr_checked(&self) -> bool {
        false
    }

    /// Warnings recorded while redacting, for the verification report.
    ///
    /// A PDF job records one `LAYOUT_ADJUSTED` warning per line whose geometry
    /// changed and one `FONT_SUBSTITUTED` warning per substituted font
    /// (TRD sections 29.1 and 70). A format that changes nothing structural
    /// records nothing.
    fn verification_warnings(&self) -> Vec<crate::models::VerificationWarning> {
        Vec::new()
    }
}
