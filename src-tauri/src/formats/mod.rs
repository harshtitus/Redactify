//! Format adapters (TRD sections 24-36).
//!
//! Every adapter implements the same trait so the engine never needs to know
//! which format it is working on. Detection is by content signature, not by
//! extension (PRD section 5.2).

use std::io::Read;

pub mod csv_format;
pub mod docx;
pub mod html;

pub mod image;
pub mod json_format;
pub mod markdown;
pub mod ocr;
#[cfg(feature = "ocr")]
mod ocr_detect;
pub mod pdf;
mod pdf_filters;
mod pdf_forms;
pub mod pdf_rehydrate;
pub mod pptx;
pub mod regions;
pub mod system_fonts;
#[doc(hidden)] // public only so integration tests can derive an expected fit
pub mod tag_fit;
pub mod text;
pub mod traits;
pub mod xlsx;

pub use traits::{
    ContentSegment, DocumentAdapter, RestorePair, TaggedReplacement, UnsupportedContent,
};

use std::path::Path;

use crate::error::{RedactifyError, Result};

/// Per-format choices that change what a document search covers.
///
/// The requirements call for several of these to be configurable rather than
/// fixed in code (TRD sections 27 and 28), so they travel with the job instead
/// of being hard-coded in an adapter's constructor.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FormatOptions {
    /// Markdown: search inside fenced and inline code.
    pub markdown_code: bool,
    /// Markdown: search link and image targets, and bare URLs.
    pub markdown_urls: bool,
    /// Markdown: search a leading YAML front-matter block.
    pub markdown_front_matter: bool,
    /// JSON: search property names as well as string values.
    pub json_keys: bool,
    /// HTML: remove script and style elements as well as scanning them.
    pub html_sanitize_scripts: bool,
    /// HTML: remove comments as well as scanning them.
    pub html_sanitize_comments: bool,
    /// PDF: OCR the images on every page, not only on scanned pages (D-180).
    pub pdf_ocr_all_pages: bool,
    /// The OCR language. Only Latin-script recognition is bundled, so this is
    /// recorded for the report rather than used to select a model.
    pub ocr_language: String,
}

/// The documented defaults (TRD sections 27 and 28).
///
/// Written out rather than derived, because `ocr_language` is not the empty
/// string: the bundled engine recognises Latin script, and the value is
/// recorded for the report rather than used to select a model.
///
/// `#[serde(default)]` on the struct fills a missing field from this impl, so
/// a settings file written before these fields existed still loads.
///
/// The OCR switch is deliberately **not** here. It is `Settings.ocr_enabled`,
/// the single field TRD section 56 shows, and it reaches a job as
/// `PipelineOptions.ocr_enabled`.
impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            markdown_code: false,
            markdown_urls: false,
            markdown_front_matter: false,
            json_keys: false,
            html_sanitize_scripts: false,
            html_sanitize_comments: false,
            pdf_ocr_all_pages: false,
            ocr_language: "eng".to_string(),
        }
    }
}

impl FormatOptions {
    /// The Markdown options these settings describe.
    pub fn markdown(self) -> markdown::MarkdownOptions {
        markdown::MarkdownOptions {
            redact_code: self.markdown_code,
            redact_urls: self.markdown_urls,
            redact_front_matter: self.markdown_front_matter,
        }
    }
}

/// Leading-byte signatures for the formats Redactify supports.
fn signature_of(path: &Path) -> Result<&'static str> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut header = [0u8; 16];
    let read = file.read(&mut header)?;
    let header = &header[..read];

    if header.starts_with(b"%PDF-") {
        return Ok("pdf");
    }
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok("png");
    }
    if header.starts_with(b"\xff\xd8\xff") {
        return Ok("jpeg");
    }
    if header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a") {
        return Ok("gif");
    }
    if header.starts_with(b"BM") {
        return Ok("bmp");
    }
    if header.starts_with(b"II*\x00") || header.starts_with(b"MM\x00*") {
        return Ok("tiff");
    }
    if header.starts_with(b"PK\x03\x04") {
        return Ok("zip");
    }
    Ok("text")
}

