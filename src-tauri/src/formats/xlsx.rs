//! XLSX adapter (TRD section 31).
//!
//! Supports worksheets, shared strings, inline strings, comments, hidden
//! sheets and workbook metadata. Hidden sheets are processed like visible
//! ones: "hidden" is a view setting, not a protection, so a value on a hidden
//! sheet would otherwise survive sanitisation.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter, UnsupportedContent};
use crate::models::DocumentLocation;

/// Adapter for `.xlsx` and `.xlsm` files.
pub struct XlsxAdapter {
    path: PathBuf,
    /// part name -> XML
    parts: HashMap<String, String>,
    segments: Vec<ContentSegment>,
    /// segment_id -> (part name, byte range)
    locations: HashMap<String, String>,
    formula_touched: bool,
    /// Archive members that are neither XML nor relationships: charts,
    /// pivot caches, embedded objects, media.
    binary_parts: Vec<String>,
}

impl XlsxAdapter {
    /// Build an adapter for `path`.
    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            parts: HashMap::new(),
            segments: Vec::new(),
            locations: HashMap::new(),
            formula_touched: false,
            binary_parts: Vec::new(),
        })
    }

    /// The searchable strings of a worksheet, shared-strings or comments
    /// part, one entry per `<t>` or `<v>` node in document order.
    ///
    /// The entry index is the node index, as segment ids and recovery files
    /// record it. The runs of one rich-text string (`<si>`, `<is>` or a
    /// comment's `<text>`) are one string held by its first node, so a value
    /// split by formatting is still found; the other nodes of the string are
    /// `None`. So are a phonetic hint (`<rPh>`) and a `<v>` that is an index
    /// into the shared strings (`t="s"`), which is a number, not text
    /// (audit 2026-12-22, fault 7).
    fn text_nodes(xml: &str) -> Vec<Option<XlsxString>> {
        let mut raw: Vec<(usize, usize, bool)> = Vec::new();
        for tag in ["<t>", "<t ", "<v>"] {
            let mut cursor = 0;
            while let Some(open) = xml[cursor..].find(tag) {
                let open = cursor + open;
                let Some(gt) = xml[open..].find('>') else {
                    break;
                };
                let body_start = open + gt + 1;
                let close = if tag.starts_with("<t") {
                    "</t>"
                } else {
                    "</v>"
                };
                let Some(end) = xml[body_start..].find(close) else {
                    break;
                };
                raw.push((body_start, body_start + end, tag == "<v>"));
                cursor = body_start + end;
            }
        }
        raw.sort_by_key(|(start, _, _)| *start);

        let mut out: Vec<Option<XlsxString>> = Vec::with_capacity(raw.len());
        // The container of the string being built and its entry index.
        let mut open_string: Option<(usize, usize)> = None;
        for (start, end, is_value) in raw {
            let text = super::unescape_xml_text(&xml[start..end]);
            if is_value {
                open_string = None;
                let cell = cell_open_tag(xml, start);
                let shared_index =
                    cell.is_some_and(|(from, to)| xml[from..to].contains(" t=\"s\""));
                out.push((!shared_index).then(|| XlsxString {
                    ranges: vec![(start, end)],
                    text,
                    value_cell: cell,
                }));
                continue;
            }
            if inside(xml, start, "<rPh", "</rPh>") {
                out.push(None);
                continue;
            }
            let container = ["<si>", "<si ", "<is>", "<text>"]
                .iter()
                .filter_map(|tag| xml[..start].rfind(tag))
                .max();
            match (container, open_string) {
                (Some(container), Some((current, entry))) if container == current => {
                    if let Some(Some(string)) = out.get_mut(entry) {
                        string.ranges.push((start, end));
                        string.text.push_str(&text);
                    }
                    out.push(None);
                }
                _ => {
                    open_string = container.map(|container| (container, out.len()));
                    out.push(Some(XlsxString {
                        ranges: vec![(start, end)],
                        text,
                        value_cell: None,
                    }));
                }
            }
        }
        out
    }

    /// Keep the segment list in step with what was written.
    fn record(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        if let Some(segment) = self
            .segments
            .iter_mut()
            .find(|segment| segment.segment_id == segment_id)
        {
            segment.content = new_content.to_string();
        }
        Ok(())
    }
}

/// One searchable string of a spreadsheet part.
#[derive(Debug, Clone)]
struct XlsxString {
    /// The byte range of each text node the string is made of.
    ranges: Vec<(usize, usize)>,
    /// The decoded text of all its nodes, joined.
    text: String,
    /// For a cell's `<v>`: the byte range of the cell's opening `<c ...>` tag.
    value_cell: Option<(usize, usize)>,
}

