//! The in-document provenance marker (TRD 1.4 sections 44.3 and 48.5.2;
//! DEF-14).
//!
//! A rehydration-capable job writes its 256-bit job nonce into the output, so
//! a returned document can be matched to its recovery file:
//!
//! * DOCX, PPTX, XLSX and XLSM: a custom document property `redactify-job` (`docProps/custom.xml`);
//! * TXT: a final line `redactify-job:<nonce>`;
//! * Markdown and HTML (`.md`, `.markdown`, `.html`, `.htm`): a final line `<!-- redactify-job:<nonce> -->`;
//! * CSV and JSON: no marker, because any line added changes the data
//!   (a row, or invalid JSON). The job nonce and tag set still apply.
//!
//! The nonce is random and names no value. The TXT and Markdown forms are
//! visible to the external tool, which may change or drop them; an absent
//! marker is not an error. A marker that names a different job blocks the
//! rehydration. A restore removes the marker from its output.

use std::io::Write;
use std::path::Path;

use crate::error::{RedactifyError, Result};

/// The custom document property that holds the job nonce (TRD 44.3).
pub const PROPERTY: &str = "redactify-job";
const TEXT_PREFIX: &str = "redactify-job:";
const CUSTOM_PART: &str = "docProps/custom.xml";
const CUSTOM_TYPE: &str = "application/vnd.openxmlformats-officedocument.custom-properties+xml";
const CUSTOM_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
const VT_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const FMTID: &str = "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}";

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// A nonce is hex only; anything else is not a marker this tool wrote.
fn is_nonce(text: &str) -> bool {
    !text.is_empty() && text.len() <= 128 && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// Write the marker into an output in a rated format. Other formats are left
/// alone (they are never rehydration-capable, TRD 37.5).
pub fn write(path: &Path, nonce: &str) -> Result<()> {
    if !is_nonce(nonce) {
        return Err(RedactifyError::EncryptionError);
    }
    match extension(path).as_str() {
        "txt" => append_line(path, &format!("{TEXT_PREFIX}{nonce}")),
        "md" | "markdown" | "html" | "htm" => {
            append_line(path, &format!("<!-- {TEXT_PREFIX}{nonce} -->"))
        }
        // DOCX, PPTX and XLSX are all OOXML packages: one custom property (TRD 37.5).
        "docx" | "pptx" | "xlsx" | "xlsm" => write_docx(path, nonce),
        _ => Ok(()),
    }
}

/// The nonce a document carries, if it carries one.
pub fn read(path: &Path) -> Result<Option<String>> {
    match extension(path).as_str() {
        "txt" | "md" | "markdown" | "html" | "htm" => {
            let text =
                std::fs::read_to_string(path).map_err(|_| RedactifyError::InvalidDocument)?;
            Ok(text.lines().rev().find_map(text_marker))
        }
        "docx" | "pptx" | "xlsx" | "xlsm" => read_docx(path),
        _ => Ok(None),
    }
}

/// Remove the marker from a restored document.
pub fn strip(path: &Path) -> Result<()> {
    match extension(path).as_str() {
        "txt" | "md" | "markdown" | "html" | "htm" => {
            let text = std::fs::read_to_string(path).map_err(|_| RedactifyError::IoError)?;
            let Some(line) = text.lines().rev().find(|line| text_marker(line).is_some()) else {
                return Ok(());
            };
            // Undo exactly what `append_line` added, so the restored document
            // is byte-for-byte the original.
            let out = ["\r\n", "\n"]
                .iter()
                .find_map(|nl| {
                    let trailing = format!("{line}{nl}");
                    if let Some(before) = text.strip_suffix(&trailing) {
                        if before.is_empty() || before.ends_with('\n') {
                            return Some(before.to_string());
                        }
                    }
                    text.strip_suffix(&format!("{nl}{line}"))
                        .map(str::to_string)
                })
                .unwrap_or_else(|| {
                    // Moved by the external tool: drop the line wherever it is.
                    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
                    let mut kept: Vec<&str> =
                        text.lines().filter(|l| text_marker(l).is_none()).collect();
                    let mut joined = kept.join(newline);
                    if text.ends_with('\n') && !kept.is_empty() {
                        joined.push_str(newline);
                    }
                    kept.clear();
                    joined
                });
            std::fs::write(path, out).map_err(|_| RedactifyError::IoError)
        }
        "docx" | "pptx" | "xlsx" | "xlsm" => strip_docx(path),
        _ => Ok(()),
    }
}

fn text_marker(line: &str) -> Option<String> {
    let line = line.trim();
    let inner = line
        .strip_prefix("<!--")
        .and_then(|rest| rest.strip_suffix("-->"))
        .map(str::trim)
        .unwrap_or(line);
    inner
        .strip_prefix(TEXT_PREFIX)
        .map(str::trim)
        .filter(|n| is_nonce(n))
        .map(str::to_string)
}

fn append_line(path: &Path, line: &str) -> Result<()> {
    let text = std::fs::read_to_string(path).map_err(|_| RedactifyError::IoError)?;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // Reversible by `strip`: after a final newline the footer is the line and
    // a newline; otherwise a newline and the line, with nothing after it.
    let mut out = text;
    if out.is_empty() || out.ends_with('\n') {
        out.push_str(line);
        out.push_str(newline);
    } else {
        out.push_str(newline);
        out.push_str(line);
    }
    std::fs::write(path, out).map_err(|_| RedactifyError::IoError)
}

// ---- DOCX ----

fn members(path: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let file = std::fs::File::open(path).map_err(|_| RedactifyError::InvalidDocument)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| RedactifyError::CorruptedDocument)?;
    let mut out = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        let name = entry
            .name()
            .map_err(|_| RedactifyError::CorruptedDocument)?
            .to_string();
        // Bounded (F56): every member is decompressed here, so a bomb must
        // stop at the limit instead of exhausting memory.
        let bytes = crate::formats::read_member_bounded(&mut entry)?;
        out.push((name, bytes));
    }
    Ok(out)
}