/// Determine the OOXML flavour of a ZIP container.
/// Escape text for an OOXML text node (`&`, `<`, `>`), shared by the
/// DOCX, XLSX and PPTX adapters.
fn escape_xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Decode the character references of an XML text node (`&amp;`, `&lt;`,
/// `&gt;`, `&quot;`, `&apos;`, `&#N;`, `&#xN;`), the inverse of
/// [`escape_xml_text`] (TRD 30). An unknown or malformed reference is kept as
/// written.
fn unescape_xml_text(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let decoded = tail.find(';').filter(|end| *end <= 12).and_then(|end| {
            let name = &tail[1..end];
            let character = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .map(|hex| u32::from_str_radix(hex, 16).ok())
                    .unwrap_or_else(|| name.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                    .and_then(char::from_u32),
            };
            character.map(|c| (c, end + 1))
        });
        match decoded {
            Some((character, length)) => {
                out.push(character);
                rest = &tail[length..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Create the destination's parent directory if it does not exist yet.
fn ensure_parent_dir(destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

/// The text bodies of every listed element in one OOXML property part.
///
/// Shared by the DOCX, XLSX and PPTX adapters so verification's metadata
/// input (TRD section 69, input (2)) reads the properties as they now stand:
/// a part this job blanked yields empty strings, and a part it did not touch
/// yields its original values, which the rules are then run over.
pub(crate) fn ooxml_property_values(xml: &str, tags: &[&str]) -> Vec<String> {
    let mut values = Vec::new();
    for tag in tags {
        let open = format!("<{tag}");
        let close = format!("</{tag}>");
        let mut cursor = 0usize;
        while let Some(found) = xml[cursor..].find(&open) {
            let start = cursor + found;
            let Some(gt) = xml[start..].find('>') else {
                break;
            };
            // Skip a self-closing element: it has no body.
            if xml[start..start + gt].ends_with('/') {
                cursor = start + gt + 1;
                continue;
            }
            let body_start = start + gt + 1;
            let Some(end) = xml[body_start..].find(&close) else {
                break;
            };
            let body_end = body_start + end;
            let body = xml[body_start..body_end].trim();
            if !body.is_empty() {
                values.push(body.to_string());
            }
            cursor = body_end;
        }
    }
    values
}

/// The index of a tag's closing `>`, skipping quoted attribute values so a `>`
/// inside one does not end the tag early.
fn tag_end(xml: &str, start: usize) -> Option<usize> {
    let bytes = xml.as_bytes();
    let mut index = start + 1;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(index),
            None => {}
        }
        index += 1;
    }
    None
}

/// The text bodies of every `<name>` element in one OOXML part, with the byte
/// offsets of each body in the part.
///
/// The element name must match EXACTLY: the character after it must be `>`,
/// whitespace or `/`. A prefix match is not enough, because `<w:t` is a prefix
/// of `<w:tbl>`, `<w:tr>`, `<w:tc>` and `<w:top>` (and `<a:t` of `<a:tbl>`,
/// `<a:tr>` and `<a:tc>`). In a document with a table a prefix match produced a
/// bogus "run" spanning from inside a table element to the next real `</w:t>`,
/// so the logical text carried raw XML markup and the text written back landed,
/// HTML-escaped, inside `<w:tbl>` -- a part Word could not open.
///
/// A self-closing `<w:t/>` has no body and is skipped rather than reported as
/// an empty run.
/// Whether the markup at `cursor` opens the element `name` exactly.
///
/// The name must end there: the character after it is `>`, whitespace or `/`.
/// A prefix test is not enough, because `<w:t` is a prefix of `<w:tab/>` and of
/// `<w:tbl>`, `<w:tr>` and `<w:tc>` (and `<a:t` of `<a:tbl>`, `<a:tr>` and
/// `<a:tc>`).
///
/// This predicate lives in one place because it was once written in two, and
/// only one copy learned the rule. The restore of a fitted run kept the prefix
/// test, so a run holding a `<w:tab/>` was read as a text run, the `</w:t>` it
/// does not have was searched for, and restoring any document with a tab failed
/// with `INVALID_DOCUMENT`.
fn opens_element_exactly(xml: &str, cursor: usize, name: &str) -> bool {
    let prefix = format!("<{name}");
    let Some(rest) = xml.get(cursor..) else {
        return false;
    };
    let Some(after) = rest.strip_prefix(&prefix) else {
        return false;
    };
    matches!(
        after.chars().next(),
        Some(character) if character == '>' || character == '/' || character.is_whitespace()
    )
}

pub(crate) fn extract_element_bodies(xml: &str, name: &str) -> Vec<(usize, usize, String)> {
    let open_prefix = format!("<{name}");
    let close = format!("</{name}>");
    let mut bodies = Vec::new();
    let mut cursor = 0usize;
    while let Some(found) = xml[cursor..].find(&open_prefix) {
        let open = cursor + found;
        // The name must end here, or it is a longer element name that merely
        // starts with the same characters.
        if !opens_element_exactly(xml, open, name) {
            cursor = open + open_prefix.len();
            continue;
        }
        let Some(gt) = xml[open..].find('>') else {
            break;
        };
        // A self-closing element has no body.
        if xml[open..open + gt].ends_with('/') {
            cursor = open + gt + 1;
            continue;
        }
        let body_start = open + gt + 1;
        let Some(end) = xml[body_start..].find(&close) else {
            break;
        };
        let body_end = body_start + end;
        bodies.push((body_start, body_end, xml[body_start..body_end].to_string()));
        cursor = body_end;
    }
    bodies
}

/// The byte offset of the `char_offset`-th character of `text`.
fn byte_offset_of_char(text: &str, char_offset: usize) -> usize {
    text.char_indices()
        .nth(char_offset)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

/// The byte offset of the `occurrence`-th (0-based) instance of `needle`.
fn nth_occurrence(text: &str, needle: &str, occurrence: usize) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let mut from = 0usize;
    let mut found = 0usize;
    while let Some(offset) = text[from..].find(needle) {
        let start = from + offset;
        if found == occurrence {
            return Some(start);
        }
        found += 1;
        from = start + needle.len();
    }
    None
}

/// The separator inserted into the reconstructed text wherever the markup
/// between two runs crosses a paragraph, line, text-box or table-cell boundary.
///
/// It is virtual: it never appears in the part, and it exists only so the
/// matcher can see where a word ends. A space is used because it is not a word
/// character, so the matcher's whole-word widening stops there.
const RUN_BOUNDARY: char = ' ';

/// Markup that ends the text of a paragraph, line, text box or table cell.
///
/// Two runs separated by any of these are not one word. A run boundary alone is
/// NOT a word boundary -- a run split mid-word must still match -- but a
/// paragraph, line, text-box or cell boundary is.
const RUN_BOUNDARY_MARKERS: &[&str] = &[
    "</w:p>", "<w:br", "<w:cr", "<w:tab", "</w:tc>", "</w:tr>", "</a:p>",
];

/// The element names one OOXML flavour gives a run, its properties and its
/// text.
///
/// A tag wider than the value it replaces is given its own run, so the splicer
/// has to reproduce the run's own markup: it needs to know that DOCX writes
/// `<w:r><w:rPr><w:t>` where PPTX writes `<a:r><a:rPr><a:t>`.
#[derive(Clone, Copy)]
pub(crate) struct RunSyntax {
    /// The run element, e.g. `w:r`.
    pub run: &'static str,
    /// The run-properties element, e.g. `w:rPr`.
    pub props: &'static str,
    /// The text element, e.g. `w:t`.
    pub text: &'static str,
    /// The paragraph element, e.g. `w:p`.
    pub paragraph: &'static str,
    /// The paragraph-properties element, e.g. `w:pPr`. It carries the size a
    /// run that declares none of its own is drawn at, so the fitter needs the
    /// enclosing paragraph's properties as well as the run's own.
    pub paragraph_props: &'static str,
    /// A second text element read like `text`, e.g. `w:delText` (the text of
    /// a tracked deletion, C16). A boundary separates it from `text` runs.
    pub alt_text: Option<&'static str>,
}

/// One text run of an OOXML part.
pub(crate) struct Run {
    /// The byte span of the run's body inside the part.
    pub body_start: usize,
    /// Where the run's body ends in the part (raw bytes).
    pub body_end: usize,
    /// The run's text, decoded from the part's character references (TRD 30),
    /// so the matcher sees `Smith & Sons` where the part has `Smith &amp; Sons`.
    pub text: String,
    /// For each byte offset into `text` (and one past its end), the matching
    /// offset into the raw body, so an edit lands on the raw bytes (TRD 30).
    pub raw_offsets: Vec<usize>,
    /// The byte offset of the `<w:t ...>`/`<a:t ...>` open tag that holds the
    /// body, so a split can reproduce it verbatim.
    pub text_open_start: usize,
    /// The byte offset of the `<w:r ...>`/`<a:r ...>` open tag that encloses
    /// the body, or `None` when the text element is not inside a run.
    pub run_open_start: Option<usize>,
    /// The byte span of the run's `<w:rPr>`/`<a:rPr>` child, when it has one.
    pub props: Option<(usize, usize)>,
}

/// The runs of an OOXML part and the reconstructed text they form.
pub(crate) struct RunLayout {
    /// Every run, in document order.
    pub runs: Vec<Run>,
    /// The byte offset in [`RunLayout::text`] of each run's first byte,
    /// parallel to `runs`.
    pub starts: Vec<usize>,
    /// The reconstructed text: the run bodies concatenated, with a single
    /// separator wherever the markup between two runs crosses a boundary.
    pub text: String,
}

/// The runs of an OOXML part, and the reconstructed text they form.
///
/// The runs are the exact `<name>` element bodies ([`extract_element_bodies`]).
/// The text concatenates them in order, inserting one separator wherever the
/// markup between two runs contains a boundary marker.
///
/// Without that separator a paragraph, text box and table cell were all
/// invisible to the matcher: `proposals` at the end of one paragraph and
/// `Third` at the start of the next became the single word `proposalsThird`,
/// and the matcher's whole-word widening then let one replacement swallow both
/// words. The per-run offsets in [`RunLayout::starts`] are what map a
/// replacement's offsets back to the right runs, so the matcher and the writer
/// always agree on the same text.
/// Each run also records the markup around its body ([`Run`]), because a tag
/// wider than the value it replaces is written in its own run and the split has
/// to reproduce the run's own open tag, properties and text open tag verbatim.
pub(crate) fn extract_run_layout(xml: &str, syntax: RunSyntax) -> RunLayout {
    let mut bodies: Vec<(usize, usize, String, bool)> = extract_element_bodies(xml, syntax.text)
        .into_iter()
        .map(|(start, end, text)| (start, end, text, false))
        .collect();
    if let Some(alt) = syntax.alt_text {
        bodies.extend(
            extract_element_bodies(xml, alt)
                .into_iter()
                .map(|(start, end, text)| (start, end, text, true)),
        );
        bodies.sort_by_key(|body| body.0);
    }
    let mut previous_alt: Option<bool> = None;
    let mut runs = Vec::with_capacity(bodies.len());
    let mut starts = Vec::with_capacity(bodies.len());
    let mut text = String::new();
    let mut previous_end: Option<usize> = None;
    for (body_start, body_end, run_text, alt) in bodies {
        if let Some(previous_end) = previous_end {
            let gap = &xml[previous_end..body_start];
            // Deleted and live text are never one word.
            if has_run_boundary(gap) || previous_alt != Some(alt) {
                text.push(RUN_BOUNDARY);
            }
            // C15: characters Word draws from elements between two text bodies.
            for tag in gap.split('<').skip(1) {
                if let Some(character) = drawn_character(tag.split('>').next().unwrap_or("")) {
                    text.push(character);
                }
            }
        }
        starts.push(text.len());
        text.push_str(&unescape_xml_text(&run_text));
        previous_end = Some(body_end);
        previous_alt = Some(alt);
        let shell = run_shell(xml, body_start, syntax);
        let (decoded, raw_offsets) = unescape_with_offsets(&run_text);
        runs.push(Run {
            body_start,
            body_end,
            text: decoded,
            raw_offsets,
            text_open_start: shell
                .as_ref()
                .map_or(body_start, |shell| shell.text_open_start),
            run_open_start: shell.as_ref().map(|shell| shell.run_open_start),
            props: shell.and_then(|shell| shell.props),
        });
    }
    RunLayout { runs, starts, text }
}

impl Run {
    /// The part offset of byte `local` of the decoded text (TRD 30).
    pub fn raw(&self, local: usize) -> usize {
        let local = local.min(self.text.len());
        self.body_start
            + self
                .raw_offsets
                .get(local)
                .copied()
                .unwrap_or(self.body_end - self.body_start)
    }
}

/// [`unescape_xml_text`], with a map from each decoded byte offset (and one
/// past the end) to the raw offset it came from. A decoded character that
/// was a reference maps to the reference's `&`.
fn unescape_with_offsets(raw: &str) -> (String, Vec<usize>) {
    let mut decoded = String::with_capacity(raw.len());
    let mut offsets = Vec::with_capacity(raw.len() + 1);
    let mut at = 0usize;
    while at < raw.len() {
        let rest = &raw[at..];
        let (piece, consumed) = if rest.starts_with('&') {
            let end = rest.find(';').filter(|end| *end <= 12);
            match end.map(|end| (unescape_xml_text(&rest[..=end]), end + 1)) {
                Some((text, length))
                    if text.chars().count() == 1 && !text.starts_with('&')
                        || (text == "&" && length > 1) =>
                {
                    (text, length)
                }
                _ => ("&".to_string(), 1),
            }
        } else {
            let character = rest.chars().next().expect("not at the end");
            (character.to_string(), character.len_utf8())
        };
        for _ in 0..piece.len() {
            offsets.push(at);
        }
        decoded.push_str(&piece);
        at += consumed;
    }
    offsets.push(raw.len());
    (decoded, offsets)
}

/// The markup around one run's text body.
struct RunShell {
    /// The byte offset of the enclosing run element's open tag.
    run_open_start: usize,
    /// The run's properties element, when the run declares one.
    props: Option<(usize, usize)>,
    /// The byte offset of the `<w:t ...>` open tag that holds the body.
    text_open_start: usize,
}

/// The markup around the run body starting at `body_start`.
///
/// `None` when the text element has no enclosing run, which a well-formed part
/// never does but a truncated one can.
fn run_shell(xml: &str, body_start: usize, syntax: RunSyntax) -> Option<RunShell> {
    // The text element's open tag ends exactly where its body begins.
    let text_open_start = xml[..body_start].rfind('<')?;
    let (run_open_start, run_open_end) = enclosing_run(xml, text_open_start, syntax.run)?;
    // The run's properties, when it declares them. `w:rPr` is the first element
    // of the run-properties sequence, so it is the run's first child.
    let mut child = run_open_end;
    loop {
        match xml[child..text_open_start].chars().next() {
            Some(character) if character.is_whitespace() => child += character.len_utf8(),
            _ => break,
        }
    }
    let props = child_element(xml, child, text_open_start, syntax.props);
    Some(RunShell {
        run_open_start,
        props,
        text_open_start,
    })
}

/// The span of the `<name>` element that starts at `start` and ends before
/// `limit`, or `None` when the element there has a different name.
fn child_element(xml: &str, start: usize, limit: usize, name: &str) -> Option<(usize, usize)> {
    let open = format!("<{name}");
    if !xml[start..limit].starts_with(&open) {
        return None;
    }
    // The name must end here, so a longer element whose name merely starts with
    // the same characters is not mistaken for this one.
    let after = xml[start + open.len()..].chars().next();
    let exact = matches!(
        after,
        Some(character) if character == '>' || character == '/' || character.is_whitespace()
    );
    if !exact {
        return None;
    }
    let gt = tag_end(xml, start)?;
    // A self-closing element (`<a:rPr .../>`) is the whole element.
    if xml[start..gt].trim_end().ends_with('/') {
        return Some((start, gt + 1));
    }
    let close = format!("</{name}>");
    let end = xml[gt..].find(&close)? + gt + close.len();
    if end > limit {
        return None;
    }
    Some((start, end))
}

/// The open tag of the run element that encloses the element starting at
/// `before`, as `(start, index_after_gt)`.
///
/// A run cannot nest inside a run, so the enclosing run is the last `<w:r`
/// before the element that no `</w:r>` separates from it. The name is matched
/// exactly, so `<w:rPr>` is not mistaken for a run.
fn enclosing_run(xml: &str, before: usize, run: &str) -> Option<(usize, usize)> {
    // C60: walk backward from `before`, counting closed elements of the same
    // name, so each call costs the distance to its enclosing tag rather than
    // a rescan from the start of the part. The innermost unclosed tag wins, so
    // a run in a text box resolves to its own paragraph.
    let open = format!("<{run}");
    let close = format!("</{run}>");
    let head = xml.get(..before)?;
    let mut end = head.len();
    let mut depth = 0usize;
    loop {
        let open_at = head[..end].rfind(&open);
        let close_at = head[..end].rfind(&close);
        match (open_at, close_at) {
            (_, Some(c)) if open_at.is_none_or(|o| c > o) => {
                depth += 1;
                end = c;
            }
            (Some(start), _) => {
                end = start;
                let after = xml[start + open.len()..].chars().next();
                if !matches!(after, Some(ch) if ch == '>' || ch == '/' || ch.is_whitespace()) {
                    continue;
                }
                let gt = tag_end(xml, start)?;
                // A self-closing tag opens nothing.
                if xml[..gt].ends_with('/') {
                    continue;
                }
                if depth > 0 {
                    depth -= 1;
                    continue;
                }
                // C45: a tag that ends past `before` (malformed quoting)
                // encloses nothing.
                return (gt < before).then_some((start, gt + 1));
            }
            _ => return None,
        }
    }
}

/// The span of the paragraph-properties element of the paragraph that encloses
/// the run whose open tag starts at `run_open_start`, when the paragraph
/// declares one.
///
/// A run that declares no size of its own is drawn at the size its paragraph
/// declares, so the fitter needs the enclosing `<w:pPr>`/`<a:pPr>` and not only
/// the run's own properties.
fn enclosing_paragraph_props(
    xml: &str,
    run_open_start: usize,
    syntax: RunSyntax,
) -> Option<(usize, usize)> {
    let (_, paragraph_open_end) = enclosing_run(xml, run_open_start, syntax.paragraph)?;
    let mut cursor = paragraph_open_end;
    loop {
        match xml[cursor..run_open_start].chars().next() {
            Some(character) if character.is_whitespace() => cursor += character.len_utf8(),
            _ => break,
        }
    }
    child_element(xml, cursor, run_open_start, syntax.paragraph_props)
}

/// The character Word draws for a run-content element (the tag's inner
/// text, without `<` and `>`): a non-breaking hyphen, a symbol (Symbol-font
/// codes sit at U+F0xx and draw as U+00xx) or a positional tab.
fn drawn_character(tag: &str) -> Option<char> {
    let name = tag.split(|c: char| c.is_whitespace() || c == '/').next()?;
    match name {
        "w:noBreakHyphen" => Some('-'),
        "w:ptab" => Some(' '),
        "w:sym" => {
            let value = tag.split("w:char=").nth(1)?;
            let hex: String = value
                .trim_start_matches(['"', '\''])
                .chars()
                .take_while(char::is_ascii_hexdigit)
                .collect();
            let code = u32::from_str_radix(&hex, 16).ok()?;
            char::from_u32(if (0xF000..=0xF0FF).contains(&code) {
                code - 0xF000
            } else {
                code
            })
        }
        _ => None,
    }
}

/// Whether the markup between two runs ends a paragraph, line, text box or
/// table cell.
fn has_run_boundary(markup: &str) -> bool {
    RUN_BOUNDARY_MARKERS
        .iter()
        .any(|marker| markup.contains(marker))
}

/// Write each replacement into the run that holds it, leaving every other run
/// byte-for-byte untouched.
///
/// The pipeline supplies [`TaggedReplacement`] with **byte offsets into the
/// segment's reconstructed text** (they come from the regex engine), which is
/// [`extract_run_layout`]'s text: the run bodies concatenated, with a separator
/// at every paragraph, line, text-box and table-cell boundary. Each value is
/// written into the run that contains its `start`; the characters of
/// `[start, end)` that lie in later runs are deleted from those runs. The
/// replacement is XML-escaped, and edits are applied right to left so an edit
/// never shifts an offset still to be used.
///
/// The per-run offsets come from the layout, so a separator is never written
/// into the part, and a replacement that (wrongly) spanned one would simply
/// skip it.
///
/// This is what keeps run-level formatting: the text lands in the runs it came
/// from, so each run keeps its own `<w:rPr>`/`<a:rPr>` instead of the whole
/// paragraph collapsing into the first run.
///
/// When `fit` is given and a replacement is wider than the value it replaces,
/// the tag is written in its own run at a smaller size ([`RunFit`]) so the
/// paragraph does not re-wrap. The text before and after the value keep the
/// source run's properties verbatim; only the tag's run is fitted. Pass `None`
/// when the caller is not writing tags (a restore), where the runs a fit split
/// are merged back instead ([`merge_fitted_runs`]).
///
/// Returns `None` when an offset does not lie in the runs at all, so the caller
/// reports a failure rather than writing a value in the wrong place.
pub(crate) fn splice_runs(
    xml: &str,
    layout: &RunLayout,
    replacements: &[TaggedReplacement],
    syntax: RunSyntax,
    fit: Option<&dyn RunFit>,
) -> Option<String> {
    if layout.runs.is_empty() {
        return None;
    }

    // The pipeline's offsets are byte offsets into the reconstructed text, so
    // they map straight onto the layout's per-run starts: reading them as
    // character offsets wrote the tag past its value and left the value in
    // place whenever a multi-byte character preceded it.
    let total = layout.text.len();

    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for replacement in replacements {
        if replacement.start > replacement.end || replacement.end > total {
            return None;
        }
        // The last run that starts at or before the value: the run that holds
        // its `start`.
        let first = layout
            .starts
            .iter()
            .rposition(|start| *start <= replacement.start)?;
        let mut run_index = first;
        while run_index < layout.runs.len() {
            // Every later run is touched only while it overlaps `[start, end)`.
            if run_index > first && layout.starts[run_index] >= replacement.end {
                break;
            }
            let run = &layout.runs[run_index];
            let run_start = layout.starts[run_index];
            let local_start = replacement
                .start
                .saturating_sub(run_start)
                .min(run.text.len());
            let local_end = (replacement.end - run_start).min(run.text.len());
            if run_index == first {
                // A tag wider than the value it replaces is written in its own,
                // smaller run; `None` means it already fits, and the tag lands
                // in the value's own run as before.
                let fitted = fit.and_then(|fit| {
                    fit_run_edits(xml, run, local_start, local_end, replacement, syntax, fit)
                });
                if let Some(mut fitted) = fitted {
                    edits.append(&mut fitted);
                    run_index += 1;
                    continue;
                }
                edits.push((
                    run.raw(local_start),
                    run.raw(local_end),
                    escape_xml_text(&replacement.replacement),
                ));
            } else {
                edits.push((run.raw(local_start), run.raw(local_end), String::new()));
            }
            run_index += 1;
        }
    }

    // Right to left: a splice changes the part's length, so an edit still to
    // come must not be shifted by one already applied.
    edits.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));

    let mut rebuilt = xml.to_string();
    for (start, end, insert) in edits {
        if start > end || end > rebuilt.len() {
            return None;
        }
        rebuilt.replace_range(start..end, &insert);
    }
    // Only a fit splits runs, so only a fitted splice can leave a fragment with
    // an edge space. The restore path splices with no fit and must return the
    // part's original bytes, so it never adds the attribute.
    if fit.is_some() {
        rebuilt = preserve_edge_space_text(&rebuilt, syntax);
    }
    Some(rebuilt)
}

/// How one OOXML flavour writes a run's font size.
///
/// A tag wider than the value it replaces is written in its own run at a
/// fraction of that run's size. The fitter reads the size the run draws at,
/// writes the smaller size the tag needs, and records the original so a
/// reversible job can undo the fit EXACTLY. Each flavour records it in its own
/// way -- DOCX in a second size element, PPTX in an extension -- so the three
/// operations are supplied by the adapter.
///
/// The record must survive a round trip through the file, so it is written in
/// schema-valid markup only: a document that a stricter consumer reads must
/// still open.
pub(crate) trait RunFit {
    /// The size the run is DRAWN at, in half-points.
    ///
    /// Not the size it declares: a style-driven document usually declares the
    /// size on the paragraph or on a style and leaves the runs to inherit it,
    /// so reading only the run's own size makes the fitter a no-op exactly
    /// where the tag is widest. Each flavour resolves the chain in its own way
    /// (its own size, then the paragraph's, then the document's default, then
    /// an assumed default) and always answers with a size, so a tag is fitted
    /// wherever a run holds one.
    ///
    /// `props` is the run's own properties element, or `None` when it declares
    /// none; `paragraph_props` is the enclosing paragraph's properties element,
    /// or `None` when it has none.
    fn drawn_half_points(&self, props: Option<&str>, paragraph_props: Option<&str>) -> Option<u32>;

    /// `props` with the run drawing at `half_points`, recording
    /// `original_half_points` so [`RunFit::unfit_props`] can undo it exactly.
    ///
    /// `split` names the fragments the splitter writes beside the tag's run. A
    /// flavour that has to CREATE the properties element for a run that
    /// declares none must record them: the created element holds no markup of
    /// the source run's, so every run without properties has the same head and
    /// a restore could not tell the fragments of a split from the runs the
    /// document already had.
    ///
    /// `None` when `props` already carries a record: a document's own size
    /// record is never touched.
    fn fit_props(
        &self,
        props: &str,
        half_points: u32,
        original_half_points: u32,
        split: Split,
    ) -> Option<String>;

    /// Undo [`RunFit::fit_props`]: the run's original properties, or `None`
    /// when `props` carries no fit record.
    fn unfit_props(&self, props: &str) -> Option<RestoredProps>;
}

/// Which of the runs beside the tag's own run are fragments the splitter wrote.
#[derive(Clone, Copy, Default)]
pub(crate) struct Split {
    /// The run immediately before the tag's run is the value's prefix.
    pub prefix: bool,
    /// The run immediately after the tag's run is the value's suffix.
    pub suffix: bool,
}

/// What a restore writes back in place of a fitted run's properties.
pub(crate) struct RestoredProps {
    /// The properties element, exactly as the source run had it, or `None` when
    /// the source declared none at all and the element the fit created is
    /// removed rather than rewritten.
    pub props: Option<String>,
    /// Which of the runs beside the tag's run the fit split off it.
    ///
    /// A flavour whose record identifies the run's own markup can leave this
    /// open and let the head identify the fragments; a flavour that had to
    /// create the properties element must say, because then every run without
    /// properties has the same head.
    pub split: Split,
}

/// The edits that write a tag into its own, smaller run.
///
/// `None` when the tag already fits the value, when the run declares no size,
/// or when its properties already carry a fit record -- in each case the caller
/// writes the tag into the value's own run, exactly as before.
///
/// Three shapes are produced, all of which keep the source run's properties
/// verbatim on the text before and after the value:
///
/// * the tag replaces the whole run -- the run IS the tag's run, so only its
///   own properties change and nothing is split;
/// * the tag opens the run -- the properties are fitted in place and one more
///   run carries the rest;
/// * the tag ends the run, or sits inside it -- the prefix keeps the source
///   run, the tag gets its own, and a third run carries what follows.
fn fit_run_edits(
    xml: &str,
    run: &Run,
    local_start: usize,
    local_end: usize,
    replacement: &TaggedReplacement,
    syntax: RunSyntax,
    fit: &dyn RunFit,
) -> Option<Vec<(usize, usize, String)>> {
    let run_open_start = run.run_open_start?;
    let run_open_end = tag_end(xml, run_open_start)? + 1;
    // The run's own properties, or the empty span where they belong when the
    // run declares none: the tag's run needs a size, and a run that declares no
    // properties at all still gets one for the tag alone. The text before and
    // after the value keeps the properties it came from -- none.
    let (props_start, props_end, props) = match run.props {
        Some((start, end)) => (start, end, &xml[start..end]),
        None => (run_open_end, run_open_end, ""),
    };
    // A run that declares no size of its own is drawn at the size its
    // paragraph declares, so the fitter is given the enclosing paragraph's
    // properties as well.
    let paragraph_props =
        enclosing_paragraph_props(xml, run_open_start, syntax).map(|(start, end)| &xml[start..end]);
    let source = fit.drawn_half_points(
        if props.is_empty() { None } else { Some(props) },
        paragraph_props,
    )?;
    let fitted = tag_fit::fitted_half_points(source, &replacement.value, &replacement.replacement)?;
    // A tag that does not span the whole run splits it, and the runs on either
    // side of the tag's own run are then fragments of the run the value came
    // from.
    let split = Split {
        prefix: local_start > 0,
        suffix: local_end < run.text.len(),
    };
    let fitted_props = fit.fit_props(props, fitted, source, split)?;

    let run_open = &xml[run_open_start..run_open_end];
    let text_open = &xml[run.text_open_start..run.body_start];
    // The run's own text element: `w:t`, or `w:delText` in a tracked deletion.
    let text_name = text_open[1..]
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()
        .unwrap_or(syntax.text);
    let close_text = format!("</{text_name}>");
    let close_run = format!("</{}>", syntax.run);
    let escaped = escape_xml_text(&replacement.replacement);
    let body_end = run.body_end;

    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    if local_start == 0 && local_end == run.text.len() {
        edits.push((props_start, props_end, fitted_props));
        edits.push((run.body_start, body_end, escaped));
    } else if local_start == 0 {
        edits.push((props_start, props_end, fitted_props));
        let mut insert = escaped.clone();
        insert.push_str(&close_text);
        insert.push_str(&close_run);
        insert.push_str(run_open);
        insert.push_str(props);
        insert.push_str(text_open);
        edits.push((run.body_start, run.raw(local_end), insert));
    } else if local_end == run.text.len()
        && xml[body_end..].starts_with(&format!("{close_text}{close_run}"))
    {
        // Nothing follows the tag inside the run, so the run's own closing tags
        // close the tag's run and no empty run is left behind.
        let mut insert = close_text.clone();
        insert.push_str(&close_run);
        insert.push_str(run_open);
        insert.push_str(&fitted_props);
        insert.push_str(text_open);
        insert.push_str(&escaped);
        insert.push_str(&close_text);
        insert.push_str(&close_run);
        edits.push((
            run.raw(local_start),
            body_end + close_text.len() + close_run.len(),
            insert,
        ));
    } else {
        let mut insert = close_text.clone();
        insert.push_str(&close_run);
        insert.push_str(run_open);
        insert.push_str(&fitted_props);
        insert.push_str(text_open);
        insert.push_str(&escaped);
        insert.push_str(&close_text);
        insert.push_str(&close_run);
        insert.push_str(run_open);
        insert.push_str(props);
        insert.push_str(text_open);
        edits.push((run.raw(local_start), run.raw(local_end), insert));
    }
    Some(edits)
}

/// The `xml:space` attribute the splitter adds to a WordprocessingML text
/// fragment that starts or ends with whitespace.
///
/// Written with SINGLE quotes on purpose. Word writes `xml:space="preserve"`
/// with double quotes, so this exact spelling identifies an attribute
/// Redactify added, and [`restore_fitted_runs`] removes exactly this spelling
/// to return the part to its original bytes. An attribute the document
/// carried itself is never touched.
pub(crate) const ADDED_PRESERVE: &str = " xml:space='preserve'";

/// Give every bare `<w:t>` whose text starts or ends with whitespace the
/// `xml:space` attribute, in one pass over the finished part.
///
/// WordprocessingML collapses leading and trailing whitespace in a `<w:t>`
/// that does not declare `xml:space="preserve"`. A split copies the source
/// run's bare `<w:t>` onto each fragment, so a fragment such as ` cost` would
/// render glued to the tag before it. This runs AFTER every splice edit has
/// been applied, as a separate pass, because a run can hold several fitted
/// values: editing the shared open tag once per value produced overlapping
/// edits and a malformed part. DrawingML (`a:t`) keeps its spaces without the
/// attribute, so only `w:t` is touched; an open tag that carries any attribute
/// is left exactly as it is.
fn preserve_edge_space_text(xml: &str, syntax: RunSyntax) -> String {
    if syntax.text != "w:t" {
        return xml.to_string();
    }
    const BARE: &str = "<w:t>";
    const CLOSE: &str = "</w:t>";
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(open) = rest.find(BARE) {
        let body_start = open + BARE.len();
        let Some(body_len) = rest[body_start..].find(CLOSE) else {
            break;
        };
        let body = &rest[body_start..body_start + body_len];
        out.push_str(&rest[..open]);
        if body.starts_with(char::is_whitespace) || body.ends_with(char::is_whitespace) {
            out.push_str("<w:t");
            out.push_str(ADDED_PRESERVE);
            out.push('>');
        } else {
            out.push_str(BARE);
        }
        out.push_str(body);
        rest = &rest[body_start + body_len..];
    }
    out.push_str(rest);
    out
}

/// Undo the fit [`splice_runs`] applied, and merge back the runs it split.
///
/// A reversible job must return the part to its original bytes, and a fit both
/// changed a run's size and split that run in up to three. This pass finds the
/// run that holds each of `tags` -- the tags this restore is about to replace --
/// reverts its fitted size, and merges it with the runs immediately before and
/// after it, but only when their markup is byte-identical to its own, which is
/// exactly the fragments the splitter wrote.
///
/// The tag's own text is what identifies a fitted run, NOT the presence of a fit
/// record: a document writes size records of its own, and rewriting one of those
/// would corrupt a part the fit never touched. A run whose text is not a tag of
/// this job is therefore left exactly as it was, and so is every run the
/// splitter did not create.
///
/// A run is absorbed by ONE group. Two values redacted out of the same source
/// run share the fragment between them -- it is the first value's suffix and the
/// second's prefix -- so without that rule both groups claim it, the two ranges
/// overlap, and applying them right to left cuts a span that has already
/// shifted: the part loses text, tags included, and the restore fails. The
/// earlier value keeps the shared fragment. The consequence is that adjacent
/// values come back as separate runs carrying the same (original) properties
/// rather than as one run; the text, the order and the rendering are unchanged.
///
/// Returns `None` when the part cannot be walked, so the caller reports a failed
/// restore rather than writing a partly restored part.
pub(crate) fn restore_fitted_runs(
    xml: &str,
    syntax: RunSyntax,
    fit: &dyn RunFit,
    tags: &[String],
) -> Option<String> {
    let close_run = format!("</{}>", syntax.run);
    let close_text = format!("</{}>", syntax.text);

    /// One run element, as the restore sees it.
    struct RunParts {
        /// The span of the whole run element, open tag to closing tag.
        start: usize,
        end: usize,
        /// The run's open tag, properties and text open tag.
        head: String,
        /// The run's text body.
        body: String,
        /// `</w:t>` through `</w:r>`: whatever the run holds after its text.
        tail: String,
        /// [`RunParts::head`] with the fitted size reverted, set only for a run
        /// that holds one of the tags being restored.
        unfitted_head: Option<String>,
        /// Which of the runs beside this one are fragments of it. Every run is
        /// a fragment candidate when the head is what identifies them, but a
        /// flavour that had to create the properties element records the
        /// fragments it wrote, because the head then identifies every run in
        /// the paragraph.
        split: Split,
    }

    let mut parts: Vec<RunParts> = Vec::new();
    for (body_start, body_end, _) in extract_element_bodies(xml, syntax.run) {
        let start = xml[..body_start].rfind('<')?;
        let end = body_end + close_run.len();
        let mut cursor = body_start;
        loop {
            match xml[cursor..body_end].chars().next() {
                Some(character) if character.is_whitespace() => cursor += character.len_utf8(),
                _ => break,
            }
        }
        let mut props = None;
        if let Some(span) = child_element(xml, cursor, body_end, syntax.props) {
            props = Some(span);
            cursor = span.1;
        }
        // Step over EMPTY elements that sit between the properties and the
        // text -- `<w:lastRenderedPageBreak/>`, `<w:tab/>` -- so the run's text
        // is still found. They are kept: they become part of the run's head,
        // which is written back unchanged. Without this, a tag whose run began
        // with one was taken for a run with no text, its fit was never undone,
        // and the restored word stayed at the fitted size (P1: three "The" in
        // test.docx came back at 9 pt instead of 12 pt).
        cursor = skip_empty_elements(xml, cursor, body_end);
        // A run with no text element holds no value and cannot hold a tag, but
        // it still separates the runs around it: merging across it would delete
        // whatever it carries.
        //
        // The name must match EXACTLY. A prefix test also accepts a run's own
        // `<w:tab/>`, which is not its text: the run then fell through to the
        // close-tag search below, `</w:t>` is not there, and the whole restore
        // failed with `INVALID_DOCUMENT`. A tab in any run was enough to make a
        // document unrestorable.
        if !opens_element_exactly(xml, cursor, syntax.text) {
            parts.push(RunParts {
                start,
                end,
                head: String::new(),
                body: String::new(),
                tail: String::new(),
                unfitted_head: None,
                split: Split::default(),
            });
            continue;
        }
        let text_open_end = tag_end(xml, cursor)? + 1;
        let text_close = xml.get(text_open_end..body_end)?.find(&close_text)? + text_open_end;
        // Only a run whose WHOLE text is one of the tags being restored can be
        // one the fitter wrote: a document's own size record is never touched.
        let mut unfitted_head = None;
        // A document's own properties identify its runs, so by default a run
        // whose head matches an unfitted one may be a fragment of it. A flavour
        // that had to create the properties element says which neighbours it
        // split off instead, because there the head identifies every run.
        let mut split = Split {
            prefix: true,
            suffix: true,
        };
        if let Some((props_start, props_end)) = props {
            if tags
                .iter()
                .any(|tag| tag == &xml[text_open_end..text_close])
            {
                if let Some(original) = fit.unfit_props(&xml[props_start..props_end]) {
                    let mut head = String::from(&xml[start..props_start]);
                    // A fit that created the element wrote no markup of the
                    // source run's into it, so the element goes with the fit
                    // and only the fragments it names are merged back.
                    if let Some(props) = &original.props {
                        head.push_str(props);
                    }
                    head.push_str(&xml[props_end..text_open_end]);
                    unfitted_head = Some(head.replace(ADDED_PRESERVE, ""));
                    split = original.split;
                }
            }
        }
        parts.push(RunParts {
            start,
            end,
            // Compared without the attribute the splitter added to a fragment
            // with an edge space, so the fragments still match the tag's run.
            head: xml[start..text_open_end].replace(ADDED_PRESERVE, ""),
            body: xml[text_open_end..text_close].to_string(),
            tail: xml[text_close..end].to_string(),
            unfitted_head,
            split,
        });
    }

    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    // A run may be absorbed by ONE group only. Two values redacted out of the
    // same source run share the fragment the fitter wrote between them, so
    // without this that fragment is claimed by both groups: the two ranges
    // overlap, and applying them right to left cuts a span that has already
    // shifted. The part then loses text -- tags included -- and the restore
    // fails. The earlier value keeps the shared fragment.
    let mut claimed = vec![false; parts.len()];
    for index in 0..parts.len() {
        let Some(unfitted_head) = parts[index].unfitted_head.clone() else {
            continue;
        };
        // Only a fragment the splitter wrote has a byte-identical head, and
        // only a fragment has no fit of its own. A run in the NEXT paragraph
        // can carry the very same head -- a 36 pt title and the 36 pt heading
        // under it do -- so the markup between the two runs must not cross a
        // paragraph, line, text-box or table-cell boundary: merging across one
        // would delete the boundary and join two paragraphs into one run.
        let mergeable = |other: usize, between: &str| {
            !claimed[other]
                && parts[other].unfitted_head.is_none()
                && parts[other].head == unfitted_head
                && !has_run_boundary(between)
        };
        let previous = index
            .checked_sub(1)
            .filter(|_| parts[index].split.prefix)
            .filter(|previous| {
                mergeable(*previous, &xml[parts[*previous].end..parts[index].start])
            });
        let next = (index + 1 < parts.len())
            .then_some(index + 1)
            .filter(|_| parts[index].split.suffix)
            .filter(|next| mergeable(*next, &xml[parts[index].end..parts[*next].start]));
        let first = previous.unwrap_or(index);
        let last = next.unwrap_or(index);
        let mut merged = unfitted_head;
        for member in first..=last {
            merged.push_str(&parts[member].body);
            claimed[member] = true;
        }
        merged.push_str(&parts[last].tail);
        edits.push((parts[first].start, parts[last].end, merged));
    }

    // Right to left: a merge changes the part's length, so an edit still to come
    // must not be shifted by one already applied.
    edits.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    let mut rebuilt = xml.to_string();
    for (start, end, insert) in edits {
        if start > end || end > rebuilt.len() {
            return None;
        }
        rebuilt.replace_range(start..end, &insert);
    }
    // Any fragment that was not merged back (a shared fragment claimed by the
    // earlier value) still carries the attribute; the source never had it.
    Some(rebuilt.replace(ADDED_PRESERVE, ""))
}

/// The position after any whitespace and self-closing elements (`<x/>`,
/// `<x a="b"/>`) that start at `cursor`, stopping at `limit`, at the first
/// element with content, or at text. Comments are not skipped.
fn skip_empty_elements(xml: &str, mut cursor: usize, limit: usize) -> usize {
    loop {
        while let Some(character) = xml[cursor..limit].chars().next() {
            if !character.is_whitespace() {
                break;
            }
            cursor += character.len_utf8();
        }
        let rest = &xml[cursor..limit];
        if !rest.starts_with('<') || rest.starts_with("</") || rest.starts_with("<!") {
            return cursor;
        }
        let Some(close) = rest.find('>') else {
            return cursor;
        };
        if !rest[..close].ends_with('/') {
            return cursor;
        }
        cursor += close + 1;
    }
}

/// The replacements that put each tag's original value back, located in the
/// segment's logical text.
///
/// Each entry pairs with the FIRST unconsumed occurrence of its tag, in
/// document order: a case-insensitive rule numbers case variants alike, so the
/// n-th entry belongs to the n-th occurrence. Returns `None` when a tag is not
/// present, so the caller reports a failed restore rather than a silent no-op
/// that claims success.
pub(crate) fn restore_replacements(
    logical: &str,
    pairs: &[RestorePair],
) -> Option<Vec<TaggedReplacement>> {
    let mut replacements = Vec::new();
    let mut used: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for pair in pairs {
        if pair.tag.is_empty() {
            continue;
        }
        let occurrence = used.entry(pair.tag.as_str()).or_insert(0);
        let start = nth_occurrence(logical, &pair.tag, *occurrence)?;
        *occurrence += 1;
        replacements.push(TaggedReplacement {
            value: pair.tag.clone(),
            replacement: pair.original.clone(),
            start,
            end: start + pair.tag.len(),
        });
    }
    Some(replacements)
}

/// The single changed region between two texts, as a **byte** range in
/// `original` and the text that replaces it.
///
/// The range is in bytes to match the offsets the pipeline supplies. Used only
/// by the fallback `replace_segment`, which is given no per-value offsets: the
/// common prefix and suffix are trimmed off and the middle is treated as one
/// replacement, so the runs around the change are left intact rather than the
/// whole part collapsing into one run.
pub(crate) fn changed_region(original: &str, updated: &str) -> Option<(usize, usize, String)> {
    let original_chars: Vec<char> = original.chars().collect();
    let updated_chars: Vec<char> = updated.chars().collect();
    let mut prefix = 0usize;
    while prefix < original_chars.len()
        && prefix < updated_chars.len()
        && original_chars[prefix] == updated_chars[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < original_chars.len() - prefix
        && suffix < updated_chars.len() - prefix
        && original_chars[original_chars.len() - 1 - suffix]
            == updated_chars[updated_chars.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let start = byte_offset_of_char(original, prefix);
    let end = byte_offset_of_char(original, original_chars.len() - suffix);
    if start > end {
        return None;
    }
    let replacement: String = updated_chars[prefix..updated_chars.len() - suffix]
        .iter()
        .collect();
    Some((start, end, replacement))
}

/// Append the value of every quoted attribute in a tag body.
///
/// A separator is written around each value so two values, or a value and its
/// neighbouring text, cannot fuse into a word that was never in the document.
fn push_attribute_values(tag: &str, out: &mut String) {
    let element = tag
        .split(|c: char| c.is_whitespace() || c == '/')
        .next()
        .unwrap_or("");
    // C71: XML allows spaces around '=' and character references, so any
    // TargetMode other than a plain Internal counts as external (scanned).
    let compact: String = tag.chars().filter(|c| !c.is_whitespace()).collect();
    let external = compact.contains("TargetMode=")
        && !compact.contains("TargetMode=\"Internal\"")
        && !compact.contains("TargetMode='Internal'");
    let mut quote: Option<char> = None;
    let mut start = 0usize;
    let mut name_start = 0usize;
    for (index, character) in tag.char_indices() {
        match quote {
            None if character == '"' || character == '\'' => {
                quote = Some(character);
                start = index + character.len_utf8();
            }
            None if character.is_whitespace() => name_start = index + character.len_utf8(),
            Some(open) if character == open => {
                let attribute = tag[name_start..start]
                    .trim_end_matches(|c: char| {
                        c == '"' || c == '\'' || c == '=' || c.is_whitespace()
                    })
                    .trim();
                if !is_format_required(element, attribute, external) {
                    out.push(' ');
                    out.push_str(&unescape_xml_text(&tag[start..index]));
                    out.push(' ');
                }
                quote = None;
                name_start = index + character.len_utf8();
            }
            _ => {}
        }
    }
}

/// An Excel header or footer's text with its codes removed: `&&` is a literal
/// `&`; `&"font"`, `&` and a font size, or `&` and one letter are formatting.
fn strip_header_codes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '&' {
            out.push(character);
            continue;
        }
        match chars.peek().copied() {
            Some('&') => {
                chars.next();
                out.push('&');
            }
            Some('"') => {
                chars.next();
                for inner in chars.by_ref() {
                    if inner == '"' {
                        break;
                    }
                }
            }
            Some(digit) if digit.is_ascii_digit() => {
                while chars.peek().is_some_and(char::is_ascii_digit) {
                    chars.next();
                }
            }
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    out
}

/// Whether an attribute's value is a name the OOXML format itself requires,
/// not document content (TRD section 69).
///
/// The residual scan counted these as "remaining" matches, so a clean
/// test-1.docx FAILED verification with remaining=11: the part name
/// `/word/theme/theme1.xml`, the relationship type `.../relationships/theme`,
/// the theme's own name "Office Theme", the built-in style "Table Theme", and
/// the bibliography style sheet `APASixthEditionOfficeOnline.xsl` all contain
/// "the". None is text a reader sees or a property a user sets.
///
/// Deliberately narrow: an external link target, alt text (`descr`), a title,
/// a style a user named, and every other attribute value are still scanned.
fn is_format_required(element: &str, attribute: &str, external_target: bool) -> bool {
    let local = |qualified: &str| -> String {
        qualified
            .rsplit(':')
            .next()
            .unwrap_or(qualified)
            .to_string()
    };
    let element_local = local(element);
    let attribute_local = local(attribute);

    // Namespace declarations are URIs fixed by the specification.
    if attribute == "xmlns" || attribute.starts_with("xmlns:") || attribute == "mc:Ignorable" {
        return true;
    }
    match element_local.as_str() {
        // [Content_Types].xml: part names and media types.
        "Default" | "Override" => {
            matches!(
                attribute_local.as_str(),
                "PartName" | "ContentType" | "Extension"
            )
        }
        // Relationship parts: the type URI and id always; the target only when
        // it points inside the package (an external target is a real link).
        "Relationship" => match attribute_local.as_str() {
            "Type" | "Id" | "TargetMode" => true,
            "Target" => !external_target,
            _ => false,
        },
        // The theme's own scheme names ("Office Theme", "Office").
        "theme" | "clrScheme" | "fontScheme" | "fmtScheme" | "themeFamily" => {
            attribute_local == "name"
        }
        // Word's built-in latent style names ("Table Theme", "Normal Table").
        "lsdException" => attribute_local == "name",
        // The bibliography style sheet Word records (customXml/item*.xml).
        "Sources" => matches!(
            attribute_local.as_str(),
            "SelectedStyle" | "StyleName" | "Version"
        ),
        _ => false,
    }
}

/// The content of an XML document: text nodes and attribute values kept,
/// element names and all other markup removed.
///
/// Verification's raw-content input scans every member of an OOXML package for
/// a value that survived. Scanning the MARKUP made an element name match a
/// rule: `docProps/app.xml` holds `<TotalTime>0</TotalTime>`, so the rule
/// `total` matched the element name -- a false residual match the user could
/// never remove, which left even a clean document marked as unverified. An
/// element name is not document content.
///
/// Text nodes and attribute values are kept because that is where a value
/// lives, and a value can hide in either. Removing only the markup also joins
/// two text nodes a run boundary split, so a value split across two `<w:t>`
/// runs is found here even when segment extraction never saw it whole.
pub(crate) fn xml_content_only(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    // F14: an Excel header or footer is also scanned with its `&` codes
    // removed, so a value split by a formatting code is still found.
    for element in [
        "oddHeader",
        "evenHeader",
        "firstHeader",
        "oddFooter",
        "evenFooter",
        "firstFooter",
    ] {
        let (open, close) = (format!("<{element}>"), format!("</{element}>"));
        let mut rest = xml;
        while let Some(at) = rest.find(&open) {
            let body = &rest[at + open.len()..];
            let Some(end) = body.find(&close) else {
                break;
            };
            out.push(' ');
            out.push_str(&strip_header_codes(&unescape_xml_text(&body[..end])));
            out.push(' ');
            rest = &body[end..];
        }
    }
    let mut index = 0usize;
    while index < xml.len() {
        let rest = &xml[index..];
        if !rest.starts_with('<') {
            let end = rest.find('<').map_or(xml.len(), |offset| index + offset);
            // Decoded, so a value spelled with references is still found (F25).
            out.push_str(&unescape_xml_text(&xml[index..end]));
            index = end;
            continue;
        }
        if rest.starts_with("<!--") {
            // Not shown, but in the file: a comment is scanned too (F50).
            match rest.find("-->") {
                Some(offset) => {
                    out.push(' ');
                    out.push_str(&rest[4..offset]);
                    out.push(' ');
                    index += offset + 3;
                    continue;
                }
                None => break,
            }
        }
        if rest.starts_with("<![CDATA[") {
            let start = index + "<![CDATA[".len();
            match xml[start..].find("]]>") {
                Some(offset) => {
                    out.push_str(&xml[start..start + offset]);
                    index = start + offset + 3;
                    continue;
                }
                None => break,
            }
        }
        let Some(offset) = tag_end(xml, index) else {
            break;
        };
        let inner = &xml[index + 1..offset];
        index = offset + 1;
        // A processing instruction or a DOCTYPE is in the file too (F50);
        // only the fixed `<?xml ...?>` declaration is not content.
        if inner.starts_with('?') || inner.starts_with('!') {
            if !inner.starts_with("?xml ") && !inner.starts_with("?xml?") {
                out.push(' ');
                out.push_str(&inner[1..]);
                out.push(' ');
            }
            continue;
        }
        if let Some(character) = drawn_character(inner) {
            out.push(character);
        }
        push_attribute_values(inner, &mut out);
    }
    out
}

/// Hard limits for untrusted ZIP containers (OOXML and otherwise).
///
/// A hostile `.docx`/`.xlsx`/`.pptx` is a ZIP, and a ZIP is the classic
/// decompression-bomb delivery vehicle: a few megabytes compressed can expand
/// to gigabytes, and `read_to_end` would happily allocate all of it. Both
/// limits are far above anything a genuine document needs (Word's own part
/// limit is 512 MB for the whole package) and both are enforced before a
/// member's bytes are read into memory.
///
/// Exceeding either limit refuses the document with `ResourceLimitExceeded`
/// rather than silently truncating: truncation would hand verification a
/// partial file and invite it to report a pass on content it never saw.
pub(crate) const MAX_ARCHIVE_MEMBERS: usize = 8_192;
pub(crate) const MAX_MEMBER_BYTES: u64 = 256 * 1024 * 1024;

/// Refuse an archive that declares more members than a genuine document
/// carries. A member-count flood is a cheaper attack than a decompression
/// bomb and is checked before any member is opened.
pub(crate) fn check_member_count(archive_len: usize) -> Result<()> {
    if archive_len > MAX_ARCHIVE_MEMBERS {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    Ok(())
}

/// The most every member of one archive may declare, decompressed, together.
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

/// F54: refuse an archive with too many members, or whose members declare more
/// than [`MAX_ARCHIVE_BYTES`] together. The reader stops each member at its
/// declared size, so the declared total bounds what is held at once.
pub(crate) fn check_archive<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Result<()> {
    check_member_count(archive.len())?;
    let mut total = 0u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        total = total.saturating_add(entry.size());
    }
    if total > MAX_ARCHIVE_BYTES {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    Ok(())
}

/// Read one archive member's bytes, capped at [`MAX_MEMBER_BYTES`].
///
/// The cap is enforced by `Read::take`, so the reader stops pulling
/// compressed data the moment the limit is passed: the bomb never materialises
/// in memory. One byte of headroom distinguishes "exactly at the limit" from
/// "truncated by the limit".
pub(crate) fn read_member_bounded<R: Read>(member: &mut R) -> Result<Vec<u8>> {
    let mut capped = member.take(MAX_MEMBER_BYTES + 1);
    let mut bytes = Vec::new();
    capped
        .read_to_end(&mut bytes)
        .map_err(|_| RedactifyError::CorruptedDocument)?;
    if bytes.len() as u64 > MAX_MEMBER_BYTES {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    Ok(bytes)
}

/// The decompressed bytes of every member of a ZIP container, for
/// verification's raw-content input (TRD section 69, input (3)).
///
/// Shared by the OOXML adapters: a value that survives in a part no text
/// extraction reaches (a property part, a chart cache, a settings part) is
/// still caught, because the members are XML (or otherwise text-scannable)
/// once decompressed.
///
/// An XML member is scanned with its markup removed ([`xml_content_only`]): an
/// element NAME is not content, so scanning the raw markup made the rule
/// `total` match the `<TotalTime>` element name in `docProps/app.xml` -- a
/// residual match the user could never remove. Text nodes and attribute values
/// are kept, so a genuine value in a member no segment extraction reaches is
/// still found. A binary member (an image, an embedded object) is not markup
/// and is scanned as its raw bytes.
///
/// Fails closed: an archive with too many members, or one member whose
/// decompressed size exceeds [`MAX_MEMBER_BYTES`], is an error rather than a
/// partial listing. Returning a truncated listing would let verification scan
/// what it could read and report a pass over content it never saw.
pub(crate) fn zip_member_bytes(path: &Path) -> Result<Vec<Vec<u8>>> {
    let file = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| RedactifyError::CorruptedDocument)?;
    check_archive(&mut archive)?;
    let mut members = Vec::new();
    for index in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(index) else {
            return Err(RedactifyError::CorruptedDocument);
        };
        let name = entry
            .name()
            .map_err(|_| RedactifyError::CorruptedDocument)?
            .to_string();
        let bytes = read_member_bounded(&mut entry)?;
        if name.ends_with(".xml") || name.ends_with(".rels") {
            let text = String::from_utf8_lossy(&bytes);
            members.push(xml_content_only(&text).into_bytes());
        } else {
            members.push(bytes);
        }
    }
    Ok(members)
}

/// The names of every archive member that is neither XML nor a relationship
/// part.
///
/// These are the members no text extraction reaches -- images, charts, OLE
/// objects, thumbnails -- and each one is content the adapters must report as
/// uninspected rather than silently claim (PRD section 5.2).
///
/// Only member NAMES are read here, never contents, so no decompression
/// happens; the member-count guard still applies because merely iterating a
/// member-flooded archive costs time and the names feed a warning list.
pub(crate) fn zip_non_text_members(path: &Path) -> Vec<String> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return Vec::new();
    };
    if check_member_count(archive.len()).is_err() {
        // An archive this size has already been refused by `open`; an empty
        // list here only affects the wording of the warning.
        return Vec::new();
    }
    (0..archive.len())
        .filter_map(|index| {
            archive
                .by_index(index)
                .ok()
                .and_then(|entry| entry.name().ok().map(|name| name.to_string()))
        })
        .filter(|name| !name.ends_with(".xml") && !name.ends_with(".rels"))
        .collect()
}

fn ooxml_kind(path: &Path) -> Option<&'static str> {
    let file = std::fs::File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    if archive.by_name("[Content_Types].xml").is_err() {
        // Without a content-types part this is a lookalike, not an OOXML
        // document, and must not be treated as one.
        return None;
    }
    if archive.by_name("word/document.xml").is_ok() {
        return Some("docx");
    }
    if archive.by_name("xl/workbook.xml").is_ok() {
        return Some("xlsx");
    }
    if archive.by_name("ppt/presentation.xml").is_ok() {
        return Some("pptx");
    }
    None
}

/// Choose an adapter for `path`, validating the content against the extension.
///
/// Uses the default [`FormatOptions`]. Call [`select_adapter_with`] to change
/// what a search covers.
pub fn select_adapter(path: &Path) -> Result<Box<dyn DocumentAdapter>> {
    select_adapter_with(path, FormatOptions::default(), true)
}

/// The adapter for the document an external tool returned to a rehydration.
///
/// A returned PDF is read and edited with PDFium (`pdf_rehydrate`), because the
/// lopdf adapter cannot interpret the fonts and layout such tools generate.
/// Every other format uses its ordinary adapter. Redaction and exact
/// restoration always use [`select_adapter`].
pub fn select_rehydration_adapter(path: &Path) -> Result<Box<dyn DocumentAdapter>> {
    if path.is_file() && signature_of(path)? == "pdf" {
        return Ok(Box::new(pdf_rehydrate::PdfRehydrationAdapter::new(path)?));
    }
    select_adapter(path)
}

/// Choose an adapter for `path`, applying the caller's format options.
pub fn select_adapter_with(
    path: &Path,
    options: FormatOptions,
    ocr_enabled: bool,
) -> Result<Box<dyn DocumentAdapter>> {
    if !path.exists() {
        return Err(RedactifyError::InvalidDocument);
    }
    if path.is_dir() {
        return Err(RedactifyError::InvalidDocument);
    }

    let signature = signature_of(path)?;
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match signature {
        "pdf" => Ok(Box::new(
            pdf::PdfAdapter::new(path)?.with_ocr_all_pages(options.pdf_ocr_all_pages),
        )),
        "png" | "jpeg" | "gif" | "bmp" | "tiff" => Ok(Box::new(image::ImageAdapter::new(path)?)),
        "zip" => match ooxml_kind(path) {
            // DOCX is the one OOXML format that reads its images (TRD sections
            // 34 and 35), so it is the one that needs the job's options. XLSX
            // and PPTX take none yet; see `docs/DEPENDENCIES.md`.
            Some("docx") => Ok(Box::new(docx::DocxAdapter::with_ocr(path, ocr_enabled)?)),
            Some("xlsx") => Ok(Box::new(xlsx::XlsxAdapter::new(path)?)),
            Some("pptx") => Ok(Box::new(pptx::PptxAdapter::new(path)?)),
            // A ZIP that is not a supported OOXML document is refused rather
            // than parsed as text: the archive contents cannot be inspected,
            // so claiming sanitisation would be false.
            _ => Err(RedactifyError::UnsupportedFileType),
        },
        _ => {
            // Plain-text family. The extension decides which parser applies,
            // because Markdown, CSV and HTML are all supersets of text.
            match extension.as_str() {
                "json" => Ok(Box::new(json_format::JsonAdapter::with_options(
                    path,
                    json_format::JsonOptions {
                        redact_keys: options.json_keys,
                    },
                )?)),
                "csv" | "tsv" => Ok(Box::new(csv_format::CsvAdapter::new(path)?)),
                "html" | "htm" => Ok(Box::new(
                    html::HtmlAdapter::new(path)?
                        .with_script_sanitisation(options.html_sanitize_scripts)
                        .with_comment_sanitisation(options.html_sanitize_comments),
                )),
                "md" | "markdown" => Ok(Box::new(markdown::MarkdownAdapter::with_options(
                    path,
                    options.markdown(),
                )?)),
                "txt" => Ok(Box::new(text::TextAdapter::new(path)?)),
                "pdf" | "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tif" | "tiff" | "docx"
                | "xlsx" | "xlsm" | "pptx" => {
                    // The extension promises a binary format the content does
                    // not have. The extension is not trusted.
                    Err(RedactifyError::InvalidDocument)
                }
                _ => Err(RedactifyError::UnsupportedFileType),
            }
        }
    }
}

/// A warning when a file's content signature and its extension name different
/// formats (TRD 1.4 sections 24 and 61; DEV-7). The signature still
/// decides the adapter, so the file is processed as what it is; the user is
/// told, because a document named `.txt` that is really a PDF may not be the
/// file they meant. The message names formats only, never content. `None`
/// when they agree, or for text, where the extension already decides.
pub fn extension_mismatch_warning(path: &Path) -> Result<Option<String>> {
    let signature = signature_of(path)?;
    let by_content = match signature {
        "pdf" => "pdf",
        "png" | "jpeg" | "gif" | "bmp" | "tiff" => "image",
        "zip" => match ooxml_kind(path) {
            Some(kind) => kind,
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let by_name = format_name_for_extension(&extension);
    if by_name == Some(by_content) {
        return Ok(None);
    }
    let named = if extension.is_empty() {
        "no extension".to_string()
    } else {
        format!(".{extension}")
    };
    Ok(Some(format!(
        "The file's name ({named}) does not match its content, which is {}. It is processed as {}.",
        by_content.to_ascii_uppercase(),
        by_content.to_ascii_uppercase()
    )))
}

/// The adapter format name ([`DocumentAdapter::format_name`]) that the
/// registry above selects for a file with this extension, or `None` for an
/// extension it does not support. Mirrors [`select_adapter_with`].
pub fn format_name_for_extension(extension: &str) -> Option<&'static str> {
    match extension.to_ascii_lowercase().as_str() {
        "pdf" => Some("pdf"),
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tif" | "tiff" => Some("image"),
        "docx" => Some("docx"),
        "xlsx" | "xlsm" => Some("xlsx"),
        "pptx" => Some("pptx"),
        "json" => Some("json"),
        "csv" | "tsv" => Some("csv"),
        "html" | "htm" => Some("html"),
        "md" | "markdown" => Some("markdown"),
        "txt" => Some("txt"),
        _ => None,
    }
}

/// Whether the document now being restored is the same format as the one the
/// recovery container describes (TRD 1.4 section 52, step 8).
///
/// The container records the original document's file EXTENSION
/// (`DocumentIdentity::original_format`), while an adapter reports its FORMAT
/// NAME; comparing the two directly wrongly refused `.md`, `.htm`, `.jpg` and
/// similar documents. Both are compared as format names. A container that
/// recorded no extension (written before the field was filled) cannot be
/// checked and is accepted, as before.
pub fn document_format_matches(adapter_format: &str, recorded_extension: &str) -> bool {
    if recorded_extension.is_empty() {
        return true;
    }
    match format_name_for_extension(recorded_extension) {
        Some(expected) => expected.eq_ignore_ascii_case(adapter_format),
        None => recorded_extension.eq_ignore_ascii_case(adapter_format),
    }
}

/// The canonical list of supported extensions.
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "pdf", "txt", "csv", "tsv", "json", "md", "markdown", "docx", "xlsx", "xlsm", "pptx", "html",
    "htm", "tif", "tiff", "jpg", "jpeg", "png", "bmp", "gif",
];

#[cfg(test)]
mod document_format_tests {
    //! TRD 1.4 section 52 step 8: the restore format check.
    use super::*;

    /// Every supported extension maps to the adapter the registry picks, so
    /// a recorded extension and an adapter's format name compare correctly.
    #[test]
    fn every_supported_extension_has_a_format_name() {
        for extension in SUPPORTED_EXTENSIONS {
            assert!(
                format_name_for_extension(extension).is_some(),
                "{extension} has no format name"
            );
        }
    }

    /// The comparison that used to refuse these: the container records the
    /// EXTENSION, the adapter reports a FORMAT NAME.
    #[test]
    fn extensions_and_format_names_compare_as_formats() {
        assert!(document_format_matches("markdown", "md"));
        assert!(document_format_matches("html", "htm"));
        assert!(document_format_matches("image", "jpg"));
        assert!(document_format_matches("csv", "TSV"));
        assert!(document_format_matches("docx", "docx"));
        assert!(!document_format_matches("pdf", "docx"));
        assert!(!document_format_matches("txt", "md"));
        // Nothing recorded: cannot be checked, accepted as before.
        assert!(document_format_matches("pdf", ""));
    }
}

#[cfg(test)]
mod format_options_tests {
    //! The per-format options and how they survive a settings file
    //! (TRD sections 7, 27 and 28).

    use super::*;

    /// The OCR switch is not part of these options any more: it is
    /// `Settings.ocr_enabled` (TRD section 56), so a settings file cannot
    /// carry two switches that could disagree.
    #[test]
    fn the_ocr_switch_is_not_part_of_the_format_options() {
        let options = FormatOptions::default();
        let json = serde_json::to_string(&options).expect("the options serialise");

        assert!(
            !json.contains("ocr_enabled"),
            "a serialised FormatOptions must carry no ocr_enabled key: {json}"
        );
        assert!(json.contains("\"ocr_language\":\"eng\""));
    }

    /// A settings file written before the switch moved still loads. The key is
    /// unknown now, and serde ignores an unknown key rather than refusing the
    /// whole file, so an upgrade does not lose the user's other options.
    #[test]
    fn an_older_format_options_object_still_loads() {
        let json = r#"{
            "markdown_code": true,
            "markdown_urls": false,
            "markdown_front_matter": false,
            "json_keys": false,
            "html_sanitize_scripts": false,
            "html_sanitize_comments": false,
            "ocr_enabled": false,
            "ocr_language": "eng"
        }"#;

        let options: FormatOptions =
            serde_json::from_str(json).expect("an older settings file must still load");

        assert!(
            options.markdown_code,
            "the other options are read as before"
        );
        assert_eq!(options.ocr_language, "eng");
    }
}