/// The opening `<c ...>` tag of the cell a `<v>` body at `at` belongs to.
fn cell_open_tag(xml: &str, at: usize) -> Option<(usize, usize)> {
    let from = xml[..at].rfind("<c ").or_else(|| xml[..at].rfind("<c>"))?;
    if xml[from..at].contains("</c>") {
        return None;
    }
    let to = from + xml[from..].find('>')? + 1;
    Some((from, to))
}

/// Whether `at` is inside an `open` ... `close` element.
fn inside(xml: &str, at: usize, open: &str, close: &str) -> bool {
    match (xml[..at].rfind(open), xml[..at].rfind(close)) {
        (Some(o), Some(c)) => o > c,
        (Some(_), None) => true,
        _ => false,
    }
}

impl DocumentAdapter for XlsxAdapter {
    fn format_name(&self) -> &'static str {
        "xlsx"
    }

    fn open(&mut self) -> Result<()> {
        let file = std::fs::File::open(&self.path)?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|_| RedactifyError::CorruptedDocument)?;

        // A member-count flood is refused before any member is opened.
        super::check_member_count(archive.len())?;

        if archive.by_name("[Content_Types].xml").is_err()
            || archive.by_name("xl/workbook.xml").is_err()
        {
            return Err(RedactifyError::CorruptedDocument);
        }

        // Record the members no text extraction reaches, so the adapter can
        // report them as uninspected instead of staying silent about them.
        self.binary_parts = super::zip_non_text_members(&self.path);

        let names: Vec<String> = (0..archive.len())
            .filter_map(|index| {
                archive
                    .by_index(index)
                    .ok()
                    .and_then(|entry| entry.name().ok().map(|name| name.to_string()))
            })
            .filter(|name| {
                name.starts_with("xl/worksheets/")
                    || name == "xl/sharedStrings.xml"
                    || name.starts_with("xl/comments")
                    || name.starts_with("xl/chartsheets/")
            })
            .collect();

        for name in names {
            let Ok(mut entry) = archive.by_name(&name) else {
                continue;
            };
            // Bounded read: a part whose decompressed size exceeds the
            // resource limit is a decompression attack, not a document.
            let bytes = super::read_member_bounded(&mut entry)?;
            let buffer = String::from_utf8(bytes).map_err(|_| RedactifyError::CorruptedDocument)?;

            let nodes = Self::text_nodes(&buffer);
            for (index, node) in nodes.into_iter().enumerate() {
                let Some(XlsxString { text, .. }) = node else {
                    continue;
                };
                if text.is_empty() {
                    continue;
                }
                let segment_id = format!("{name}#{index}");
                self.segments.push(ContentSegment {
                    segment_id: segment_id.clone(),
                    content: text,
                    location: DocumentLocation::Spreadsheet {
                        sheet: name.clone(),
                        cell: index.to_string(),
                    },
                    segment_type: "xlsx_cell".to_string(),
                });
                self.locations.insert(segment_id, name.clone());
            }
            self.parts.insert(name, buffer);
        }

        if self.parts.is_empty() {
            return Err(RedactifyError::CorruptedDocument);
        }
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        self.segments.clone()
    }

    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        let part_name = self
            .locations
            .get(segment_id)
            .ok_or(RedactifyError::InvalidDocument)?
            .clone();

        // Re-locate the node, because earlier replacements in the same part
        // shift later offsets.
        let index: usize = segment_id
            .rsplit_once('#')
            .and_then(|(_, value)| value.parse().ok())
            .ok_or(RedactifyError::InvalidDocument)?;

        let xml = self
            .parts
            .get_mut(&part_name)
            .ok_or(RedactifyError::InvalidDocument)?;
        let nodes = Self::text_nodes(xml);
        let string = nodes
            .get(index)
            .cloned()
            .flatten()
            .ok_or(RedactifyError::InvalidDocument)?;

        if string.text.starts_with('=') {
            self.formula_touched = true;
        }

        let escaped = super::escape_xml_text(new_content);
        // A number cell that now holds text becomes a text cell: a tag in a
        // `<v>` of type `n` makes the workbook invalid (audit fault 7).
        if let Some((cell_from, cell_to)) = string.value_cell {
            let tag = xml[cell_from..cell_to].to_string();
            let numeric = !tag.contains(" t=\"") || tag.contains(" t=\"n\"");
            if numeric && new_content.trim().parse::<f64>().is_err() {
                let (start, end) = string.ranges[0];
                let formula = xml[cell_to..start].contains("<f");
                let kind = if formula { "str" } else { "inlineStr" };
                let body = if formula {
                    format!("<v>{escaped}</v>")
                } else {
                    format!("<is><t xml:space=\"preserve\">{escaped}</t></is>")
                };
                // `<v>` opens 3 bytes before the body and `</v>` is 4 long.
                xml.replace_range(start - 3..end + 4, &body);
                let retyped = if tag.contains(" t=\"n\"") {
                    tag.replacen(" t=\"n\"", &format!(" t=\"{kind}\""), 1)
                } else {
                    tag.replacen("<c", &format!("<c t=\"{kind}\""), 1)
                };
                xml.replace_range(cell_from..cell_to, &retyped);
                return self.record(segment_id, new_content);
            }
        }
        // The whole text goes into the first run; the string's other runs are
        // emptied, so a value split across them is gone from every run.
        for (position, (start, end)) in string.ranges.iter().enumerate().rev() {
            let text = if position == 0 { escaped.as_str() } else { "" };
            xml.replace_range(*start..*end, text);
        }
        // C19: a phonetic reading (<rPh>) spells the original out again, so
        // empty every reading in this string's <si>/<is>. The elements stay so
        // the part remains schema-valid.
        let first = string.ranges[0].0;
        let container = ["<si>", "<si ", "<is>"]
            .iter()
            .filter_map(|tag| xml[..first].rfind(tag))
            .max();
        let close = ["</si>", "</is>"]
            .iter()
            .filter_map(|tag| xml[first..].find(tag))
            .min();
        if let (Some(from), Some(len)) = (container, close) {
            let to = first + len;
            let mut body = xml[from..to].to_string();
            let mut cursor = 0;
            while let Some(at) = body[cursor..].find("<rPh") {
                let start = cursor + at;
                let Some(end) = body[start..].find("</rPh>").map(|e| start + e) else {
                    break;
                };
                let mut reading = body[start..end].to_string();
                super::docx::blank_tag_bodies(&mut reading, "t");
                body.replace_range(start..end, &reading);
                cursor = start + reading.len() + "</rPh>".len();
            }
            xml.replace_range(from..to, &body);
        }
        self.record(segment_id, new_content)
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        let file = std::fs::File::open(&self.path)?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|_| RedactifyError::CorruptedDocument)?;
        for (name, buffer) in super::docx::sanitised_property_parts(&mut archive)? {
            self.parts.insert(name.to_string(), buffer);
        }
        Ok(())
    }

    fn save(&self, destination: &Path) -> Result<()> {
        super::ensure_parent_dir(destination)?;

        let source = std::fs::File::open(&self.path)?;
        let mut archive =
            zip::ZipArchive::new(source).map_err(|_| RedactifyError::CorruptedDocument)?;

        let file = std::fs::File::create(destination)?;
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(
                zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
                    .map_err(|_| RedactifyError::IoError)?,
            );

        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            // zip 9 returns the member name as a Result: a name that cannot
            // be decoded is a malformed archive, not a writable part.
            let name = entry
                .name()
                .map_err(|_| RedactifyError::CorruptedDocument)?
                .to_string();
            let mut contents = Vec::new();
            entry
                .read_to_end(&mut contents)
                .map_err(|_| RedactifyError::IoError)?;
            drop(entry);

            if let Some(replacement) = self.parts.get(&name) {
                contents = replacement.as_bytes().to_vec();
            }

            writer
                .start_file(&name, options)
                .map_err(|_| RedactifyError::IoError)?;
            writer
                .write_all(&contents)
                .map_err(|_| RedactifyError::IoError)?;
        }

        writer.finish().map_err(|_| RedactifyError::IoError)?;
        Ok(())
    }

    fn unsupported_content(&self) -> Vec<UnsupportedContent> {
        let mut warnings = Vec::new();
        // Only the members that actually exist are uninspected; a workbook
        // with no charts, media or embedded objects was inspected in full.
        if !self.binary_parts.is_empty() {
            // One sentence, one count, and the same closing clause as DOCX:
            // `save` copies every member it does not replace, and a non-text
            // member is never in `parts`, so these reach the output verbatim.
            warnings.push(UnsupportedContent::new(
                self.binary_parts.len(),
                format!(
                    "{} package member(s) are not text (charts, pivot caches or embedded objects) \
                     and were not inspected: {:?}. They are carried over to the output unchanged, \
                     because redaction cannot scan them; review them yourself before distributing.",
                    self.binary_parts.len(),
                    self.binary_parts
                ),
            ));
        }
        if self.formula_touched {
            warnings.push(UnsupportedContent::one(
                "A formula was modified. This may change workbook behaviour; review the \
                 affected cells.",
            ));
        }
        warnings
    }

    /// The core properties as they now stand (TRD section 69, input (2)). A
    /// job that sanitised metadata blanked them, so the scan finds nothing; a
    /// job that did not leaves the original values for the rules to find.
    fn metadata_fields(&self) -> Vec<String> {
        let Ok(file) = std::fs::File::open(&self.path) else {
            return Vec::new();
        };
        let Ok(mut archive) = zip::ZipArchive::new(file) else {
            return Vec::new();
        };
        let Ok(mut entry) = archive.by_name("docProps/core.xml") else {
            return Vec::new();
        };
        // Capped like every other member read (C49): a bomb in core.xml must
        // not exhaust memory during verification.
        let Ok(bytes) = super::read_member_bounded(&mut entry) else {
            return Vec::new();
        };
        let Ok(buffer) = String::from_utf8(bytes) else {
            return Vec::new();
        };
        super::ooxml_property_values(
            &buffer,
            &[
                "dc:creator",
                "cp:lastModifiedBy",
                "dc:title",
                "dc:subject",
                "dc:description",
                "cp:keywords",
                "cp:category",
                "dc:identifier",
                "dc:language",
            ],
        )
    }

    fn metadata_inspectable(&self) -> bool {
        true
    }

    /// Whether the comments were inspected (TRD section 29).
    ///
    /// Every `xl/comments*` member is read as a content segment, so its text
    /// passes through the same rules as cell text.
    fn annotations_inspectable(&self) -> bool {
        true
    }

    /// Nothing, deliberately.
    ///
    /// A comment is already a content segment, so returning it here as well
    /// would have verification count one value twice. See the DOCX adapter for
    /// the same reasoning.
    fn annotations_fields(&self) -> Vec<String> {
        Vec::new()
    }

    /// Every member's decompressed bytes (TRD section 69, input (3)): a value
    /// in a property part, a settings part or any other XML member is caught
    /// here even though it is no cell text.
    fn raw_container_bytes(&self) -> Result<Vec<Vec<u8>>> {
        super::zip_member_bytes(&self.path)
    }

    fn raw_content_inspectable(&self) -> bool {
        true
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::io::Write;
    use std::path::Path;

    /// A minimal workbook whose one shared string is `shared_xml` (raw XML text).
    pub(crate) fn write_xlsx(path: &Path, shared_xml: &str) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, body) in [
            ("[Content_Types].xml", "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"></Types>".to_string()),
            ("xl/workbook.xml", "<workbook/>".to_string()),
            ("xl/sharedStrings.xml", format!("<sst><si><t>{shared_xml}</t></si></sst>")),
            ("xl/worksheets/sheet1.xml", "<worksheet><sheetData><row><c t=\"s\"><v>0</v></c></row></sheetData></worksheet>".to_string()),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    }
}

