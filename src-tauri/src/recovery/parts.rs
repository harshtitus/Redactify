//! Original package parts kept for restoration (TRD section 43.4).
//!
//! A reversible job on a ZIP-based document (DOCX, PPTX, XLSX) changes two
//! kinds of part that the text restore cannot rebuild:
//!
//! * **images** OCR found a rule match in, which are pixel-redacted
//!   (`*/media/*`, P2), and
//! * **document properties** the job clears (`docProps/*`, P3).
//!
//! A painted scanned PDF page is covered too: the whole original document is
//! kept as one part ([`WHOLE_DOCUMENT`]).
//!
//! The original bytes of every such part are recorded here and travel ONLY
//! inside the encrypted, authenticated recovery payload. On restore each part is
//! written back, but only when the document being restored still holds exactly
//! what redaction wrote there (its SHA-256 is recorded); a part changed since,
//! for example by an external AI tool, is left alone and reported.

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{RedactifyError, Result};

/// One package part as it was before redaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalPart {
    /// The member name inside the package, e.g. `word/media/image2.jpeg`.
    pub name: String,
    /// What redaction left there: the SHA-256 of the redacted member, or the
    /// empty string when redaction removed the member.
    pub redacted_sha256: String,
    /// The original member bytes (base64 in the payload JSON).
    #[serde(with = "base64_bytes")]
    pub original: Vec<u8>,
}

/// The part name under which a job that painted a scanned PDF page keeps the
/// whole original document (TRD 43.4). A painted page cannot be rebuilt from the
/// matched text, so exact restoration writes these bytes back.
pub const WHOLE_DOCUMENT: &str = "original-document";

/// The whole original of `input`, recorded against the redacted `output`.
pub fn whole_document(input: &Path, output: &Path) -> Result<OriginalPart> {
    Ok(OriginalPart {
        name: WHOLE_DOCUMENT.to_string(),
        redacted_sha256: crate::recovery::hash_file(output)?,
        original: std::fs::read(input)?,
    })
}

/// Write a recorded whole original to `destination`, only when its bytes are
/// the original the container describes. A temporary file is renamed into
/// place, so a failure leaves nothing half-written.
pub fn write_whole_document(
    part: &OriginalPart,
    original_sha256: &str,
    destination: &Path,
) -> Result<()> {
    if sha256_hex(&part.original) != original_sha256 {
        return Err(RedactifyError::RecoveryHashMismatch);
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temporary = destination.as_os_str().to_owned();
    temporary.push(".restore-tmp");
    let temporary = std::path::PathBuf::from(temporary);
    std::fs::write(&temporary, &part.original)
        .and_then(|()| std::fs::rename(&temporary, destination))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })?;
    Ok(())
}

/// What kind of part this is, for the restore report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Image,
    DocumentProperties,
}

impl OriginalPart {
    /// Whether this part is an image or a document-properties part (TRD 43.4).
    pub fn kind(&self) -> PartKind {
        if is_properties_part(&self.name) {
            PartKind::DocumentProperties
        } else {
            PartKind::Image
        }
    }
}

/// The outcome of writing recorded parts back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartsOutcome {
    pub images_restored: usize,
    pub properties_restored: usize,
    /// Parts left as they were because the document no longer held what
    /// redaction wrote there.
    pub images_not_restored: usize,
    pub properties_not_restored: usize,
}

fn is_properties_part(name: &str) -> bool {
    name.starts_with("docProps/")
}

fn is_media_part(name: &str) -> bool {
    name.contains("/media/")
}

/// Whether a member is one this module records: an image or a properties part.
pub fn is_recorded_kind(name: &str) -> bool {
    is_properties_part(name) || is_media_part(name)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Every member of a ZIP package, by name, in archive order.
fn members(path: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let file = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| RedactifyError::CorruptedDocument)?;
    crate::formats::check_member_count(archive.len())?;
    let mut out = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        let name = entry
            .name()
            .map_err(|_| RedactifyError::CorruptedDocument)?
            .to_string();
        let bytes = crate::formats::read_member_bounded(&mut entry)?;
        out.push((name, bytes));
    }
    Ok(out)
}

/// Whether a path names a ZIP-based document this module handles.
pub fn applies_to(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("docx" | "pptx" | "xlsx")
    )
}