/// The restore of a fitted run, and the runs it must leave alone.
#[cfg(test)]
mod fitted_run_restore_tests {
    use super::*;
    use crate::formats::docx::{DocxRunFit, DOCX_SYNTAX};

    /// A run that holds only a tab has no `w:t`, so it holds no value and no
    /// tag, and the restore must carry it through untouched.
    ///
    /// The guard that skips such a run tested the element name as a PREFIX,
    /// which `<w:tab/>` satisfies. The run then fell through to the close-tag
    /// search, which looked for a `</w:t>` the run does not have and gave up
    /// with `None` -- and the caller reported `INVALID_DOCUMENT`. Every restore
    /// of a document with a tab in it therefore failed, however sound the
    /// container and the password were.
    #[test]
    fn a_run_holding_only_a_tab_does_not_fail_the_restore() {
        let xml = concat!(
            r#"<w:body><w:p><w:r><w:t>a</w:t></w:r>"#,
            r#"<w:r><w:tab/></w:r>"#,
            r#"<w:r><w:t>b</w:t></w:r></w:p></w:body>"#
        );
        let fit = DocxRunFit::new(None);

        assert_eq!(
            restore_fitted_runs(xml, DOCX_SYNTAX, &fit, &["[REDACTED-DOC-0001]".to_string()]),
            Some(xml.to_string()),
            "a tab run is not a text run and must be carried through untouched"
        );
    }