#[cfg(test)]
mod ooxml_entities {
    //! TRD 31: a cell's text is decoded for matching and encoded once on write.
    use super::*;
    use std::io::Read;

    #[test]
    fn redacting_a_string_also_empties_its_phonetic_reading() {
        // C19: <rPh> runs were never searched or rewritten, so a redacted
        // name's phonetic reading stayed in the workbook.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.xlsx");
        test_support::write_xlsx(
            &path,
            "SYNTH Name</t><rPh sb=\"0\" eb=\"5\"><t>SYNTHKANA</t></rPh><t>",
        );
        let mut adapter = XlsxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let cell = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains("SYNTH Name"))
            .unwrap();
        adapter
            .replace_segment(&cell.segment_id, "[RDT-PER-0001]")
            .unwrap();
        let out = dir.path().join("b.xlsx");
        adapter.save(&out).unwrap();
        let xml = shared(&out);
        assert!(!xml.contains("SYNTH"), "{xml}");
        assert!(
            xml.contains("<rPh sb=\"0\" eb=\"5\"><t></t></rPh>"),
            "{xml}"
        );
    }

    fn shared(path: &Path) -> String {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut text = String::new();
        archive
            .by_name("xl/sharedStrings.xml")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    #[test]
    fn an_entity_in_a_cell_is_decoded_for_matching_and_written_back_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.xlsx");
        test_support::write_xlsx(&path, "Smith &amp; Sons &lt;UK&gt; 123");
        let mut adapter = XlsxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let cell = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains("Sons"))
            .unwrap();
        assert_eq!(
            cell.content, "Smith & Sons <UK> 123",
            "the segment is the decoded text"
        );
        adapter
            .replace_segment(&cell.segment_id, "[RDT-ORG-0001] 123")
            .unwrap();
        let out = dir.path().join("b.xlsx");
        adapter.save(&out).unwrap();
        assert!(
            shared(&out).contains("<t>[RDT-ORG-0001] 123</t>"),
            "{}",
            shared(&out)
        );
        let mut again = XlsxAdapter::new(&out).unwrap();
        again.open().unwrap();
        let restored_cell = again
            .segments()
            .into_iter()
            .find(|s| s.content.contains("123"))
            .unwrap();
        again
            .replace_segment(&restored_cell.segment_id, "Smith & Sons <UK> 123")
            .unwrap();
        let back = dir.path().join("c.xlsx");
        again.save(&back).unwrap();
        assert!(
            shared(&back).contains("<t>Smith &amp; Sons &lt;UK&gt; 123</t>"),
            "{}",
            shared(&back)
        );
    }
}