/// The images and properties parts redaction changed or removed, with their
/// original bytes. Empty for a format this module does not handle.
pub fn changed_parts(input: &Path, output: &Path) -> Result<Vec<OriginalPart>> {
    if !applies_to(input) {
        return Ok(Vec::new());
    }
    let before = members(input)?;
    let after = members(output)?;
    let mut parts = Vec::new();
    for (name, original) in before {
        if !is_recorded_kind(&name) {
            continue;
        }
        let redacted = after
            .iter()
            .find(|(other, _)| other == &name)
            .map(|(_, b)| b);
        match redacted {
            Some(bytes) if bytes == &original => {}
            Some(bytes) => parts.push(OriginalPart {
                name,
                redacted_sha256: sha256_hex(bytes),
                original,
            }),
            None => parts.push(OriginalPart {
                name,
                redacted_sha256: String::new(),
                original,
            }),
        }
    }
    Ok(parts)
}

/// Write recorded parts back into `document` (a restored output), in place.
///
/// A part is written only when the member there is still exactly what
/// redaction wrote (or, for a removed member, is still absent). The package is
/// rewritten to a temporary file beside it and renamed over it, so a failure
/// never leaves a half-written document.
pub fn write_back(document: &Path, parts: &[OriginalPart]) -> Result<PartsOutcome> {
    let mut outcome = PartsOutcome::default();
    if parts.is_empty() || !applies_to(document) {
        return Ok(outcome);
    }
    let mut current = members(document)?;
    let mut changed = false;
    for part in parts {
        let position = current.iter().position(|(name, _)| name == &part.name);
        let still_redacted = match position {
            Some(index) => sha256_hex(&current[index].1) == part.redacted_sha256,
            None => part.redacted_sha256.is_empty(),
        };
        let restored = if still_redacted {
            match position {
                Some(index) => current[index].1 = part.original.clone(),
                None => current.push((part.name.clone(), part.original.clone())),
            }
            changed = true;
            true
        } else {
            false
        };
        match (part.kind(), restored) {
            (PartKind::Image, true) => outcome.images_restored += 1,
            (PartKind::Image, false) => outcome.images_not_restored += 1,
            (PartKind::DocumentProperties, true) => outcome.properties_restored += 1,
            (PartKind::DocumentProperties, false) => outcome.properties_not_restored += 1,
        }
    }
    if !changed {
        return Ok(outcome);
    }

    let temporary = document.with_extension(format!(
        "{}.parts-tmp",
        document
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("zip")
    ));
    {
        let file = std::fs::File::create(&temporary)?;
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in &current {
            writer
                .start_file(name.as_str(), options)
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            writer.write_all(bytes)?;
        }
        writer
            .finish()
            .map_err(|_| RedactifyError::CorruptedDocument)?;
    }
    std::fs::rename(&temporary, document).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })?;
    Ok(outcome)
}

/// Standard base64 (RFC 4648, with padding) for the payload JSON. Not a
/// cryptographic primitive: it only carries the bytes as text inside the
/// payload, which is itself encrypted and authenticated.
pub mod base64_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    /// Encode bytes as standard base64 with padding.
    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            out.push(ALPHABET[(n >> 18) as usize & 63] as char);
            out.push(ALPHABET[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 {
                ALPHABET[(n >> 6) as usize & 63] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                ALPHABET[n as usize & 63] as char
            } else {
                '='
            });
        }
        out
    }

    /// Decode standard base64. `None` if the text is not valid.
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let bytes = text.as_bytes();
        if !bytes.len().is_multiple_of(4) {
            return None;
        }
        let value =
            |c: u8| -> Option<u32> { ALPHABET.iter().position(|&a| a == c).map(|p| p as u32) };
        let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
        for (index, chunk) in bytes.chunks(4).enumerate() {
            let last = index + 1 == bytes.len() / 4;
            let padding = chunk.iter().rev().take_while(|&&c| c == b'=').count();
            if padding > 2 || (padding > 0 && !last) {
                return None;
            }
            let mut n = 0u32;
            for (position, &c) in chunk.iter().enumerate() {
                let digit = if position >= 4 - padding {
                    0
                } else {
                    value(c)?
                };
                n = (n << 6) | digit;
            }
            out.push((n >> 16) as u8);
            if padding < 2 {
                out.push((n >> 8) as u8);
            }
            if padding < 1 {
                out.push(n as u8);
            }
        }
        Some(out)
    }

    /// Serde serializer: bytes as a base64 string.
    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode(bytes))
    }

    /// Serde deserializer for a base64 string.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        decode(&text).ok_or_else(|| serde::de::Error::custom("invalid base64"))
    }
}