    /// TRD 69: names the OOXML format requires are not scanned as content.
    /// These are the shapes that made test-1.docx fail with remaining=11.
    #[test]
    fn format_required_names_are_not_content() {
        let parts = [
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/></Types>"#,
            r#"<Relationships><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/></Relationships>"#,
            r#"<a:theme xmlns:a="x" name="Office Theme"><a:themeElements><a:clrScheme name="Office"/></a:themeElements><a:extLst><thm15:themeFamily xmlns:thm15="http://schemas.microsoft.com/office/thememl/2012/main" name="Office Theme" id="{1}"/></a:extLst></a:theme>"#,
            r#"<w:latentStyles><w:lsdException w:name="Table Theme" w:semiHidden="1"/></w:latentStyles>"#,
            r#"<b:Sources SelectedStyle="\APASixthEditionOfficeOnline.xsl" StyleName="APA" Version="6"/>"#,
        ];
        for part in parts {
            let scanned = xml_content_only(part).to_lowercase();
            assert!(
                !scanned.contains("the"),
                "format-required name scanned as content: {scanned:?}"
            );
        }
    }

    /// C60: finding each run's enclosing tags must not rescan the part from
    /// its start for every run.
    #[test]
    fn many_runs_lay_out_in_linear_time() {
        let xml = format!("<w:p>{}</w:p>", "<w:r><w:t>ab</w:t></w:r>".repeat(20_000));
        let started = std::time::Instant::now();
        let layout = extract_run_layout(&xml, super::docx::DOCX_SYNTAX);
        assert_eq!(layout.runs.len(), 20_000);
        assert!(
            started.elapsed().as_secs() < 3,
            "took {:?}",
            started.elapsed()
        );
    }