#[cfg(test)]
mod audit_fault_7 {
    //! Audit 2026-12-22, fault 7: a tag in a number cell made the workbook
    //! invalid, a value split by formatting was missed, and a shared-string
    //! index was searched as if it were text.
    use super::*;
    use std::io::{Read, Write};

    fn workbook(dir: &Path, shared: &str, sheet: &str) -> XlsxAdapter {
        let path = dir.join("in.xlsx");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, body) in [
            ("[Content_Types].xml", "<Types/>"),
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/sharedStrings.xml", shared),
            ("xl/worksheets/sheet1.xml", sheet),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        let mut adapter = XlsxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        adapter
    }

    fn saved_member(adapter: &XlsxAdapter, dir: &Path, name: &str) -> String {
        let out = dir.join("out.xlsx");
        adapter.save(&out).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut text = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    #[test]
    fn a_tag_in_a_number_cell_makes_it_a_text_cell() {
        let dir = tempfile::tempdir().unwrap();
        let sheet = r#"<worksheet><sheetData><row><c r="A1"><v>4111111111111111</v></c><c r="B1" t="n"><v>42</v></c></row></sheetData></worksheet>"#;
        let mut adapter = workbook(dir.path(), "<sst/>", sheet);
        let card = adapter
            .segments()
            .into_iter()
            .find(|s| s.content == "4111111111111111")
            .unwrap();
        adapter
            .replace_segment(&card.segment_id, "[RDT-CARD-0001]")
            .unwrap();
        let xml = saved_member(&adapter, dir.path(), "xl/worksheets/sheet1.xml");
        assert!(
            xml.contains(r#"<c t="inlineStr" r="A1"><is><t xml:space="preserve">[RDT-CARD-0001]</t></is></c>"#),
            "{xml}"
        );
        assert!(xml.contains(r#"<c r="B1" t="n"><v>42</v></c>"#), "{xml}");
    }

    #[test]
    fn a_value_split_by_formatting_is_one_string() {
        let dir = tempfile::tempdir().unwrap();
        let shared = "<sst><si><r><t>jo@exa</t></r><r><rPr><b/></rPr><t>mple.com</t></r><rPh><t>x</t></rPh></si><si><t>keep</t></si></sst>";
        let sheet = r#"<worksheet><sheetData><row><c t="s"><v>0</v></c><c t="s"><v>1</v></c></row></sheetData></worksheet>"#;
        let mut adapter = workbook(dir.path(), shared, sheet);
        let texts: Vec<String> = adapter.segments().into_iter().map(|s| s.content).collect();
        assert_eq!(
            texts,
            ["jo@example.com", "keep"],
            "the shared-string indexes are not text"
        );
        let email = adapter
            .segments()
            .into_iter()
            .find(|s| s.content == "jo@example.com")
            .unwrap();
        adapter.replace_segment(&email.segment_id, "[R]").unwrap();
        let xml = saved_member(&adapter, dir.path(), "xl/sharedStrings.xml");
        assert!(
            xml.contains("<t>[R]</t>") && !xml.contains("exa") && !xml.contains("mple"),
            "{xml}"
        );
        assert!(
            xml.contains("<rPr><b/></rPr>") && xml.contains("<t>keep</t>"),
            "{xml}"
        );
    }
}
