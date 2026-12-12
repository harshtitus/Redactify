//! Plain text adapter (TRD section 23).

use std::path::{Path, PathBuf};

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter};
use crate::models::DocumentLocation;

/// Adapter for `.txt` files.
pub struct TextAdapter {
    path: PathBuf,
    text: String,
    encoding: &'static encoding_rs::Encoding,
}

impl TextAdapter {
    /// Build an adapter for `path`.
    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            text: String::new(),
            encoding: encoding_rs::UTF_8,
        })
    }
}

impl DocumentAdapter for TextAdapter {
    fn format_name(&self) -> &'static str {
        "txt"
    }

    fn open(&mut self) -> Result<()> {
        let bytes = std::fs::read(&self.path)?;
        if bytes.contains(&0) {
            return Err(RedactifyError::CorruptedDocument);
        }
        let (decoded, encoding, had_errors) = encoding_rs::UTF_8.decode(&bytes);
        if had_errors {
            return Err(RedactifyError::CorruptedDocument);
        }
        self.encoding = encoding;
        self.text = decoded.into_owned();
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        vec![ContentSegment {
            segment_id: "text".to_string(),
            content: self.text.clone(),
            location: DocumentLocation::TextOffset {
                start: 0,
                end: self.text.len(),
            },
            segment_type: "text".to_string(),
        }]
    }

    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        if segment_id != "text" {
            return Err(RedactifyError::InvalidDocument);
        }
        self.text = new_content.to_string();
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        // A plain text file has no metadata container.
        Ok(())
    }

    /// A text file carries no metadata fields, so the enumeration of zero
    /// fields is complete (TRD section 57, input (2)).
    fn metadata_inspectable(&self) -> bool {
        true
    }

    /// A text file is not a container, so there are no decoded objects to
    /// scan and the enumeration of zero objects is complete.
    fn raw_content_inspectable(&self) -> bool {
        true
    }

    fn save(&self, destination: &Path) -> Result<()> {
        super::ensure_parent_dir(destination)?;
        let (encoded, _, _) = self.encoding.encode(&self.text);
        std::fs::write(destination, encoded.as_ref())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "café résumé naïve").unwrap();

        let mut adapter = TextAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        assert_eq!(adapter.segments()[0].content, "café résumé naïve");

        let out = dir.path().join("b.txt");
        adapter.save(&out).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "café résumé naïve");
    }

    #[test]
    fn rejects_binary_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, [0u8, 1, 2, 3]).unwrap();
        let mut adapter = TextAdapter::new(&path).unwrap();
        assert!(adapter.open().is_err());
    }

    /// A text segment is atomic, so the default `location_for_offset` is
    /// `None` and callers fall back to the segment's own location (TRD
    /// section 11): only DOCX names a run.
    #[test]
    fn the_default_location_for_offset_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "hello").unwrap();
        let mut adapter = TextAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let segments = adapter.segments();
        assert!(adapter
            .location_for_offset(&segments[0].segment_id, 0)
            .is_none());
    }
}