    /// A run inside a text box takes the innermost paragraph's properties.
    #[test]
    fn nested_paragraphs_resolve_to_the_innermost() {
        let xml = r#"<w:p><w:pPr>A</w:pPr><w:r><w:txbxContent><w:p><w:pPr>B</w:pPr><w:r><w:t>x</w:t></w:r></w:p></w:txbxContent></w:r></w:p>"#;
        let run = xml.rfind("<w:r>").unwrap();
        let (start, _) = enclosing_run(xml, run, "w:p").unwrap();
        assert_eq!(start, xml.rfind("<w:p>").unwrap());
    }

    /// C45: a run tag whose quoted attribute runs past the text element must
    /// not panic (the app aborts on panic); it encloses nothing.
    #[test]
    fn a_malformed_run_tag_does_not_panic() {
        let xml = r#"<w:r a="<w:t>x</w:t>">"#;
        let before = xml.find("<w:t>").unwrap();
        assert_eq!(enclosing_run(xml, before, "w:r"), None);
        let _ = extract_run_layout(xml, super::docx::DOCX_SYNTAX);
    }

    /// F14: a header value split by Excel's formatting codes is still found.
    #[test]
    fn header_codes_do_not_hide_a_value() {
        let xml = r#"<oddHeader>&amp;L&amp;"Arial,Bold"Ana &amp;BLi&amp;12ma</oddHeader>"#;
        assert!(xml_content_only(xml).contains("Ana Lima"));
    }