/// TRD 53 (DEV-3): wipe the original value when this is dropped. The
/// allocator may still hold an earlier copy, so this narrows retention; it
/// does not promise erasure (53).
impl Drop for OriginalPart {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.original.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// RFC 4648 section 10 test vectors.
    #[test]
    fn base64_matches_rfc4648_vectors() {
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (plain, encoded) in vectors {
            assert_eq!(base64_bytes::encode(plain.as_bytes()), encoded);
            assert_eq!(
                base64_bytes::decode(encoded).as_deref(),
                Some(plain.as_bytes())
            );
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(base64_bytes::decode(&base64_bytes::encode(&all)), Some(all));
        assert_eq!(base64_bytes::decode("Zm9v!"), None);
        assert_eq!(base64_bytes::decode("Zg==Zm9v"), None);
    }

    fn write_zip(path: &Path, members: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        for (name, bytes) in members {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    fn read_member(path: &Path, name: &str) -> Option<Vec<u8>> {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut entry = archive.by_name(name).ok()?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        Some(bytes)
    }

    #[test]
    fn changed_images_and_properties_are_recorded_and_written_back() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("in.docx");
        let output = directory.path().join("out.docx");
        write_zip(
            &input,
            &[
                ("word/document.xml", b"<doc>orig</doc>"),
                ("word/media/image1.png", b"IMAGE-ONE"),
                ("word/media/image2.png", b"IMAGE-TWO-SECRET"),
                ("docProps/core.xml", b"<creator>Secret Author</creator>"),
                ("docProps/custom.xml", b"<p>secret</p>"),
            ],
        );
        write_zip(
            &output,
            &[
                ("word/document.xml", b"<doc>[TAG]</doc>"),
                ("word/media/image1.png", b"IMAGE-ONE"),
                ("word/media/image2.png", b"IMAGE-TWO-BLACKED"),
                ("docProps/core.xml", b"<creator></creator>"),
            ],
        );

        let parts = changed_parts(&input, &output).unwrap();
        let names: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "word/media/image2.png",
                "docProps/core.xml",
                "docProps/custom.xml"
            ]
        );
        assert_eq!(
            parts[2].redacted_sha256, "",
            "a removed member is recorded as absent"
        );

        // The payload carries the parts through JSON and back unchanged.
        let json = serde_json::to_string(&parts).unwrap();
        assert!(
            !json.contains("SECRET"),
            "bytes travel as base64, not as text"
        );
        let back: Vec<OriginalPart> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, parts);

        let outcome = write_back(&output, &back).unwrap();
        assert_eq!(
            outcome,
            PartsOutcome {
                images_restored: 1,
                properties_restored: 2,
                images_not_restored: 0,
                properties_not_restored: 0,
            }
        );
        assert_eq!(
            read_member(&output, "word/media/image2.png").unwrap(),
            b"IMAGE-TWO-SECRET"
        );
        assert_eq!(
            read_member(&output, "docProps/core.xml").unwrap(),
            b"<creator>Secret Author</creator>"
        );
        assert_eq!(
            read_member(&output, "docProps/custom.xml").unwrap(),
            b"<p>secret</p>"
        );
        // Untouched members are untouched.
        assert_eq!(
            read_member(&output, "word/document.xml").unwrap(),
            b"<doc>[TAG]</doc>"
        );
        assert_eq!(
            read_member(&output, "word/media/image1.png").unwrap(),
            b"IMAGE-ONE"
        );
    }

    #[test]
    fn a_part_changed_after_redaction_is_left_alone_and_reported() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("in.docx");
        let output = directory.path().join("out.docx");
        write_zip(&input, &[("word/media/image2.png", b"ORIGINAL")]);
        write_zip(&output, &[("word/media/image2.png", b"BLACKED")]);
        let parts = changed_parts(&input, &output).unwrap();

        // An external tool replaced the image after redaction.
        write_zip(&output, &[("word/media/image2.png", b"EDITED-BY-AI")]);
        let outcome = write_back(&output, &parts).unwrap();
        assert_eq!(outcome.images_restored, 0);
        assert_eq!(outcome.images_not_restored, 1);
        assert_eq!(
            read_member(&output, "word/media/image2.png").unwrap(),
            b"EDITED-BY-AI"
        );
    }

    #[test]
    fn other_formats_are_not_handled() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("in.txt");
        std::fs::write(&input, "x").unwrap();
        assert!(changed_parts(&input, &input).unwrap().is_empty());
    }
}