fn write_members(path: &Path, members: &[(String, Vec<u8>)]) -> Result<()> {
    let temporary = path.with_extension("docx.marker-partial");
    {
        let file = std::fs::File::create(&temporary).map_err(|_| RedactifyError::IoError)?;
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in members {
            writer
                .start_file(name.as_str(), options)
                .map_err(|_| RedactifyError::IoError)?;
            writer
                .write_all(bytes)
                .map_err(|_| RedactifyError::IoError)?;
        }
        writer.finish().map_err(|_| RedactifyError::IoError)?;
    }
    std::fs::rename(&temporary, path).map_err(|_| {
        let _ = std::fs::remove_file(&temporary);
        RedactifyError::IoError
    })
}

fn property_xml(nonce: &str, pid: usize) -> String {
    format!(
        "<property fmtid=\"{FMTID}\" pid=\"{pid}\" name=\"{PROPERTY}\"><vt:lpwstr>{nonce}</vt:lpwstr></property>"
    )
}

fn write_docx(path: &Path, nonce: &str) -> Result<()> {
    let mut parts = members(path)?;
    let custom = parts.iter().position(|(name, _)| name == CUSTOM_PART);
    match custom {
        Some(index) => {
            let xml = String::from_utf8(parts[index].1.clone())
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            let xml = remove_property(&xml);
            let pid = xml.matches("<property").count() + 2;
            let xml = xml.replacen(
                "</Properties>",
                &format!("{}</Properties>", property_xml(nonce, pid)),
                1,
            );
            parts[index].1 = xml.into_bytes();
        }
        None => {
            let xml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:vt=\"{VT_NS}\">{}</Properties>",
                property_xml(nonce, 2)
            );
            parts.push((CUSTOM_PART.to_string(), xml.into_bytes()));
            for (name, bytes) in parts.iter_mut() {
                if name == "[Content_Types].xml" {
                    let text = String::from_utf8_lossy(bytes).to_string();
                    if !text.contains("/docProps/custom.xml") {
                        *bytes = text
                            .replacen(
                                "</Types>",
                                &format!("<Override PartName=\"/docProps/custom.xml\" ContentType=\"{CUSTOM_TYPE}\"/></Types>"),
                                1,
                            )
                            .into_bytes();
                    }
                }
            }
            match parts.iter_mut().find(|(name, _)| name == "_rels/.rels") {
                Some((_, bytes)) => {
                    let text = String::from_utf8_lossy(bytes).to_string();
                    if !text.contains("docProps/custom.xml") {
                        *bytes = text
                            .replacen(
                                "</Relationships>",
                                &format!("<Relationship Id=\"rIdRedactifyJob\" Type=\"{CUSTOM_REL}\" Target=\"docProps/custom.xml\"/></Relationships>"),
                                1,
                            )
                            .into_bytes();
                    }
                }
                None => parts.push((
                    "_rels/.rels".to_string(),
                    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdRedactifyJob\" Type=\"{CUSTOM_REL}\" Target=\"docProps/custom.xml\"/></Relationships>").into_bytes(),
                )),
            }
        }
    }
    write_members(path, &parts)
}