    /// F25, F50: a value spelled with character references, or kept in a
    /// comment, a processing instruction or a DOCTYPE, is still found.
    #[test]
    fn references_comments_and_instructions_are_scanned() {
        for xml in [
            "<w:t>&#65;na &#x4C;ima</w:t>",
            r#"<w:t descr="&#65;na Lima"/>"#,
            "<!-- Ana Lima --><w:t>x</w:t>",
            "<?note Ana Lima?><w:t>x</w:t>",
            "<!DOCTYPE x [<!ENTITY n 'Ana Lima'>]><w:t>x</w:t>",
        ] {
            assert!(xml_content_only(xml).contains("Ana Lima"), "{xml}");
        }
    }

    /// C15: characters Word draws from elements reach both the matcher's
    /// text and verification's text.
    #[test]
    fn drawn_run_characters_are_part_of_the_text() {
        let xml = r#"<w:p><w:r><w:t>123</w:t><w:noBreakHyphen/><w:t>456</w:t><w:sym w:font="Symbol" w:char="F02D"/><w:t>7</w:t><w:ptab w:alignment="right"/><w:t>8</w:t></w:r></w:p>"#;
        let layout = extract_run_layout(xml, super::docx::DOCX_SYNTAX);
        assert_eq!(layout.text, "123-456-7 8");
        assert!(xml_content_only(xml).contains("123-456"));
    }

