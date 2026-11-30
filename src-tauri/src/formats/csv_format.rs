//! CSV adapter (TRD section 24).
//!
//! CSV is parsed structurally; naive string replacement on the raw document is
//! forbidden. Each cell is a segment, so a match can never span a field
//! boundary and the quoting structure is preserved by re-serialising with the
//! same dialect.

use std::path::{Path, PathBuf};

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter};
use crate::models::DocumentLocation;

/// Adapter for `.csv` and `.tsv` files.
pub struct CsvAdapter {
    path: PathBuf,
    rows: Vec<Vec<String>>,
    delimiter: u8,
}

impl CsvAdapter {
    /// Build an adapter for `path`.
    pub fn new(path: &Path) -> Result<Self> {
        let delimiter = if path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| value.eq_ignore_ascii_case("tsv"))
            .unwrap_or(false)
        {
            b'\t'
        } else {
            b','
        };
        Ok(Self {
            path: path.to_path_buf(),
            rows: Vec::new(),
            delimiter,
        })
    }

    fn parse_id(segment_id: &str) -> Option<(usize, usize)> {
        let rest = segment_id.strip_prefix('r')?;
        let (row, column) = rest.split_once('c')?;
        Some((row.parse().ok()?, column.parse().ok()?))
    }
}

impl DocumentAdapter for CsvAdapter {
    fn format_name(&self) -> &'static str {
        "csv"
    }

    fn open(&mut self) -> Result<()> {
        let bytes = std::fs::read(&self.path)?;
        let text = String::from_utf8(bytes).map_err(|_| RedactifyError::CorruptedDocument)?;

        // An unterminated quoted field silently swallows the rest of the file
        // in most CSV readers. The row structure would be gone, so the file is
        // rejected instead of redacted as "cells".
        let mut in_quotes = false;
        let mut chars = text.chars().peekable();
        while let Some(character) = chars.next() {
            if character == '"' {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    continue;
                }
                in_quotes = !in_quotes;
            }
        }
        if in_quotes {
            return Err(RedactifyError::CorruptedDocument);
        }

        let mut reader = csv::ReaderBuilder::new()
            .delimiter(self.delimiter)
            .flexible(true)
            // A CSV document's first row is data, not a header. Without this
            // the reader would silently drop it, changing the row count and
            // shifting every subsequent row index.
            .has_headers(false)
            .from_reader(text.as_bytes());

        self.rows = reader
            .records()
            .map(|record| {
                record
                    .map(|row| row.iter().map(|field| field.to_string()).collect())
                    .map_err(|_| RedactifyError::CorruptedDocument)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        let mut segments = Vec::new();
        for (row_index, row) in self.rows.iter().enumerate() {
            for (column_index, value) in row.iter().enumerate() {
                if value.is_empty() {
                    continue;
                }
                segments.push(ContentSegment {
                    segment_id: format!("r{row_index}c{column_index}"),
                    content: value.clone(),
                    location: DocumentLocation::Spreadsheet {
                        sheet: String::new(),
                        cell: format!("{row_index}:{column_index}"),
                    },
                    segment_type: "csv_cell".to_string(),
                });
            }
        }
        segments
    }

    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        let (row, column) = Self::parse_id(segment_id).ok_or(RedactifyError::InvalidDocument)?;
        let cell = self
            .rows
            .get_mut(row)
            .and_then(|row| row.get_mut(column))
            .ok_or(RedactifyError::InvalidDocument)?;
        *cell = new_content.to_string();
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        // A CSV carries no metadata container.
        Ok(())
    }

    /// No metadata fields exist, so enumerating zero is complete (TRD
    /// section 57, input (2)).
    fn metadata_inspectable(&self) -> bool {
        true
    }

    /// A CSV is not a container, so there are no decoded objects to scan.
    fn raw_content_inspectable(&self) -> bool {
        true
    }

    fn save(&self, destination: &Path) -> Result<()> {
        super::ensure_parent_dir(destination)?;
        let mut writer = csv::WriterBuilder::new()
            .delimiter(self.delimiter)
            .from_path(destination)
            .map_err(|_| RedactifyError::IoError)?;
        for row in &self.rows {
            writer
                .write_record(row)
                .map_err(|_| RedactifyError::IoError)?;
        }
        writer.flush().map_err(|_| RedactifyError::IoError)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_row_and_column_structure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.csv");
        std::fs::write(&path, "Name,SSN\nJohn,123-45-6789\nJane,987-65-4321\n").unwrap();

        let mut adapter = CsvAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        assert_eq!(adapter.rows.len(), 3);

        adapter.replace_segment("r1c1", "REDACTED").unwrap();
        let out = dir.path().join("b.csv");
        adapter.save(&out).unwrap();

        let written = std::fs::read_to_string(&out).unwrap();
        assert!(written.contains("REDACTED"));
        assert!(written.contains("987-65-4321"));

        let mut reopened = CsvAdapter::new(&out).unwrap();
        reopened.open().unwrap();
        assert_eq!(reopened.rows.len(), 3);
        assert_eq!(reopened.rows[1].len(), 2);
    }

    #[test]
    fn unterminated_quote_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.csv");
        std::fs::write(&path, "\"unclosed,field\nvalue,value\n").unwrap();
        let mut adapter = CsvAdapter::new(&path).unwrap();
        assert!(adapter.open().is_err());
    }
}