fn read_docx(path: &Path) -> Result<Option<String>> {
    let parts = members(path)?;
    let Some((_, bytes)) = parts.iter().find(|(name, _)| name == CUSTOM_PART) else {
        return Ok(None);
    };
    let xml = String::from_utf8_lossy(bytes);
    let Some(at) = xml.find(&format!("name=\"{PROPERTY}\"")) else {
        return Ok(None);
    };
    let rest = &xml[at..];
    let value = rest
        .find("<vt:lpwstr>")
        .and_then(|start| {
            let from = start + "<vt:lpwstr>".len();
            rest[from..]
                .find("</vt:lpwstr>")
                .map(|end| rest[from..from + end].trim().to_string())
        })
        .filter(|value| is_nonce(value));
    Ok(value)
}

/// `xml` without this tool's property element.
fn remove_property(xml: &str) -> String {
    let needle = format!("name=\"{PROPERTY}\"");
    let Some(at) = xml.find(&needle) else {
        return xml.to_string();
    };
    let Some(start) = xml[..at].rfind("<property") else {
        return xml.to_string();
    };
    let Some(end) = xml[at..].find("</property>") else {
        return xml.to_string();
    };
    format!(
        "{}{}",
        &xml[..start],
        &xml[at + end + "</property>".len()..]
    )
}

fn strip_docx(path: &Path) -> Result<()> {
    let mut parts = members(path)?;
    let Some(index) = parts.iter().position(|(name, _)| name == CUSTOM_PART) else {
        return Ok(());
    };
    let xml = String::from_utf8_lossy(&parts[index].1).to_string();
    let stripped = remove_property(&xml);
    if stripped == xml {
        return Ok(());
    }
    parts[index].1 = stripped.into_bytes();
    write_members(path, &parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn docx(path: &Path) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        writer.start_file("[Content_Types].xml", options).unwrap();
        writer
            .write_all(b"<?xml version=\"1.0\"?><Types></Types>")
            .unwrap();
        writer.start_file("word/document.xml", options).unwrap();
        writer
            .write_all(
                b"<w:document><w:body><w:p><w:r><w:t>Hi</w:t></w:r></w:p></w:body></w:document>",
            )
            .unwrap();
        writer.finish().unwrap();
    }

    #[test]
    fn txt_and_markdown_round_trip_and_strip() {
        let dir = tempfile::tempdir().unwrap();
        for (name, line) in [
            ("a.txt", format!("redactify-job:{NONCE}")),
            ("a.md", format!("<!-- redactify-job:{NONCE} -->")),
        ] {
            let path = dir.path().join(name);
            for original in [
                "Body [RDT-NAME-0001].\n",
                "Body [RDT-NAME-0001].",
                "a\r\nb\r\n",
                "",
            ] {
                std::fs::write(&path, original).unwrap();
                write(&path, NONCE).unwrap();
                assert!(std::fs::read_to_string(&path).unwrap().contains(&line));
                assert_eq!(read(&path).unwrap().as_deref(), Some(NONCE));
                strip(&path).unwrap();
                assert_eq!(
                    std::fs::read_to_string(&path).unwrap(),
                    original,
                    "byte-exact for {original:?}"
                );
                assert_eq!(read(&path).unwrap(), None);
            }
        }
    }

    #[test]
    fn docx_round_trips_as_a_custom_property_and_strips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.docx");
        docx(&path);
        write(&path, NONCE).unwrap();
        assert_eq!(read(&path).unwrap().as_deref(), Some(NONCE));
        let parts = members(&path).unwrap();
        let types = String::from_utf8_lossy(
            &parts
                .iter()
                .find(|(n, _)| n == "[Content_Types].xml")
                .unwrap()
                .1,
        )
        .to_string();
        assert!(types.contains("/docProps/custom.xml"));
        assert!(parts
            .iter()
            .any(|(n, b)| n == "_rels/.rels"
                && String::from_utf8_lossy(b).contains("custom-properties")));
        strip(&path).unwrap();
        assert_eq!(read(&path).unwrap(), None);
    }

    #[test]
    fn a_non_hex_line_is_not_a_marker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "redactify-job: Ana Lima\n").unwrap();
        assert_eq!(read(&path).unwrap(), None);
        assert!(write(&path, "not hex").is_err());
    }
}