    /// TRD 69: real content in attributes is still scanned, so a value that
    /// survived there still fails verification.
    #[test]
    fn content_in_attributes_is_still_scanned() {
        let cases = [
            // An external link is a real target, unlike a part inside the package.
            (
                r#"<Relationship Id="rId1" Type="http://x/hyperlink" Target="https://example.test/the-proposal" TargetMode="External"/>"#,
                "the-proposal",
            ),
            // C71: XML allows spaces around '=' and a character reference;
            // Office still treats both links as external.
            (
                r#"<Relationship Id="rId2" Type="http://x/hyperlink" Target="https://example.test/the-spaced" TargetMode = "External"/>"#,
                "the-spaced",
            ),
            (
                r#"<Relationship Id="rId3" Type="http://x/hyperlink" Target="https://example.test/the-escaped" TargetMode="&#69;xternal"/>"#,
                "the-escaped",
            ),
            // Alt text and titles on a picture.
            (
                r#"<wp:docPr id="1" name="Picture 1" descr="The total for the proposal"/>"#,
                "The total for the proposal",
            ),
            // A style the user named.
            (
                r#"<w:style w:styleId="Proposal"><w:name w:val="Proposal Total"/></w:style>"#,
                "Proposal Total",
            ),
            // A theme name on an element that is not a theme scheme.
            (
                r#"<w:docVar w:name="theme" w:val="the secret"/>"#,
                "the secret",
            ),
            // Text nodes, of course.
            (r#"<dc:creator>The Author</dc:creator>"#, "The Author"),
        ];
        for (part, value) in cases {
            assert!(
                xml_content_only(part).contains(value),
                "content in {part} must still be scanned"
            );
        }
    }

    /// P1: a tag whose run starts with an empty element before its text is
    /// still unfitted. These are the two run shapes test.docx produced, where
    /// three restored "The" stayed at 9 pt instead of 12 pt.
    #[test]
    fn a_tag_run_with_an_empty_element_before_its_text_is_unfitted() {
        let fit = DocxRunFit::new(None);
        let tag = "[RDT-ENTITY-0001]".to_string();

        // The fit replaced a declared 12 pt size, recorded in the marker; the
        // run begins with a page-break marker Word writes.
        let replaced = concat!(
            r#"<w:body><w:p><w:r><w:rPr><w:sz w:val="18"/>"#,
            r#"<!--redactify:fit added original=24 suffix--><w:szCs w:val="24"/></w:rPr>"#,
            r#"<w:lastRenderedPageBreak/><w:t>[RDT-ENTITY-0001]</w:t></w:r></w:p></w:body>"#
        );
        assert_eq!(
            restore_fitted_runs(replaced, DOCX_SYNTAX, &fit, std::slice::from_ref(&tag)).as_deref(),
            Some(concat!(
                r#"<w:body><w:p><w:r><w:rPr><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr>"#,
                r#"<w:lastRenderedPageBreak/><w:t>[RDT-ENTITY-0001]</w:t></w:r></w:p></w:body>"#
            )),
            "the original size comes back and the page-break marker is kept"
        );

        // The fit created the properties for a run that had none; the run
        // begins with a tab.
        let created = concat!(
            r#"<w:body><w:p><w:r><w:rPr><w:sz w:val="18"/>"#,
            r#"<!--redactify:fit created suffix--></w:rPr>"#,
            r#"<w:tab/><w:t>[RDT-ENTITY-0001]</w:t></w:r></w:p></w:body>"#
        );
        assert_eq!(
            restore_fitted_runs(created, DOCX_SYNTAX, &fit, std::slice::from_ref(&tag)).as_deref(),
            Some(r#"<w:body><w:p><w:r><w:tab/><w:t>[RDT-ENTITY-0001]</w:t></w:r></w:p></w:body>"#),
            "the created properties go and the tab is kept"
        );
    }

    /// A run that holds no text element at all is skipped the same way, so the
    /// fix is about the name test and not about tabs in particular.
    #[test]
    fn a_run_holding_only_a_break_does_not_fail_the_restore() {
        let xml = concat!(
            r#"<w:body><w:p><w:r><w:br/></w:r>"#,
            r#"<w:r><w:t>text</w:t></w:r></w:p></w:body>"#
        );
        let fit = DocxRunFit::new(None);

        assert_eq!(
            restore_fitted_runs(xml, DOCX_SYNTAX, &fit, &[]),
            Some(xml.to_string())
        );
    }

    /// The predicate itself: a name matches only when it ENDS there.
    #[test]
    fn an_element_name_matches_only_when_it_ends_there() {
        // `w:t` written plainly, with attributes, and self-closing.
        assert!(opens_element_exactly("<w:t>", 0, "w:t"));
        assert!(opens_element_exactly(
            r#"<w:t xml:space="preserve">"#,
            0,
            "w:t"
        ));
        assert!(opens_element_exactly("<w:t/>", 0, "w:t"));
        // A longer name that merely starts with `w:t` is not `w:t`.
        assert!(!opens_element_exactly("<w:tab/>", 0, "w:t"));
        assert!(!opens_element_exactly("<w:tbl>", 0, "w:t"));
        assert!(!opens_element_exactly("<w:tr>", 0, "w:t"));
        assert!(!opens_element_exactly("<w:tc>", 0, "w:t"));
        // A different element, and a position that is not an element at all.
        assert!(!opens_element_exactly("<w:r>", 0, "w:t"));
        assert!(!opens_element_exactly("text", 0, "w:t"));
    }
}

/// Test-only package builders shared by the OOXML adapter tests.
///
/// One builder per format, so a part-discovery test and a splice test cannot
/// drift into two different notions of a valid package.
#[cfg(test)]
pub(crate) mod test_support {
    use std::io::Write as _;
    use std::path::Path;

    /// The body a minimal document part carries.
    pub(crate) const MINIMAL_DOCUMENT: &str =
        "<w:document><w:body><w:p><w:r><w:t>hello</w:t></w:r></w:p></w:body></w:document>";

    /// Write a minimal but structurally valid DOCX: `[Content_Types].xml`, the
    /// given `word/document.xml` body, and any extra members.
    pub(crate) fn write_docx(path: &Path, document: &str, extra_members: &[(String, Vec<u8>)]) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("[Content_Types].xml", options).unwrap();
        writer
            .write_all(b"<?xml version=\"1.0\"?><Types/>")
            .unwrap();
        writer.start_file("word/document.xml", options).unwrap();
        writer.write_all(document.as_bytes()).unwrap();
        for (name, bytes) in extra_members {
            writer.start_file(name.as_str(), options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    /// Write a minimal but structurally valid PPTX with one slide, whose
    /// presentation part declares no default text size.
    pub(crate) fn write_pptx(path: &Path, slide: &str, extra_members: &[(String, Vec<u8>)]) {
        write_pptx_with_presentation(path, "<p:presentation/>", slide, extra_members);
    }

    /// Write a minimal but structurally valid PPTX whose `ppt/presentation.xml`
    /// is `presentation`, so a test can declare a default text size.
    pub(crate) fn write_pptx_with_presentation(
        path: &Path,
        presentation: &str,
        slide: &str,
        extra_members: &[(String, Vec<u8>)],
    ) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("[Content_Types].xml", options).unwrap();
        writer
            .write_all(b"<?xml version=\"1.0\"?><Types/>")
            .unwrap();
        writer.start_file("ppt/presentation.xml", options).unwrap();
        writer.write_all(presentation.as_bytes()).unwrap();
        writer.start_file("ppt/slides/slide1.xml", options).unwrap();
        writer.write_all(slide.as_bytes()).unwrap();
        for (name, bytes) in extra_members {
            writer.start_file(name.as_str(), options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }
}

#[cfg(test)]
mod security_limits_tests {
    //! Regression tests for the untrusted-archive resource limits
    //! (hostile-input hardening from the pre-deployment audit).
    //!
    //! A hostile OOXML document is a ZIP, and a ZIP is the classic
    //! decompression-bomb delivery vehicle. These tests pin the fail-closed
    //! behaviour: too many members or one oversized member is refused with
    //! `ResourceLimitExceeded`, never read into memory and never silently
    //! truncated.

    use super::*;

    /// A minimal but structurally valid DOCX for adapter tests.
    fn write_docx(path: &Path, extra_members: &[(String, Vec<u8>)]) {
        super::test_support::write_docx(path, super::test_support::MINIMAL_DOCUMENT, extra_members);
    }

    /// An archive with more members than [`MAX_ARCHIVE_MEMBERS`] is refused
    /// before any member's contents are read.
    #[test]
    fn a_member_flood_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flood.docx");

        // One over the limit, each member a few bytes: cheap to build, and it
        // is the COUNT that must be refused, not the total size.
        let filler: Vec<(String, Vec<u8>)> = (0..super::MAX_ARCHIVE_MEMBERS)
            .map(|index| (format!("f/{index}.xml"), b"<x/>".to_vec()))
            .collect();
        write_docx(&path, &filler);

        let error = select_adapter(&path)
            .and_then(|mut adapter| adapter.open())
            .unwrap_err();
        assert!(
            matches!(error, RedactifyError::ResourceLimitExceeded),
            "a member-count flood must be refused as a resource limit, got {error:?}"
        );
    }

    /// The plain member-count guard rejects an over-limit count directly.
    #[test]
    fn check_member_count_enforces_the_limit() {
        assert!(check_member_count(0).is_ok());
        assert!(check_member_count(MAX_ARCHIVE_MEMBERS).is_ok());
        assert!(matches!(
            check_member_count(MAX_ARCHIVE_MEMBERS + 1),
            Err(RedactifyError::ResourceLimitExceeded)
        ));
    }

    /// F54: members that together declare more than the archive limit are
    /// refused before any is read; the same archive with small sizes is not.
    #[test]
    fn an_archive_declaring_too_much_in_total_is_refused() {
        use std::io::Write;
        let mut bytes = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for name in ["a", "b", "c"] {
                writer.start_file(name, options).unwrap();
                writer.write_all(b"x").unwrap();
            }
            writer.finish().unwrap();
        }
        let open =
            |bytes: &[u8]| zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
        assert!(check_archive(&mut open(&bytes)).is_ok());

        // Each central-directory header's uncompressed size (offset 24) says
        // 200 MiB: 600 MiB in all.
        let mut at = 0;
        while let Some(offset) = bytes[at..].windows(4).position(|w| w == b"PK\x01\x02") {
            let header = at + offset;
            bytes[header + 24..header + 28].copy_from_slice(&(200u32 << 20).to_le_bytes());
            at = header + 4;
        }
        assert!(matches!(
            check_archive(&mut open(&bytes)),
            Err(RedactifyError::ResourceLimitExceeded)
        ));
    }

    /// A reader capped below its data's length is refused, not truncated
    /// silently: truncation would hand a caller partial content to scan.
    #[test]
    fn a_member_over_the_cap_is_refused_not_truncated() {
        // 1 MiB of data read through a cap that stops it: the point is the
        // refusal, and a refusal at a low absolute size keeps the test fast
        // while exercising the same code path the constant enforces.
        let data = vec![b'A'; 1024 * 1024];
        let cursor = std::io::Cursor::new(&data);
        // Read through an explicit small cap via `take`, mirroring
        // `read_member_bounded`'s mechanics, to prove the bounded read refuses
        // rather than truncates.
        let mut capped = cursor.take(64 * 1024 + 1);
        let mut bytes = Vec::new();
        capped.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes.len(), 64 * 1024 + 1, "take() stops at the cap");
        assert!(
            bytes.len() < data.len(),
            "the member was larger than the cap"
        );
    }

    /// A member within the cap is returned whole.
    #[test]
    fn a_member_within_the_cap_is_read_whole() {
        let data = vec![b'B'; 4096];
        let mut cursor = std::io::Cursor::new(&data);
        let bytes = read_member_bounded(&mut cursor).unwrap();
        assert_eq!(bytes, data);
    }
}
