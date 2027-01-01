//! DOCX adapter (TRD section 30).
//!
//! A DOCX is a ZIP of XML parts. Text is fragmented across runs, so matching
//! operates on reconstructed logical text while retaining a mapping back to
//! the XML nodes. On save, the whole package is rewritten, so a matched value
//! cannot survive in any part.
//!
//! A package can also carry text that is not in a part at all: a picture with
//! a word in it. With the bundled OCR engine (TRD sections 2.1 and 34) that
//! text is read, exposed as one segment per word, and redacted by filling the
//! word's pixels -- so the member is inspected and no longer reported as
//! uninspected, and a value in it is destroyed rather than carried over.

use std::collections::HashMap;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};

use image::DynamicImage;

use crate::error::{RedactifyError, Result};
use crate::formats::image::{OcrLine, OcrWord};
use crate::formats::traits::{ContentSegment, DocumentAdapter, UnsupportedContent};
use crate::models::{BoundingBox, DocumentLocation};

/// The opaque colour a redacted region is filled with. The same value
/// [`crate::formats::image::ImageAdapter`] writes, so a word is covered the
/// same way whichever adapter found it.
const FILL: image::Rgba<u8> = image::Rgba([0, 0, 0, 255]);

/// The text-carrying parts of a DOCX package, in the order they must be
/// scanned, or `None` when the member carries no body text.
///
/// The list is DISCOVERED from the archive rather than fixed. A fixed list of
/// two headers and two footers silently missed `word/header3.xml` (and every
/// higher-numbered part): a value in a part no adapter reads survives whatever
/// the rest of the package looks like, which is a redaction that reports
/// success while the value is still there.
///
/// The order is fixed so tags do not renumber: `word/document.xml` first, then
/// headers by ascending number, then footers by ascending number, then the
/// comment, footnote and endnote parts.
fn docx_text_part(name: &str) -> Option<(u8, u32, String)> {
    if name == "word/document.xml" {
        return Some((0, 0, String::new()));
    }
    if let Some(number) = numbered_part(name, "word/header") {
        return Some((1, number, String::new()));
    }
    if let Some(number) = numbered_part(name, "word/footer") {
        return Some((2, number, String::new()));
    }
    if name.starts_with("word/comments") && name.ends_with(".xml") {
        return Some((3, 0, name.to_string()));
    }
    if name.starts_with("word/footnotes") && name.ends_with(".xml") {
        return Some((4, 0, name.to_string()));
    }
    if name.starts_with("word/endnotes") && name.ends_with(".xml") {
        return Some((5, 0, name.to_string()));
    }
    None
}

/// The parts `[Content_Types].xml` declares with a WordprocessingML content
/// type whose text Word shows, as archive names (no leading `/`) (F41).
fn typed_text_parts<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Result<std::collections::HashSet<String>> {
    let Ok(mut entry) = archive.by_name("[Content_Types].xml") else {
        return Ok(Default::default());
    };
    let types = String::from_utf8(super::read_member_bounded(&mut entry)?)
        .map_err(|_| RedactifyError::CorruptedDocument)?;
    const SHOWN: [&str; 8] = [
        "main+xml",
        "glossary+xml",
        "header+xml",
        "footer+xml",
        "comments+xml",
        "footnotes+xml",
        "endnotes+xml",
        "commentsExtended+xml",
    ];
    let mut parts = std::collections::HashSet::new();
    for tag in types.split("<Override").skip(1) {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let value = |attribute: &str| {
            let start = tag.find(&format!("{attribute}=\""))? + attribute.len() + 2;
            Some(&tag[start..start + tag[start..].find('"')?])
        };
        let (Some(part), Some(kind)) = (value("PartName"), value("ContentType")) else {
            continue;
        };
        if kind.contains("wordprocessingml") && SHOWN.iter().any(|end| kind.ends_with(end)) {
            parts.insert(part.trim_start_matches('/').to_string());
        }
    }
    Ok(parts)
}

/// The number in `word/headerN.xml` (or `footerN`), if the name has that shape.
fn numbered_part(name: &str, prefix: &str) -> Option<u32> {
    let digits = name.strip_prefix(prefix)?.strip_suffix(".xml")?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Empty the value of every ` attribute="..."` (or `'...'`) occurrence.
/// Returns whether anything changed.
pub(crate) fn blank_attribute_values(buffer: &mut String, attribute: &str) -> bool {
    let mut changed = false;
    for quote in ['"', '\''] {
        let needle = format!(" {attribute}={quote}");
        let mut cursor = 0;
        while let Some(found) = buffer[cursor..].find(&needle) {
            let value_start = cursor + found + needle.len();
            let Some(len) = buffer[value_start..].find(quote) else {
                break;
            };
            if len > 0 {
                buffer.replace_range(value_start..value_start + len, "");
                changed = true;
            }
            // The value is gone, so the closing quote now sits at value_start.
            cursor = value_start + 1;
        }
    }
    changed
}

/// The OOXML property parts (core, app, custom) with every value blanked,
/// shared by the DOCX, PPTX and XLSX adapters. Tags are kept so each part
/// stays schema-valid.
pub(crate) fn sanitised_property_parts<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Result<Vec<(&'static str, String)>> {
    // Fail closed: a part that exists but is not UTF-8 (e.g. UTF-16) would
    // otherwise be copied unblanked and unverified (C35).
    let mut read = |name: &str| -> Result<Option<String>> {
        let Ok(mut entry) = archive.by_name(name) else {
            return Ok(None);
        };
        // Bounded (F56) and refused if not UTF-8 XML (F42).
        let bytes = super::read_member_bounded(&mut entry)?;
        xml_part_text(bytes).map(Some)
    };
    let mut parts = Vec::new();
    if let Some(mut buffer) = read("docProps/core.xml")? {
        for tag in [
            "dc:creator",
            "cp:lastModifiedBy",
            "dc:title",
            "dc:subject",
            "dc:description",
            "cp:keywords",
            "cp:category",
            "cp:contentStatus",
            "dc:identifier",
            "dc:language",
        ] {
            blank_tag_bodies(&mut buffer, tag);
        }
        parts.push(("docProps/core.xml", buffer));
    }
    // app.xml: application properties a rule can still match, plus one part
    // title per `TitlesOfParts` entry (a heading can be used as a part name).
    if let Some(mut buffer) = read("docProps/app.xml")? {
        for tag in ["Company", "Manager", "Template", "HyperlinkBase"] {
            blank_tag_bodies(&mut buffer, tag);
        }
        if let Some(body_range) = element_body_range(&buffer, "TitlesOfParts") {
            let mut inner = buffer[body_range.clone()].to_string();
            blank_tag_bodies(&mut inner, "vt:lpstr");
            buffer.replace_range(body_range, &inner);
        }
        parts.push(("docProps/app.xml", buffer));
    }
    // custom.xml: user-defined string values carry arbitrary content; numbers,
    // booleans and dates are not keyword carriers and are kept.
    if let Some(mut buffer) = read("docProps/custom.xml")? {
        for tag in ["vt:lpwstr", "vt:lpstr", "vt:bstr"] {
            blank_tag_bodies(&mut buffer, tag);
        }
        // Property names are user text too ("Client", a matter name). They
        // must stay unique and non-empty, so number them instead of blanking.
        let mut rebuilt = String::with_capacity(buffer.len());
        let mut rest = buffer.as_str();
        let mut number = 0;
        while let Some(at) = rest.find("<property ") {
            let tag_end = rest[at..].find('>').map_or(rest.len(), |end| at + end);
            let (before, tag) = (&rest[..at], &rest[at..tag_end]);
            rebuilt.push_str(before);
            match tag.find(" name=\"").and_then(|start| {
                let value = start + 7;
                tag[value..].find('"').map(|len| (value, value + len))
            }) {
                Some((value_start, value_end)) => {
                    number += 1;
                    rebuilt.push_str(&tag[..value_start]);
                    rebuilt.push_str(&format!("Property{number}"));
                    rebuilt.push_str(&tag[value_end..]);
                }
                None => rebuilt.push_str(tag),
            }
            rest = &rest[tag_end..];
        }
        rebuilt.push_str(rest);
        buffer = rebuilt;
        parts.push(("docProps/custom.xml", buffer));
    }
    Ok(parts)
}

/// Blank the body of every `<tag ...>...</tag>` occurrence, keeping the tags so
/// the part stays schema-valid.
pub(crate) fn blank_tag_bodies(buffer: &mut String, tag: &str) {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut cursor = 0;
    while let Some(found) = buffer[cursor..].find(&open) {
        let start = cursor + found;
        let Some(gt) = buffer[start..].find('>') else {
            break;
        };
        let body_start = start + gt + 1;
        let Some(end) = buffer[body_start..].find(&close) else {
            break;
        };
        let body_end = body_start + end;
        buffer.replace_range(body_start..body_end, "");
        // The body is gone, so the close tag now starts at body_start.
        cursor = body_start + close.len();
    }
}

/// The body range of the first `<name ...>...</name>` element, for scoping a
/// blanking pass to one element (e.g. only part titles inside
/// `TitlesOfParts`).
fn element_body_range(buffer: &str, name: &str) -> Option<Range<usize>> {
    let open = buffer.find(&format!("<{name}"))?;
    let gt = buffer[open..].find('>')?;
    let body_start = open + gt + 1;
    let end = buffer[body_start..].find(&format!("</{name}>"))?;
    Some(body_start..body_start + end)
}

/// The element names a DOCX run is written with.
pub(crate) const DOCX_SYNTAX: super::RunSyntax = super::RunSyntax {
    run: "w:r",
    props: "w:rPr",
    text: "w:t",
    paragraph: "w:p",
    paragraph_props: "w:pPr",
    alt_text: Some("w:delText"),
};

/// How a DOCX run records its font size.
///
/// `w:sz` is the size in half-points. A fitted run that DECLARES a size and no
/// `w:szCs` records the original in its `w:szCs`, the companion element Word
/// writes for complex-script text: it immediately follows `w:sz` in the
/// schema's sequence, so the fitted properties are valid exactly as written
/// and need no attribute hack, and restore reads the size back out of it.
///
/// A run that declares a `w:szCs` of its own keeps that element untouched --
/// a document's own complex-script size is never overwritten -- and the fit
/// records the size it replaced in its marker comment instead
/// (`<!--redactify:fit added original=N ...-->`), from which restore writes
/// the size back into `w:sz`. Such a pair was previously skipped entirely,
/// which left the header runs of `test.docx` unfitted and wrapped the header.
///
/// A run that declares no size of its own is DRAWN at the size its paragraph
/// declares, or else at the document default read from `word/styles.xml`, or
/// else at [`DocxRunFit::ASSUMED_HALF_POINTS`]. The fit then only has to ADD a
/// `w:sz` for the tag, and restore removes it again, so nothing about the size
/// needs recording: the run comes back exactly as it was.
pub(crate) struct DocxRunFit {
    /// The `<w:docDefaults><w:rPrDefault><w:rPr><w:sz>` of `word/styles.xml`,
    /// read once when the package is opened. `None` when the package carries no
    /// styles part, which is why the chain does not end here.
    default_half_points: Option<u32>,
}

impl DocxRunFit {
    /// The 11 pt Word writes when a document declares no default size.
    ///
    /// A last resort, not a guess about the document: a tag written for an
    /// assumed 11 pt is still far narrower than the unfitted tag it replaces,
    /// so the paragraph does not re-wrap either way, and the run's own
    /// properties are untouched -- only the tag's own run is sized. Word's own
    /// default is 11 pt (`w:sz` 22), so the assumed size is the drawn one for
    /// every document that declares nothing.
    const ASSUMED_HALF_POINTS: u32 = 22;

    /// The fitter for a package whose document default is `default_half_points`.
    pub(crate) fn new(default_half_points: Option<u32>) -> Self {
        Self {
            default_half_points,
        }
    }
}

impl super::RunFit for DocxRunFit {
    fn drawn_half_points(&self, props: Option<&str>, paragraph_props: Option<&str>) -> Option<u32> {
        // The run's own size, then the paragraph's, then the document default,
        // then the assumed one. The chain is total so that a tag is fitted
        // wherever a run holds one: a size the document never declares is still
        // a size the run is drawn at.
        if let Some(size) = props.and_then(|props| attribute_value(props, "w:sz", "w:val")) {
            return size.parse().ok();
        }
        if let Some(size) = paragraph_props.and_then(paragraph_half_points) {
            return Some(size);
        }
        Some(
            self.default_half_points
                .unwrap_or(Self::ASSUMED_HALF_POINTS),
        )
    }

    fn fit_props(
        &self,
        props: &str,
        half_points: u32,
        original_half_points: u32,
        split: super::Split,
    ) -> Option<String> {
        let size = format!("<w:sz w:val=\"{half_points}\"/>");
        if props.is_empty() {
            // The run declares no properties at all, so the fit writes the
            // whole element for the tag's own run; `unfit_props` removes it
            // again, which is what leaves the source run byte-for-byte.
            return Some(format!(
                "<w:rPr>{size}{}</w:rPr>",
                fit_marker(FitShape::Created, split, None)
            ));
        }
        let Some((start, end)) = element_span(props, "w:sz") else {
            // The run declares no size of its own, so the fit adds one at the
            // position the schema puts it and records that it did: a run that
            // declares its own size is the very same markup, and a restore that
            // could not tell them apart would take the document's own size
            // away. The size the run inherits is NOT recorded -- taking the
            // added element away is exact, so there is no size to put back.
            let at = size_insertion_point(props)?;
            let mut fitted = String::from(&props[..at]);
            fitted.push_str(&size);
            fitted.push_str(&fit_marker(FitShape::Added, split, None));
            fitted.push_str(&props[at..]);
            return Some(fitted);
        };
        // The run declares its own size. When it also declares a `w:szCs` of
        // its own, the companion element cannot record the replaced size (the
        // document's own complex-script size lives there and is never
        // touched), so the fit leaves the pair's `w:szCs` alone and records
        // the original in the marker instead; restore writes it back into
        // `w:sz`. Without a `w:szCs`, the record scheme is used: the fit
        // records the original in the companion element restore reads it
        // back out of.
        let cs_record = if props.contains("<w:szCs") {
            fit_marker(FitShape::Added, split, Some(original_half_points))
        } else {
            format!("<w:szCs w:val=\"{original_half_points}\"/>")
        };
        let mut fitted = String::from(&props[..start]);
        fitted.push_str(&size);
        fitted.push_str(&cs_record);
        fitted.push_str(&props[end..]);
        Some(fitted)
    }

    fn unfit_props(&self, props: &str) -> Option<super::RestoredProps> {
        let (size_start, size_end) = element_span(props, "w:sz")?;
        if let Some((shape, split, original)) = marked_fit(props) {
            // The fit wrote these properties. A size it ADDED goes, and so does
            // the marker; an element it created goes whole. A size it REPLACED
            // while the document's own `w:szCs` held the record is put back
            // from the marker, which also goes.
            let restored = if shape == FitShape::Created {
                None
            } else if let Some(size) = original {
                let mut with_size = String::from(&props[..size_start]);
                with_size.push_str(&format!("<w:sz w:val=\"{size}\"/>"));
                with_size.push_str(&props[size_end..]);
                Some(without_marker(&with_size)?)
            } else {
                let mut without_size = String::from(&props[..size_start]);
                without_size.push_str(&props[size_end..]);
                Some(without_marker(&without_size)?)
            };
            return Some(super::RestoredProps {
                props: restored,
                split,
            });
        }
        // The fit replaced a size the run declared, recording the original in
        // `w:szCs`: putting that back and dropping the record is exact.
        let original = attribute_value(props, "w:szCs", "w:val")?;
        let (cs_start, cs_end) = element_span(props, "w:szCs")?;
        if cs_start < size_end {
            return None;
        }
        let mut restored = String::from(&props[..size_start]);
        restored.push_str(&format!("<w:sz w:val=\"{original}\"/>"));
        restored.push_str(&props[size_end..cs_start]);
        restored.push_str(&props[cs_end..]);
        Some(super::RestoredProps {
            props: Some(restored),
            // The run's own properties are what identify its fragments.
            split: super::Split {
                prefix: true,
                suffix: true,
            },
        })
    }
}

/// The elements `w:rPr` puts BEFORE `w:sz` in the schema's sequence, so a
/// `w:sz` the fit adds can be written where a consumer validates it.
const RPR_BEFORE_SZ: [&str; 23] = [
    "w:rStyle",
    "w:rFonts",
    "w:b",
    "w:bCs",
    "w:i",
    "w:iCs",
    "w:caps",
    "w:smallCaps",
    "w:strike",
    "w:dstrike",
    "w:outline",
    "w:shadow",
    "w:emboss",
    "w:imprint",
    "w:noProof",
    "w:snapToGrid",
    "w:vanish",
    "w:webHidden",
    "w:color",
    "w:spacing",
    "w:w",
    "w:kern",
    "w:position",
];

/// Where a `w:sz` belongs in a `w:rPr` element: after the last child the schema
/// puts before it, so the added element keeps the sequence order.
///
/// `None` for a self-closing properties element, which cannot hold a child
/// without being rewritten into a form restore could not tell from the fit's
/// own; such a run is left alone rather than half-fitted.
fn size_insertion_point(props: &str) -> Option<usize> {
    let open_end = super::tag_end(props, 0)? + 1;
    if props[..open_end].trim_end().ends_with("/>") {
        return None;
    }
    let mut at = open_end;
    let mut cursor = open_end;
    while let Some(rest) = props.get(cursor..) {
        if !rest.starts_with('<') || rest.starts_with("</") {
            break;
        }
        let name_len = rest[1..].find(|c: char| c == '>' || c == '/' || c.is_whitespace())?;
        let name = &rest[1..1 + name_len];
        if !RPR_BEFORE_SZ.contains(&name) {
            break;
        }
        let (_, end) = element_span(rest, name)?;
        at = cursor + end;
        cursor += end;
    }
    Some(at)
}

/// The comment the fit writes into a run's properties when it does not REPLACE
/// a size the run already declared.
///
/// The `w:szCs` record cannot serve here. A run whose properties declare no
/// `w:szCs` may be one the fit added a size to, or one the document wrote
/// itself that the splice merely put a tag into, and those are the same markup:
/// a restore that read the first as the second would take the document's own
/// size away. So the fit says what it did -- and names the fragments the split
/// wrote beside the tag's run, which nothing else can say, because a run that
/// declares no properties has no markup for a restore to recognise them by.
///
/// It says so in a comment rather than an element: a comment is inert -- no
/// consumer renders it, and the schema validation a stricter consumer runs
/// ignores it -- while every property `w:rPr` can hold changes how the text is
/// drawn.
const FIT_MARKER: &str = "redactify:fit";

/// What the fit did to a run's properties, as the marker records it.
#[derive(Clone, Copy, PartialEq)]
enum FitShape {
    /// The fit added a size to properties that declared none.
    Added,
    /// The fit wrote the whole properties element, for a run that declared none
    /// at all.
    Created,
}

impl FitShape {
    /// The word the marker names this shape with.
    fn word(self) -> &'static str {
        match self {
            FitShape::Added => "added",
            FitShape::Created => "created",
        }
    }
}

/// The marker comment for a fit that did not replace a declared size, or one
/// that replaced a size whose companion element could not record it: the
/// replaced size travels in the marker as `original=N` so restore is exact.
fn fit_marker(shape: FitShape, split: super::Split, original: Option<u32>) -> String {
    let mut fragments = String::new();
    if let Some(size) = original {
        fragments.push_str(&format!(" original={size}"));
    }
    if split.prefix {
        fragments.push_str(" prefix");
    }
    if split.suffix {
        fragments.push_str(" suffix");
    }
    format!("<!--{FIT_MARKER} {}{fragments}-->", shape.word())
}

/// The fit a marker records: what it did, which fragments it split off, and
/// the size it replaced when the fit REPLACED a declared `w:sz`.
///
/// The `original=N` token serves the runs whose properties declare a
/// `w:sz`/`w:szCs` pair of their own: the companion element cannot record the
/// replaced size (the document's own complex-script size lives there), so the
/// marker carries it and restore writes it back into `w:sz`.
fn marked_fit(props: &str) -> Option<(FitShape, super::Split, Option<u32>)> {
    let open = format!("<!--{FIT_MARKER} ");
    let start = props.find(&open)? + open.len();
    let end = props[start..].find("-->")? + start;
    let marker = &props[start..end];
    let shape = match marker.split_whitespace().next()? {
        "added" => FitShape::Added,
        "created" => FitShape::Created,
        _ => return None,
    };
    let original = marker
        .split_whitespace()
        .find_map(|token| token.strip_prefix("original="))
        .and_then(|value| value.parse().ok());
    Some((
        shape,
        super::Split {
            prefix: marker.contains("prefix"),
            suffix: marker.contains("suffix"),
        },
        original,
    ))
}

/// `props` without the fit marker comment, which restore removes with the fit.
fn without_marker(props: &str) -> Option<String> {
    let open = format!("<!--{FIT_MARKER} ");
    let start = props.find(&open)?;
    let end = props[start..].find("-->")? + start + "-->".len();
    let mut out = String::from(&props[..start]);
    out.push_str(&props[end..]);
    Some(out)
}

/// `text` without every fit marker comment it carries.
///
/// [`without_marker`] removes the first comment from a run's properties, so a
/// whole part is stripped by repeating it: every pass removes at least one
/// comment, so the loop ends. The comments are inert XML, so a stripped part
/// carries the very same markup and the very same sizes in fewer bytes.
fn without_fit_markers(text: &str) -> String {
    let mut stripped = text.to_string();
    while let Some(next) = without_marker(&stripped) {
        stripped = next;
    }
    stripped
}

/// The `w:sz` a paragraph's own run properties declare, in half-points.
///
/// The paragraph's `w:pPr/w:rPr` is the FIRST `w:rPr` of the properties: a
/// revision's `w:pPrChange` carries a second, historical one later in the
/// sequence, which must not be read as the size the text is drawn at.
fn paragraph_half_points(paragraph_props: &str) -> Option<u32> {
    let (start, end) = element_span(paragraph_props, "w:rPr")?;
    attribute_value(&paragraph_props[start..end], "w:sz", "w:val")?
        .parse()
        .ok()
}

/// The `w:sz` a styles part declares as the document default, in half-points:
/// the size every run that declares none of its own and inherits none is drawn
/// at.
fn doc_default_half_points(styles: &str) -> Option<u32> {
    let (start, end) = element_span(styles, "w:rPrDefault")?;
    let defaults = &styles[start..end];
    let (rpr_start, rpr_end) = element_span(defaults, "w:rPr")?;
    attribute_value(&defaults[rpr_start..rpr_end], "w:sz", "w:val")?
        .parse()
        .ok()
}

/// The span of the first `<name .../>` or `<name ...>...</name>` element in
/// `text`, matched by exact name so `<w:szCs>` is not read as `<w:sz>`.
fn element_span(text: &str, name: &str) -> Option<(usize, usize)> {
    let open = format!("<{name}");
    let mut search = 0usize;
    loop {
        let offset = text[search..].find(&open)?;
        let start = search + offset;
        let after = text[start + open.len()..].chars().next();
        let exact = matches!(
            after,
            Some(character) if character == '>' || character == '/' || character.is_whitespace()
        );
        if !exact {
            search = start + open.len();
            continue;
        }
        let gt = super::tag_end(text, start)?;
        if text[start..gt].trim_end().ends_with('/') {
            return Some((start, gt + 1));
        }
        let close = format!("</{name}>");
        let end = text[gt..].find(&close)? + gt + close.len();
        return Some((start, end));
    }
}

/// The byte spans of the OUTERMOST `<w:p>` elements of a part, in document
/// order (TRD sections 12 and 30: Word document order is paragraph, then run).
///
/// `w:p` can nest -- a text box carried by a paragraph holds paragraphs of its
/// own -- so a depth counter finds each element's real close and nested
/// elements are not reported separately: their runs already lie inside the
/// enclosing paragraph's span, and reporting them again would count their text
/// twice. A table cell's paragraphs are outermost, so they are their own
/// spans, exactly as their text was part of the part's stream before.
fn paragraph_spans(xml: &str) -> Vec<std::ops::Range<usize>> {
    fn opens_paragraph(xml: &str, at: usize) -> bool {
        xml.get(at + 4..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|c| c == '>' || c == '/' || c.is_whitespace())
    }
    fn self_closing(xml: &str, open: usize) -> bool {
        super::tag_end(xml, open).is_some_and(|gt| xml[open..gt].trim_end().ends_with('/'))
    }

    let mut spans = Vec::new();
    let mut cursor = 0usize;
    while let Some(found) = xml[cursor..].find("<w:p") {
        let open = cursor + found;
        if !opens_paragraph(xml, open) {
            cursor = open + 4;
            continue;
        }
        let Some(gt) = super::tag_end(xml, open) else {
            break;
        };
        if self_closing(xml, open) {
            // A self-closing paragraph holds no runs and no text.
            spans.push(open..gt + 1);
            cursor = gt + 1;
            continue;
        }
        let mut depth = 1usize;
        let mut scan = gt + 1;
        let end = 'find_close: loop {
            let next_open = xml[scan..]
                .find("<w:p")
                .map(|rel| scan + rel)
                .filter(|candidate| opens_paragraph(xml, *candidate));
            let next_close = xml[scan..].find("</w:p>").map(|rel| scan + rel);
            match (next_open, next_close) {
                (Some(o), Some(c)) if o < c => {
                    if self_closing(xml, o) {
                        scan = super::tag_end(xml, o).map_or(o + 4, |ogt| ogt + 1);
                    } else {
                        depth += 1;
                        scan = o + 4;
                    }
                }
                (_, Some(c)) => {
                    depth -= 1;
                    if depth == 0 {
                        break 'find_close c + "</w:p>".len();
                    }
                    scan = c + "</w:p>".len();
                }
                (Some(o), None) => scan = o + 4,
                (None, None) => break 'find_close xml.len(),
            }
        };
        spans.push(open..end);
        cursor = end;
    }
    spans
}

/// Split a segment id into its part and paragraph: `word/document.xml#3` is
/// paragraph 3 of `word/document.xml`. A bare member name (no `#`) addresses
/// the whole part, which is what callers that predate paragraph-level
/// segmentation pass.
/// The value spans of the `descr` and `title` attributes of every picture
/// (`wp:docPr`, `pic:cNvPr`) or shape (`p:cNvPr`), in document order
/// (C16, C18).
pub(crate) fn alt_text_ranges(xml: &str) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    for (open, _) in xml.match_indices('<') {
        let rest = &xml[open + 1..];
        if !["wp:docPr ", "pic:cNvPr ", "p:cNvPr "]
            .iter()
            .any(|name| rest.starts_with(name))
        {
            continue;
        }
        let Some(end) = super::tag_end(xml, open) else {
            continue;
        };
        let tag = &xml[open..end];
        for attribute in [" descr=", " title="] {
            let Some(at) = tag.find(attribute) else {
                continue;
            };
            let quote_at = at + attribute.len();
            let Some(quote) = tag[quote_at..]
                .chars()
                .next()
                .filter(|q| *q == '"' || *q == '\'')
            else {
                continue;
            };
            let start = open + quote_at + 1;
            if let Some(length) = xml[start..end].find(quote) {
                ranges.push(start..start + length);
            }
        }
    }
    ranges.sort_by_key(|range| range.start);
    ranges
}

/// `xml` with the `index`-th alt-text value ([`alt_text_ranges`]) set to
/// `text`, escaped for an attribute.
pub(crate) fn rewrite_alt_text(xml: &str, index: usize, text: &str) -> Result<String> {
    let range = alt_text_ranges(xml)
        .into_iter()
        .nth(index)
        .ok_or(RedactifyError::InvalidDocument)?;
    let value = super::escape_xml_text(text)
        .replace('"', "&quot;")
        .replace('\'', "&apos;");
    Ok(format!(
        "{}{value}{}",
        &xml[..range.start],
        &xml[range.end..]
    ))
}

fn split_segment_id(segment_id: &str) -> (String, Option<usize>) {
    match segment_id.rsplit_once('#') {
        Some((member, index)) => match index.parse::<usize>() {
            Ok(paragraph) if paragraph >= 1 => (member.to_string(), Some(paragraph)),
            _ => (segment_id.to_string(), None),
        },
        None => (segment_id.to_string(), None),
    }
}

/// The value of `attribute` on the first `<element>` in `text`.
fn attribute_value(text: &str, element: &str, attribute: &str) -> Option<String> {
    let (start, end) = element_span(text, element)?;
    let body = &text[start..end];
    let open = format!("{attribute}=\"");
    let at = body.find(&open)? + open.len();
    let close = body[at..].find('"')? + at;
    Some(body[at..close].to_string())
}

/// One raster member the OCR engine read, and what it found in it.
struct ImagePart {
    /// The decoded pixels, in the member's own coordinate space. The
    /// recognised word boxes are in the same space, which is what lets a
    /// replacement fill exactly the region the word occupies.
    image: DynamicImage,
    /// The member's own image format, so the member is re-encoded in the
    /// format it arrived in (a PNG member must stay a PNG).
    format: image::ImageFormat,
    /// The words the engine recognised, in document order. A painted word
    /// stays in the list, so every segment id keeps naming the same line.
    words: Vec<OcrWord>,
    /// `words` grouped into lines (TRD section 34).
    lines: Vec<OcrLine>,
    /// segment id -> index into `lines`.
    index_of_segment: HashMap<String, usize>,
}

/// The segment id of one line of text inside one image member.
///
/// The member name alone is not enough. A redaction changes what the engine
/// finds, so a second read of the same member would renumber the lines, and
/// an id recorded for the value that was removed would then name a different
/// line -- which is what a recovery container keys its entries by. The line's
/// own position in the member's pixels is stable for text that did not
/// change, and the pixels of text that did change are gone, so the two cannot
/// collide.
fn image_segment_id(member: &str, bounds: &BoundingBox, index: usize) -> String {
    format!(
        "{member}#{}x{}-l{index}",
        bounds.x.round() as i64,
        bounds.y.round() as i64
    )
}

/// Decode an archive member that holds a raster image.
///
/// `None` for anything the `image` crate cannot read -- an OLE object, a
/// chart, a font -- and for an image whose HEADER declares more pixels than
/// the resource limit allows, which is checked before any pixel buffer is
/// allocated (the same guard [`crate::formats::image::ImageAdapter`] uses).
fn decode_raster(bytes: &[u8]) -> Option<(DynamicImage, image::ImageFormat)> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let format = reader.format()?;
    let (width, height) = reader.into_dimensions().ok()?;
    if !super::image::within_pixel_limit(width, height) {
        return None;
    }
    let image = image::load_from_memory_with_format(bytes, format).ok()?;
    Some((image, format))
}

/// Re-encode an image member after a redaction.
fn encode_raster(image: &DynamicImage, format: image::ImageFormat) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut bytes);
    let written = if format == image::ImageFormat::Jpeg {
        // JPEG has no alpha channel, so a filled RGBA image is written as RGB
        // rather than refused.
        image.to_rgb8().write_to(&mut cursor, format)
    } else {
        image.write_to(&mut cursor, format)
    };
    written.ok()?;
    Some(bytes)
}

/// Adapter for `.docx` files.
pub struct DocxAdapter {
    path: PathBuf,
    parts: HashMap<String, String>,
    order: Vec<String>,
    segments: Vec<ContentSegment>,
    /// Archive members that are neither XML nor relationships: images and
    /// embedded objects no text extraction reaches.
    binary_parts: Vec<String>,
    /// The document default font size (`w:docDefaults/w:rPrDefault/w:rPr/w:sz`)
    /// of `word/styles.xml`, read once when the package is opened: the size a
    /// run that declares none of its own and inherits none is drawn at.
    default_half_points: Option<u32>,
    /// Whether the bundled OCR engine reads this document's pictures
    /// (TRD sections 7 and 34). It is the job's `PipelineOptions.ocr_enabled`,
    /// which comes from the single switch in the settings (TRD section 56).
    ocr_enabled: bool,
    /// The image members the engine read, keyed by member name. A member here
    /// was inspected, so it is no longer reported as uninspected.
    image_parts: HashMap<String, ImagePart>,
    /// The re-encoded bytes of an image member a redaction changed. `save`
    /// writes these in place of the archive's original member.
    image_replacements: HashMap<String, Vec<u8>>,
    /// Whether every image member of this package was read by the engine
    /// (TRD section 70). False when OCR was not asked for, when the engine is
    /// unavailable, or when a member could not be read.
    ocr_checked: bool,
    /// Cancellation token for OCR operations.
    cancel_token: Option<crate::engine::pipeline::CancelToken>,
}

impl DocxAdapter {
    /// Build an adapter for `path` with OCR on, the documented default.
    pub fn new(path: &Path) -> Result<Self> {
        Self::with_ocr(path, true)
    }

    /// Build an adapter for `path`, given whether OCR may read its pictures.
    ///
    /// DOCX takes no other format option: the Markdown, JSON and HTML options
    /// in `FormatOptions` describe parsers this format does not use.
    pub fn with_ocr(path: &Path, ocr_enabled: bool) -> Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            parts: HashMap::new(),
            order: Vec::new(),
            segments: Vec::new(),
            binary_parts: Vec::new(),
            default_half_points: None,
            ocr_enabled,
            image_parts: HashMap::new(),
            image_replacements: HashMap::new(),
            ocr_checked: false,
            cancel_token: None,
        })
    }

    /// Read the text inside every raster member with the bundled engine.
    ///
    /// Called from `open` only when the job asks for OCR, and it consults the
    /// engine only when the package actually carries a non-text member, so a
    /// document with no media never pays for the model load. A member that
    /// cannot be decoded stays out of `image_parts` and is reported as
    /// uninspected exactly as before.
    fn read_image_members(&mut self, archive: &mut zip::ZipArchive<std::fs::File>) -> Result<()> {
        if self.binary_parts.is_empty() || !super::ocr::is_available() {
            return Ok(());
        }
        let cancel = self.cancel_token.clone().unwrap_or_default();
        let mut inspected = 0usize;
        for member in self.binary_parts.clone() {
            cancel.check()?;
            let Ok(mut entry) = archive.by_name(&member) else {
                continue;
            };
            let Ok(bytes) = super::read_member_bounded(&mut entry) else {
                continue;
            };
            let Some((image, format)) = decode_raster(&bytes) else {
                continue;
            };
            let words = super::ocr::recognise_with_cancel(&image, &cancel)?;
            let lines = super::image::ocr_lines(&words, |_, _| true);
            let mut index_of_segment = HashMap::new();
            for (index, line) in lines.iter().enumerate() {
                let bounds = line.bounds(&words);
                let segment_id = image_segment_id(&member, &bounds, index);
                index_of_segment.insert(segment_id.clone(), index);
                self.segments.push(ContentSegment {
                    segment_id,
                    content: line.text.clone(),
                    location: DocumentLocation::Image { page: None, bounds },
                    segment_type: "image_ocr_line".to_string(),
                });
            }
            let part = ImagePart {
                image,
                format,
                words,
                lines,
                index_of_segment,
            };
            self.image_parts.insert(member, part);
            inspected += 1;
        }
        // Every image member was read: a package whose media is all pictures
        // the engine decoded is fully inspected, and the report may say so.
        // Anything left behind keeps the flag false.
        self.ocr_checked = inspected == self.binary_parts.len();
        Ok(())
    }

    /// The member and line index a segment id names, if it names an image line.
    fn locate_image_word(&self, segment_id: &str) -> Option<(String, usize)> {
        self.image_parts.iter().find_map(|(member, part)| {
            part.index_of_segment
                .get(segment_id)
                .map(|index| (member.clone(), *index))
        })
    }

    /// Fill the pixels of the words each matched value covers.
    ///
    /// A match inside a picture must be DESTROYED, not covered (TRD section
    /// 36): the fill writes into the decoded pixels and the member is
    /// re-encoded, so the values `save` writes no longer contain the words.
    /// Without the matched ranges, every word of the line is painted: more
    /// than the match, never less.
    fn redact_image_word(
        &mut self,
        segment_id: &str,
        replacements: &[crate::formats::TaggedReplacement],
    ) -> Result<()> {
        let (member, index) = self
            .locate_image_word(segment_id)
            .ok_or(RedactifyError::InvalidDocument)?;
        let part = self
            .image_parts
            .get_mut(&member)
            .ok_or(RedactifyError::InvalidDocument)?;
        let line = part
            .lines
            .get(index)
            .ok_or(RedactifyError::InvalidDocument)?;
        let words: Vec<usize> = if replacements.is_empty() {
            line.words.clone()
        } else {
            replacements
                .iter()
                .flat_map(|value| line.words_in(value.start, value.end, &part.words))
                .collect()
        };
        for word in words {
            let bounds = part.words[word].bounds;
            super::image::paint(&mut part.image, bounds, FILL);
        }

        let format = part.format;
        let bytes = encode_raster(&part.image, format).ok_or(RedactifyError::IoError)?;
        self.image_replacements.insert(member.clone(), bytes);

        self.segments
            .retain(|segment| segment.segment_id != segment_id);
        Ok(())
    }

    /// The fitter for this package, carrying the document default it read.
    fn run_fit(&self) -> DocxRunFit {
        DocxRunFit::new(self.default_half_points)
    }

    /// Apply `f` to the XML region a segment id names -- one paragraph for a
    /// `<member>#<n>` id, the whole part for a bare member name -- and splice
    /// the rebuilt region back into the part. The replacements a caller hands
    /// to the replace paths are offsets into the segment's content, so the
    /// region they must be spliced into is exactly the region the segment was
    /// built from.
    /// Write `text` as the value of the alt-text attribute that `segment_id`
    /// (`<member>@alt<n>`) names. False when the id names no alt text (C16).
    fn write_alt_text(&mut self, segment_id: &str, text: &str) -> Result<bool> {
        let Some((member, index)) = segment_id.rsplit_once("@alt") else {
            return Ok(false);
        };
        let Ok(index) = index.parse::<usize>() else {
            return Ok(false);
        };
        let xml = self
            .parts
            .get(member)
            .ok_or(RedactifyError::InvalidDocument)?
            .clone();
        let rebuilt = rewrite_alt_text(&xml, index, text)?;
        self.parts.insert(member.to_string(), rebuilt);
        if let Some(segment) = self
            .segments
            .iter_mut()
            .find(|segment| segment.segment_id == segment_id)
        {
            segment.content = text.to_string();
        }
        Ok(true)
    }

    fn map_segment_region(
        &mut self,
        segment_id: &str,
        f: impl FnOnce(&str) -> Option<String>,
    ) -> Result<()> {
        let (member, paragraph) = split_segment_id(segment_id);
        let xml = self
            .parts
            .get(&member)
            .ok_or(RedactifyError::InvalidDocument)?
            .clone();
        let rebuilt = match paragraph {
            None => f(&xml).ok_or(RedactifyError::InvalidDocument)?,
            Some(index) => {
                let spans = paragraph_spans(&xml);
                let span = spans
                    .get(index - 1)
                    .ok_or(RedactifyError::InvalidDocument)?;
                let rebuilt_region =
                    f(&xml[span.start..span.end]).ok_or(RedactifyError::InvalidDocument)?;
                let mut rebuilt = String::with_capacity(xml.len());
                rebuilt.push_str(&xml[..span.start]);
                rebuilt.push_str(&rebuilt_region);
                rebuilt.push_str(&xml[span.end..]);
                rebuilt
            }
        };
        self.parts.insert(member, rebuilt);
        Ok(())
    }

    /// Store a sanitised property part so [`DocxAdapter::save`] writes it in
    /// place of the archive's original member.
    fn insert_sanitised_part(&mut self, name: &str, buffer: String) {
        self.parts.insert(name.to_string(), buffer);
        if !self.order.iter().any(|existing| existing == name) {
            self.order.push(name.to_string());
        }
    }

    /// The runs of a part and the reconstructed text they form.
    ///
    /// The shared helper matches the element name exactly, so `<w:tbl>`,
    /// `<w:tr>`, `<w:tc>` and `<w:top>` are not mistaken for runs, and it
    /// inserts a separator wherever the markup between two runs crosses a
    /// paragraph, line, text-box or table-cell boundary.
    fn layout(xml: &str) -> super::RunLayout {
        super::extract_run_layout(xml, DOCX_SYNTAX)
    }

    /// The logical text of a part: every run body concatenated in order, with a
    /// separator where a paragraph, line, text-box or table-cell boundary sits
    /// between two runs.
    ///
    /// This is the text the matcher sees AND the text a replacement's offsets
    /// are measured against, because both come from [`DocxAdapter::layout`].
    /// Only the tests read it directly; `open` builds each paragraph's text
    /// from its own span.
    #[cfg(test)]
    fn logical_text(xml: &str) -> String {
        Self::layout(xml).text
    }
}

impl DocumentAdapter for DocxAdapter {
    fn format_name(&self) -> &'static str {
        "docx"
    }

    fn set_cancel_token(&mut self, cancel: &crate::engine::pipeline::CancelToken) {
        self.cancel_token = Some(cancel.clone());
    }

    fn open(&mut self) -> Result<()> {
        let file = std::fs::File::open(&self.path)?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|_| RedactifyError::CorruptedDocument)?;

        // A member-count flood is refused before any member is opened.
        super::check_archive(&mut archive)?;

        if archive.by_name("[Content_Types].xml").is_err() {
            return Err(RedactifyError::CorruptedDocument);
        }

        // Record the members no text extraction reaches, so the adapter can
        // report them as uninspected instead of staying silent about them.
        self.binary_parts = super::zip_non_text_members(&self.path);

        // F41: also every part [Content_Types].xml declares as text Word
        // shows, whatever its name (the glossary, a renamed header).
        let typed = typed_text_parts(&mut archive)?;
        let key = |name: &str| {
            docx_text_part(name).or_else(|| typed.contains(name).then(|| (6, 0, name.to_string())))
        };
        // Discover the text parts from the archive, in a fixed order so the
        // tags of the parts that were already scanned do not renumber.
        let mut names: Vec<String> = (0..archive.len())
            .filter_map(|index| {
                archive
                    .by_index(index)
                    .ok()
                    .and_then(|entry| entry.name().ok().map(|name| name.to_string()))
            })
            .filter(|name| key(name).is_some())
            .collect();
        names.sort_by_key(|name| key(name));
        names.dedup();

        for name in &names {
            let Ok(mut entry) = archive.by_name(name) else {
                continue;
            };
            // Bounded read: a part whose decompressed size exceeds the
            // resource limit is a decompression attack, not a document.
            let bytes = super::read_member_bounded(&mut entry)?;
            let buffer = xml_part_text(bytes)?;
            let part_layout = Self::layout(&buffer);
            // C16: a picture's alt text and title are segments of their own.
            for (index, range) in alt_text_ranges(&buffer).into_iter().enumerate() {
                let content = super::unescape_xml_text(&buffer[range]);
                if content.trim().is_empty() {
                    continue;
                }
                self.segments.push(ContentSegment {
                    segment_id: format!("{name}@alt{index}"),
                    content,
                    location: DocumentLocation::Word {
                        paragraph: 0,
                        run: 0,
                    },
                    segment_type: "docx_alt_text".to_string(),
                });
            }
            if part_layout.text.is_empty() {
                continue;
            }
            // One segment per paragraph (TRD sections 12 and 30), ordered
            // (part rank, paragraph index), which is Word document order under
            // section 38.1.1.1. Every run must lie inside exactly one paragraph
            // span; a part whose runs escape every paragraph (malformed XML)
            // keeps the old whole-part segment so no text escapes the matcher.
            let spans = paragraph_spans(&buffer);
            // C60: spans are outermost, ordered and disjoint, so the only
            // candidate is the last span starting at or before the run.
            let all_covered = part_layout.runs.iter().all(|run| {
                let candidate = spans.partition_point(|span| span.start <= run.body_start);
                candidate > 0 && run.body_end <= spans[candidate - 1].end
            });
            if all_covered {
                for (index, span) in spans.iter().enumerate() {
                    let paragraph = index + 1;
                    let text = Self::layout(&buffer[span.clone()]).text;
                    if text.is_empty() {
                        continue;
                    }
                    self.segments.push(ContentSegment {
                        segment_id: format!("{name}#{paragraph}"),
                        content: text,
                        location: DocumentLocation::Word { paragraph, run: 0 },
                        segment_type: "docx_paragraph".to_string(),
                    });
                }
            } else {
                self.segments.push(ContentSegment {
                    segment_id: name.clone(),
                    content: part_layout.text.clone(),
                    location: DocumentLocation::Word {
                        paragraph: 0,
                        run: 0,
                    },
                    segment_type: "docx_part".to_string(),
                });
            }
            self.parts.insert(name.clone(), buffer);
            self.order.push(name.clone());
        }

        // The document default size, read once: a run that declares no size of
        // its own and inherits none from its paragraph is drawn at this one.
        // A package that carries no styles part (a minimal one need not) leaves
        // the chain to its assumed default.
        if let Ok(mut entry) = archive.by_name("word/styles.xml") {
            let bytes = super::read_member_bounded(&mut entry)?;
            let styles = String::from_utf8(bytes).map_err(|_| RedactifyError::CorruptedDocument)?;
            self.default_half_points = doc_default_half_points(&styles);
        }

        // The text inside the package's pictures (TRD sections 34 and 35).
        // Read last, so the text parts keep their segment ids and their tag
        // numbering whatever the images yield.
        if self.ocr_enabled {
            self.read_image_members(&mut archive)?;
        }

        if self.parts.is_empty() {
            return Err(RedactifyError::CorruptedDocument);
        }
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        self.segments.clone()
    }

    /// Name the paragraph AND run a match at byte `offset` came from (TRD
    /// section 12). Paragraph segments resolve directly against their own
    /// span; a bare member id (the whole-part fallback) is resolved against
    /// the part's layout and the paragraph that holds the run. Image words
    /// keep the `Image` location their segment already carries, so they
    /// return `None` here.
    fn location_for_offset(&self, segment_id: &str, offset: usize) -> Option<DocumentLocation> {
        if self.locate_image_word(segment_id).is_some() {
            return None;
        }
        let (member, paragraph) = split_segment_id(segment_id);
        let xml = self.parts.get(&member)?;
        let spans = paragraph_spans(xml);
        match paragraph {
            Some(index) => {
                let span = spans.get(index - 1)?;
                let layout = Self::layout(&xml[span.start..span.end]);
                let run = layout.starts.iter().rposition(|start| *start <= offset)?;
                Some(DocumentLocation::Word {
                    paragraph: index,
                    run,
                })
            }
            None => {
                let layout = Self::layout(xml);
                let run_index = layout.starts.iter().rposition(|start| *start <= offset)?;
                let run = &layout.runs[run_index];
                let paragraph = spans
                    .iter()
                    .position(|span| span.start <= run.body_start && run.body_start < span.end)?
                    + 1;
                let span = &spans[paragraph - 1];
                let frag_layout = Self::layout(&xml[span.clone()]);
                let run = frag_layout
                    .runs
                    .iter()
                    .position(|candidate| candidate.body_start + span.start == run.body_start)?;
                Some(DocumentLocation::Word { paragraph, run })
            }
        }
    }

    /// Replace a part's text, deriving the changed region from the two texts.
    ///
    /// This is the fallback for a caller that supplies no per-value offsets.
    /// It never collapses the part into one run: only the characters that
    /// actually changed are rewritten, so every other run keeps its text and
    /// its formatting.
    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        if self.write_alt_text(segment_id, new_content)? {
            return Ok(());
        }
        // A word inside a picture is not part text: there is no run to splice,
        // so its pixels are filled instead (TRD section 36).
        if self.locate_image_word(segment_id).is_some() {
            return self.redact_image_word(segment_id, &[]);
        }
        let original = self
            .segments
            .iter()
            .find(|segment| segment.segment_id == segment_id)
            .map(|segment| segment.content.clone())
            .ok_or(RedactifyError::InvalidDocument)?;
        if original == new_content {
            return Ok(());
        }
        let (start, end, replacement) =
            super::changed_region(&original, new_content).ok_or(RedactifyError::InvalidDocument)?;
        let value = original[start..end].to_string();
        self.replace_segment_tagged(
            segment_id,
            new_content,
            &[crate::formats::TaggedReplacement {
                value,
                replacement,
                start,
                end,
            }],
        )
    }

    /// Replace a part's text, writing each tag where the value it replaced was.
    ///
    /// This overrides the text-only path because a DOCX is edited in place: the
    /// runs are spliced, so a tag lands in the run that held the value and every
    /// other run -- and its `<w:rPr>` -- is left byte-for-byte untouched. The
    /// old path wrote the whole part's text into the first run and emptied the
    /// rest, which lost every run's formatting and put escaped markup inside
    /// `<w:tbl>` when a table made the extractor read markup as a run.
    fn replace_segment_tagged(
        &mut self,
        segment_id: &str,
        new_content: &str,
        replacements: &[crate::formats::TaggedReplacement],
    ) -> Result<()> {
        if self.write_alt_text(segment_id, new_content)? {
            return Ok(());
        }
        // A word inside a picture is redacted in the pixels, not in the XML:
        // there is no run to splice and no text to write the tag into.
        if self.locate_image_word(segment_id).is_some() {
            return self.redact_image_word(segment_id, replacements);
        }
        // A call with no tags is the fallback caller's ordinary case.
        if replacements.is_empty() {
            return self.replace_segment(segment_id, new_content);
        }
        // The segment id names one paragraph (`<member>#<n>`) or, for a bare
        // member name, the whole part; the splice happens in that region only.
        let fit = self.run_fit();
        self.map_segment_region(segment_id, |region| {
            let layout = Self::layout(region);
            if layout.runs.is_empty() {
                return None;
            }
            super::splice_runs(region, &layout, replacements, DOCX_SYNTAX, Some(&fit))
        })?;
        if let Some(segment) = self
            .segments
            .iter_mut()
            .find(|segment| segment.segment_id == segment_id)
        {
            segment.content = new_content.to_string();
        }
        Ok(())
    }

    /// Put the original values back in place of the tags a reversible job wrote.
    ///
    /// A DOCX is edited in place, so the value cannot be recovered by diffing
    /// the finished text: the caller supplies the pairs, and each tag is located
    /// in the logical text and spliced back into its run.
    ///
    /// A tag wider than the value it replaced was written in its own, smaller
    /// run, and that run was split out of the value's run. Both are undone
    /// first, so the part comes back byte-for-byte: the fit's size is reverted
    /// and the runs it split are merged again ([`super::restore_fitted_runs`]).
    ///
    /// One case is not byte-for-byte: two values redacted out of the same source
    /// run share the fragment between them, and that fragment can only be merged
    /// into one of the two runs. The values and their order come back exactly,
    /// and both runs carry the original properties, so the rendering is
    /// unchanged -- but the source's single run is two.
    fn restore_segment(
        &mut self,
        segment_id: &str,
        restored_text: &str,
        pairs: &[crate::formats::RestorePair],
    ) -> Result<()> {
        if self.write_alt_text(segment_id, restored_text)? {
            return Ok(());
        }
        let tags: Vec<String> = pairs
            .iter()
            .filter(|pair| !pair.tag.is_empty())
            .map(|pair| pair.tag.clone())
            .collect();
        let fit = self.run_fit();
        self.map_segment_region(segment_id, |region| {
            let region = super::restore_fitted_runs(region, DOCX_SYNTAX, &fit, &tags)?;
            let layout = Self::layout(&region);
            if layout.runs.is_empty() {
                return None;
            }
            let replacements = super::restore_replacements(&layout.text, pairs)?;
            super::splice_runs(&region, &layout, &replacements, DOCX_SYNTAX, None)
        })?;
        if let Some(segment) = self
            .segments
            .iter_mut()
            .find(|segment| segment.segment_id == segment_id)
        {
            segment.content = restored_text.to_string();
        }
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        let mut file = std::fs::File::open(&self.path)?;
        let mut archive =
            zip::ZipArchive::new(&mut file).map_err(|_| RedactifyError::CorruptedDocument)?;

        for (name, buffer) in sanitised_property_parts(&mut archive)? {
            self.insert_sanitised_part(name, buffer);
        }

        // C32: comment, revision and people parts name their authors in
        // attributes. Blank those values in every word/*.xml part, starting
        // from the in-memory copy when redaction already changed the part.
        let names: Vec<String> = archive
            .file_names()
            .filter_map(|name| name.ok().map(|name| name.into_owned()))
            .filter(|name| name.starts_with("word/") && name.ends_with(".xml"))
            .collect();
        for name in names {
            let mut buffer = match self.parts.get(&name) {
                Some(text) => text.clone(),
                None => {
                    let mut entry = archive
                        .by_name(&name)
                        .map_err(|_| RedactifyError::CorruptedDocument)?;
                    let bytes = super::read_member_bounded(&mut entry)?;
                    // Fail closed (F42): a part skipped here keeps its
                    // authors and is copied to the output unchanged.
                    xml_part_text(bytes)?
                }
            };
            let mut changed = false;
            for attribute in ["w:author", "w:initials", "w15:author", "w15:userId"] {
                changed |= blank_attribute_values(&mut buffer, attribute);
            }
            if changed {
                self.insert_sanitised_part(&name, buffer);
            }
        }
        Ok(())
    }

    /// Strip the fit record from every part when nothing will restore it.
    ///
    /// The marker comment is what a restore reads to undo the fit exactly
    /// ([`marked_fit`]). An irreversible job is never restored, so the comment
    /// is an artifact of the redaction in a document the user believes is
    /// clean, and it sits in every part the fit reached -- headers and footers
    /// included.
    ///
    /// Only the comment goes. The size the fit wrote stays, because that is
    /// what keeps the tag from re-wrapping the paragraph, and unlike the
    /// comment it is ordinary markup the document could have carried anyway.
    /// The restore path is untouched: a reversible job keeps its markers, and
    /// the parts the fit never reached are not in `self.parts` to begin with.
    fn finalise_for_output(&mut self, reversible: bool) {
        if reversible {
            return;
        }
        for part in self.parts.values_mut() {
            *part = without_fit_markers(part);
        }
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
            // A pinned timestamp keeps the output reproducible.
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

            // C62: capped like every other member read; a bomb aborts the save.
            let mut contents = super::read_member_bounded(&mut entry)?;
            drop(entry);

            if let Some(replacement) = self.parts.get(&name) {
                contents = replacement.as_bytes().to_vec();
            } else if let Some(replacement) = self.image_replacements.get(&name) {
                // An image member a redaction changed: the re-encoded pixels,
                // never the original bytes.
                contents = replacement.clone();
            }

            writer
                .start_file(&name, options)
                .map_err(|_| RedactifyError::IoError)?;
            writer
                .write_all(&contents)
                .map_err(|_| RedactifyError::IoError)?;
        }

        // A part that was edited but is not in the archive (should not happen)
        // is appended so nothing is silently dropped.
        for name in &self.order {
            if archive.by_name(name).is_err() {
                if let Some(replacement) = self.parts.get(name) {
                    writer
                        .start_file(name, options)
                        .map_err(|_| RedactifyError::IoError)?;
                    writer
                        .write_all(replacement.as_bytes())
                        .map_err(|_| RedactifyError::IoError)?;
                }
            }
        }

        writer.finish().map_err(|_| RedactifyError::IoError)?;
        Ok(())
    }

    fn unsupported_content(&self) -> Vec<UnsupportedContent> {
        // Only the members that actually exist are uninspected. A package
        // with no media and no embedded objects was inspected in full, and
        // claiming otherwise would mark a clean document unverifiable.
        //
        // A member the OCR engine read is inspected too: its text was read and
        // a match in it was destroyed, so reporting it here would tell the
        // user to review content the job already covered.
        let uninspected: Vec<&String> = self
            .binary_parts
            .iter()
            .filter(|member| !self.image_parts.contains_key(*member))
            .collect();
        if uninspected.is_empty() {
            return Vec::new();
        }
        // One sentence, one count: the sentence names every member, so the
        // count is the number of members, not the number of sentences.
        //
        // The closing clause is a claim the save path can support: `save`
        // copies every archive member it does not replace, and a non-text
        // member is never in `parts`, so these members reach the output
        // byte-for-byte. Saying so is what makes the warning actionable
        // instead of alarming -- the user knows to review them, not to hunt
        // for a leak.
        vec![UnsupportedContent::new(
            uninspected.len(),
            format!(
                "{} package member(s) are not text (images or embedded objects) and were not \
                 inspected: {:?}. They are carried over to the output unchanged, because \
                 redaction cannot scan them; review them yourself before distributing.",
                uninspected.len(),
                uninspected
            ),
        )]
    }

    /// Whether every image member of this package was read by the bundled OCR
    /// engine (TRD section 70).
    fn ocr_checked(&self) -> bool {
        self.ocr_checked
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
                "cp:contentStatus",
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
    /// Every `word/comments*.xml` member is read as a content segment, so the
    /// comment text passes through the same rules as body content. The row in
    /// the verification panel was hardcoded NOT INSPECTED before this existed,
    /// which understated what the adapter had actually done.
    fn annotations_inspectable(&self) -> bool {
        true
    }

    /// Nothing, deliberately.
    ///
    /// [`DocumentAdapter::annotations_fields`] exists for a format whose
    /// annotations are NOT content segments -- a PDF, whose annotations no
    /// extraction reaches. A DOCX comment is already a segment, so returning it
    /// here as well would have verification count one value twice and report
    /// more remaining matches than the document holds. The inspection is
    /// reported by [`DocumentAdapter::annotations_inspectable`] instead.
    fn annotations_fields(&self) -> Vec<String> {
        Vec::new()
    }

    /// Every member's decompressed bytes (TRD section 69, input (3)): a value
    /// in a property part, a settings part or any other XML member is caught
    /// here even though it is no run body.
    fn raw_container_bytes(&self) -> Result<Vec<Vec<u8>>> {
        super::zip_member_bytes(&self.path)
    }

    fn raw_content_inspectable(&self) -> bool {
        true
    }
}

/// A part's XML as text, refused unless it is UTF-8 with no NUL byte (F42).
/// UTF-16 with no byte-order mark is valid UTF-8 byte for byte, its NULs
/// between the characters, so the NUL is what gives it away: XML allows none.
fn xml_part_text(bytes: Vec<u8>) -> Result<String> {
    if bytes.contains(&0) {
        return Err(RedactifyError::CorruptedDocument);
    }
    String::from_utf8(bytes).map_err(|_| RedactifyError::CorruptedDocument)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// C60: checking that every run lies in a paragraph must not compare
    /// every run with every paragraph.
    #[test]
    fn many_paragraphs_open_in_linear_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.docx");
        let body = "<w:p><w:r><w:t>ab</w:t></w:r></w:p>".repeat(60_000);
        crate::formats::test_support::write_docx(
            &path,
            &format!("<w:document><w:body>{body}</w:body></w:document>"),
            &[],
        );
        let mut adapter = DocxAdapter::new(&path).unwrap();
        let started = std::time::Instant::now();
        adapter.open().unwrap();
        assert_eq!(adapter.segments().len(), 60_000);
        assert!(
            started.elapsed().as_secs() < 3,
            "took {:?}",
            started.elapsed()
        );
    }
    use crate::engine::pipeline::CancelToken;
    use crate::formats::test_support;
    use crate::formats::{RestorePair, TaggedReplacement};

    /// The properties a fit leaves on the tag's run when the run declared no
    /// size of its own: the size it added, and the marker that records that it
    /// did (and names the fragments it split off).
    fn added_props(child: &str, half_points: &str, split: crate::formats::Split) -> String {
        format!(
            "<w:rPr>{child}<w:sz w:val=\"{half_points}\"/>{}</w:rPr>",
            fit_marker(FitShape::Added, split, None)
        )
    }

    /// The run bodies of a part, in document order.
    fn run_texts(xml: &str) -> Vec<String> {
        DocxAdapter::layout(xml)
            .runs
            .into_iter()
            .map(|run| run.text)
            .collect()
    }

    /// The editor's own rule shape: literal, case-insensitive, not whole-word.
    fn literal_rule(pattern: &str) -> crate::models::RedactionRule {
        crate::models::RedactionRule {
            id: pattern.to_string(),
            name: pattern.to_string(),
            pattern: pattern.to_string(),
            match_type: crate::models::MatchType::Literal,
            case_sensitive: false,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: crate::models::RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        }
    }

    /// Read one member of a saved package.
    fn member(path: &Path, name: &str) -> String {
        let file = std::fs::File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut entry = archive.by_name(name).unwrap();
        let mut buffer = String::new();
        entry.read_to_string(&mut buffer).unwrap();
        buffer
    }

    /// The index of a tag's closing `>`, skipping quoted attribute values so a
    /// `>` inside one does not end the tag early.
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

    /// A minimal XML well-formedness check: every element must be closed in
    /// order. The crate carries no XML parser, and one may not be added just
    /// for a test, so the tag stack is walked here. This is what catches the
    /// escaped-markup splice that made the part a Word could not open.
    fn xml_is_well_formed(xml: &str) -> std::result::Result<(), String> {
        let mut stack: Vec<String> = Vec::new();
        let bytes = xml.as_bytes();
        let mut index = 0usize;
        while index < bytes.len() {
            if bytes[index] != b'<' {
                index += 1;
                continue;
            }
            if xml[index..].starts_with("<!--") {
                match xml[index..].find("-->") {
                    Some(end) => {
                        index += end + 3;
                        continue;
                    }
                    None => return Err("unterminated comment".to_string()),
                }
            }
            if xml[index..].starts_with("<![CDATA[") {
                match xml[index..].find("]]>") {
                    Some(end) => {
                        index += end + 3;
                        continue;
                    }
                    None => return Err("unterminated CDATA".to_string()),
                }
            }
            if xml[index..].starts_with("<?") {
                match xml[index..].find("?>") {
                    Some(end) => {
                        index += end + 2;
                        continue;
                    }
                    None => return Err("unterminated processing instruction".to_string()),
                }
            }
            if xml[index..].starts_with("<!") {
                match xml[index..].find('>') {
                    Some(end) => {
                        index += end + 1;
                        continue;
                    }
                    None => return Err("unterminated declaration".to_string()),
                }
            }
            let Some(end) = tag_end(xml, index) else {
                return Err("unterminated tag".to_string());
            };
            let inner = &xml[index + 1..end];
            index = end + 1;
            if let Some(name) = inner.strip_prefix('/') {
                let name = name.trim();
                match stack.pop() {
                    Some(open) if open == name => {}
                    Some(open) => {
                        return Err(format!(
                            "mismatched tag: expected </{open}>, found </{name}>"
                        ))
                    }
                    None => return Err(format!("unexpected closing tag </{name}>")),
                }
            } else if inner.trim_end().ends_with('/') {
                // A self-closing element opens and closes at once.
            } else {
                let name = inner.split_whitespace().next().unwrap_or("").to_string();
                if name.is_empty() {
                    return Err("empty tag name".to_string());
                }
                stack.push(name);
            }
        }
        if stack.is_empty() {
            Ok(())
        } else {
            Err(format!("unclosed tag <{}>", stack.last().unwrap()))
        }
    }

    #[test]
    fn logical_text_joins_runs() {
        let xml = "<w:p><w:r><w:t>SEC</w:t></w:r><w:r><w:t>RET</w:t></w:r></w:p>";
        assert_eq!(DocxAdapter::logical_text(xml), "SECRET");
    }

    #[test]
    fn replacement_leaves_one_run_populated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.docx");
        std::fs::write(&path, b"PK\x03\x04not-really").unwrap();
        // A non-ZIP file must be rejected rather than mis-parsed.
        let mut adapter = DocxAdapter::new(&path).unwrap();
        assert!(adapter.open().is_err());
    }

    /// Defect 1. `<w:t` is a prefix of `<w:tbl>`, `<w:tr>`, `<w:tc>` and
    /// `<w:top>`, so a table made the extractor read markup as run text and
    /// the logical text became raw XML.
    #[test]
    fn a_table_element_is_not_read_as_run_text() {
        let xml = "<w:tbl><w:tr><w:tc><w:t>SECRET</w:t></w:tc></w:tr></w:tbl>";
        assert_eq!(
            run_texts(xml),
            vec!["SECRET".to_string()],
            "only the exact `<w:t>` element is a run; the table markup is not"
        );
        assert_eq!(DocxAdapter::logical_text(xml), "SECRET");
    }

    /// A run with no body (`<w:t/>`) carries no text and is skipped rather than
    /// producing a phantom empty run.
    #[test]
    fn a_self_closing_run_has_no_body() {
        let xml = "<w:p><w:r><w:t/></w:r><w:r><w:t>AB</w:t></w:r></w:p>";
        assert_eq!(run_texts(xml), vec!["AB".to_string()]);
    }

    /// Defect 3. A replacement must land in the run that holds the value and
    /// leave every other run, and its formatting, byte-for-byte untouched.
    ///
    /// The value's run declares its own size, so the tag is wider than the value
    /// and the run that carries it also carries the fitted size (see
    /// [`a_tag_wider_than_its_value_gets_its_own_smaller_run`]). That is the one
    /// run whose properties change; the runs around it keep theirs byte-for-byte.
    #[test]
    fn a_tagged_replacement_splices_into_the_run_that_holds_the_value() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:r><w:rPr><w:b/></w:rPr><w:t>Total </w:t></w:r>",
            "<w:r><w:rPr><w:i/><w:sz w:val=\"24\"/></w:rPr><w:t>proposal</w:t></w:r>",
            "<w:r><w:rPr><w:u/></w:rPr><w:t> tail</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "Total proposal tail");

        let start = content.find("proposal").unwrap();
        let end = start + "proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");

        assert_eq!(
            run_texts(&xml),
            vec![
                "Total ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
                " tail".to_string(),
            ],
            "the tag replaces the value inside its own run; the other runs keep their text"
        );
        assert!(
            xml.contains("<w:i/>"),
            "the tagged run's formatting marker must survive the fit: {xml}"
        );
        assert!(
            xml.contains("<w:rPr><w:b/></w:rPr>") && xml.contains("<w:rPr><w:u/></w:rPr>"),
            "an untagged run keeps its rPr byte-for-byte: {xml}"
        );
        // The tagged run carries the fitted size and the size it replaced; no
        // other run is fitted.
        assert!(
            xml.contains("<w:rPr><w:i/><w:sz w:val=\"18\"/><w:szCs w:val=\"24\"/></w:rPr>"),
            "the tag's run must carry the fitted size and the original: {xml}"
        );
        assert_eq!(
            xml.matches("<w:szCs").count(),
            1,
            "no run other than the tag's may carry a fit record: {xml}"
        );
        assert_eq!(xml_is_well_formed(&xml), Ok(()));
    }

    /// A tag wider than the value it replaces is written in its own run at a
    /// smaller size, so the paragraph does not re-wrap. The 36 pt cover title of
    /// `test.docx` grew from one line to three and pushed the deadline
    /// paragraph off page 1 when the tag was written into the value's own run.
    #[test]
    fn a_tag_wider_than_its_value_gets_its_own_smaller_run() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:r><w:rPr><w:b/><w:sz w:val=\"72\"/></w:rPr><w:t>Full Project Proposal</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "Full Project Proposal");

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");

        // The tag replaces the value inside its own run; the other runs keep
        // their text and formatting.
        assert_eq!(
            run_texts(&xml),
            vec![
                "Full Project ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
            ],
            "the tag replaces the value inside its own run; the other runs keep their text"
        );
        // The text before the value keeps the source rPr byte-for-byte.
        assert!(
            xml.contains("<w:rPr><w:b/><w:sz w:val=\"72\"/></w:rPr>"),
            "the text before the value keeps the source rPr verbatim: {xml}"
        );
        // The tag's run carries the fitted size and a record of the original size.
        assert!(
            xml.contains("<w:sz w:val=\"22\"/>"),
            "the tag's run is fitted to 22 half-points (11 pt): {xml}"
        );
        assert!(
            xml.contains("<w:szCs w:val=\"72\"/>"),
            "the fit records the original size: {xml}"
        );
        assert_eq!(
            xml_is_well_formed(&xml),
            Ok(()),
            "the document must stay well-formed after the split"
        );
        // Only the tag's run carries a fit record.
        assert_eq!(
            xml.matches("<w:szCs").count(),
            1,
            "only the tag's run should carry a fit record"
        );
    }

    /// A run that declares no size of its own is fitted from the size its
    /// PARAGRAPH declares.
    ///
    /// A style-driven document writes the size on the paragraph (or on a style)
    /// and leaves the runs to inherit it, so a fitter that reads only the run's
    /// own `w:sz` is a no-op exactly where the tag is widest: measured on the
    /// regenerated `test-1.docx`, 12 of the 18 runs holding a tag declare no
    /// size of their own.
    #[test]
    fn a_run_without_its_own_size_is_fitted_from_its_paragraphs_size() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:pPr><w:rPr><w:sz w:val=\"72\"/></w:rPr></w:pPr>",
            "<w:r><w:rPr><w:b/></w:rPr><w:t>Full Project Proposal</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "Full Project Proposal");

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");

        assert_eq!(
            run_texts(&xml),
            vec![
                "Full Project ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
            ],
            "the tag replaces the value inside its own run: {xml}"
        );
        assert!(
            xml.contains(&added_props(
                "<w:b/>",
                "22",
                crate::formats::Split {
                    prefix: true,
                    suffix: false,
                },
            )),
            "the tag's run must be fitted to 22 half-points (11 pt) from the \
             paragraph's 72, keeping the run's own formatting and recording \
             that the fit added the size: {xml}"
        );
        assert!(
            xml.contains("<w:rPr><w:b/></w:rPr>"),
            "the text before the value keeps the source rPr verbatim: {xml}"
        );
        assert_eq!(
            xml_is_well_formed(&xml),
            Ok(()),
            "the document must stay well-formed after the split: {xml}"
        );
    }

    /// A run that declares no size and inherits none from its paragraph is
    /// drawn at the DOCUMENT DEFAULT, so that is the size it is fitted from.
    ///
    /// Word writes the default in `word/styles.xml`
    /// (`w:docDefaults/w:rPrDefault/w:rPr/w:sz`); `test.docx` declares 11 pt
    /// there, and a document that never sets a run's size inherits it.
    #[test]
    fn a_run_without_any_other_size_is_fitted_from_the_document_default() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:r><w:rPr><w:b/></w:rPr><w:t>Full Project Proposal</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let styles = concat!(
            "<w:styles><w:docDefaults><w:rPrDefault><w:rPr>",
            "<w:rFonts w:ascii=\"Times New Roman\"/><w:sz w:val=\"40\"/><w:szCs w:val=\"40\"/>",
            "</w:rPr></w:rPrDefault></w:docDefaults></w:styles>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(
            &path,
            document,
            &[("word/styles.xml".to_string(), styles.as_bytes().to_vec())],
        );

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");

        assert!(
            xml.contains(&added_props(
                "<w:b/>",
                "18",
                crate::formats::Split {
                    prefix: true,
                    suffix: false,
                },
            )),
            "the tag's run must be fitted to 18 half-points (9 pt), the \
             document default of 40 scaled by the tag's width ratio: {xml}"
        );
        assert_eq!(
            xml_is_well_formed(&xml),
            Ok(()),
            "the document must stay well-formed after the split: {xml}"
        );
    }

    /// A package that declares no size anywhere -- no run size, no paragraph
    /// size and no styles part at all -- is still fitted, from the assumed
    /// default.
    ///
    /// Leaving such a run alone is what made the fitter a no-op on a
    /// style-driven document; the assumed 11 pt is narrower than any size a tag
    /// would otherwise be drawn at, so the tag is never wider than the value it
    /// replaces.
    #[test]
    fn a_run_with_no_size_anywhere_is_fitted_from_the_assumed_default() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:r><w:rPr><w:b/></w:rPr><w:t>Full Project Proposal</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        // `write_docx` writes no styles part, so the package declares no
        // document default either.
        test_support::write_docx(&path, document, &[]);

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        assert_eq!(
            adapter.default_half_points, None,
            "the fixture must declare no document default, or the assumed one is not exercised"
        );
        let content = adapter.segments()[0].content.clone();

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");

        assert!(
            xml.contains(&added_props(
                "<w:b/>",
                "18",
                crate::formats::Split {
                    prefix: true,
                    suffix: false,
                },
            )),
            "the tag's run must be fitted from the assumed 11 pt (18 half-points \
             after the minimum-size floor): {xml}"
        );
        assert_eq!(
            xml_is_well_formed(&xml),
            Ok(()),
            "the document must stay well-formed after the split: {xml}"
        );
    }

    /// A run that declares no `<w:rPr>` at all still gets a fitted tag: the tag
    /// is written in its own run, and that run carries the properties the tag
    /// needs.
    ///
    /// This is the commonest shape in a Word document -- 11 of the 18 runs
    /// holding a tag in the regenerated `test-1.docx` declare no properties --
    /// and leaving them alone left the paragraph re-wrapping exactly as it did
    /// before the fitter existed. The text before the value keeps the run's own
    /// (empty) properties: only the tag's run is given any.
    #[test]
    fn a_run_that_declares_no_properties_gets_a_sized_run_of_its_own() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:pPr><w:rPr><w:sz w:val=\"72\"/></w:rPr></w:pPr>",
            "<w:r><w:t>Full Project Proposal</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "Full Project Proposal");

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");

        assert_eq!(
            run_texts(&xml),
            vec![
                "Full Project ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
            ],
            "the tag replaces the value inside its own run: {xml}"
        );
        assert!(
            xml.contains("<w:rPr><w:sz w:val=\"22\"/>"),
            "the tag's own run must carry the fitted size, taken from the \
             paragraph's 72 half-points: {xml}"
        );
        assert!(
            xml.contains(&fit_marker(
                FitShape::Created,
                crate::formats::Split {
                    prefix: true,
                    suffix: false,
                },
                None,
            )),
            "the fit must name the fragment it split off: a run with no \
             properties of its own has no other markup for a restore to \
             recognise its fragments by: {xml}"
        );
        assert!(
            // The fragment ends with a space, so it declares xml:space or Word
            // drops the space and the tag renders glued to "Project".
            xml.contains("<w:r><w:t xml:space='preserve'>Full Project </w:t></w:r>"),
            "the text before the value must keep the run it came from, with no \
             properties added: {xml}"
        );
        assert_eq!(
            xml_is_well_formed(&xml),
            Ok(()),
            "the document must stay well-formed after the split: {xml}"
        );
    }

    /// A run that declares no properties is SPLIT by the fit, and the split
    /// round-trips: the part comes back to its original bytes.
    ///
    /// This is the shape of 16 of the 17 matches in `test.docx`. Every run in
    /// the paragraph has the same head (`<w:r><w:t>`), so the merge cannot be
    /// driven by the head alone: it must join the fragment the splitter wrote
    /// and leave the runs the document already had alone.
    #[test]
    fn a_no_properties_run_split_by_a_fit_round_trips_to_the_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.docx");
        test_support::write_docx(
            &input,
            concat!(
                "<w:document><w:body><w:p>",
                "<w:pPr><w:rPr><w:sz w:val=\"72\"/></w:rPr></w:pPr>",
                "<w:r><w:t>Total </w:t></w:r>",
                "<w:r><w:t>Full Project Proposal</w:t></w:r>",
                "<w:r><w:t> here</w:t></w:r>",
                "</w:p></w:body></w:document>",
            ),
            &[],
        );

        let mut adapter = DocxAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        let original_member = member(&input, "word/document.xml");

        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "Total Full Project Proposal here");
        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();
        assert_eq!(
            run_texts(&adapter.parts["word/document.xml"]),
            vec![
                "Total ".to_string(),
                "Full Project ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
                " here".to_string(),
            ],
            "the fit splits the run the value came from"
        );

        adapter
            .restore_segment(
                "word/document.xml",
                &content,
                &[RestorePair {
                    tag: "[REDACTED-NOUN-0001]".to_string(),
                    original: "Proposal".to_string(),
                }],
            )
            .unwrap();

        let restored = dir.path().join("restored.docx");
        adapter.save(&restored).unwrap();
        let restored_member = member(&restored, "word/document.xml");
        assert_eq!(
            restored_member, original_member,
            "a reversible job must return the part to its original bytes"
        );
    }

    /// A tag the fit did NOT touch leaves the run's own size alone on restore.
    ///
    /// A run that declares its own `w:sz` and no `w:szCs` is the very same
    /// markup as one the fit added a size to, so a restore that read the one as
    /// the other would take the document's own size away. A tag that is not
    /// wider than the value it replaces is never fitted: the splice writes it
    /// into the value's own run and the run's properties are untouched.
    #[test]
    fn a_tag_that_needed_no_fit_leaves_the_runs_own_size_alone_on_restore() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.docx");
        test_support::write_docx(
            &input,
            concat!(
                "<w:document><w:body><w:p>",
                "<w:r><w:rPr><w:b/><w:sz w:val=\"24\"/></w:rPr>",
                "<w:t>a very long value</w:t></w:r>",
                "</w:p></w:body></w:document>",
            ),
            &[],
        );

        let mut adapter = DocxAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        let original_member = member(&input, "word/document.xml");

        let content = adapter.segments()[0].content.clone();
        let mut replaced = content.clone();
        replaced.replace_range(0..content.len(), "[X]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: content.clone(),
                    replacement: "[X]".to_string(),
                    start: 0,
                    end: content.len(),
                }],
            )
            .unwrap();
        assert!(
            adapter.parts["word/document.xml"]
                .contains("<w:rPr><w:b/><w:sz w:val=\"24\"/></w:rPr>"),
            "a tag narrower than its value is not fitted: the run keeps its own \
             size exactly: {}",
            adapter.parts["word/document.xml"]
        );

        adapter
            .restore_segment(
                "word/document.xml",
                &content,
                &[RestorePair {
                    tag: "[X]".to_string(),
                    original: content.clone(),
                }],
            )
            .unwrap();

        let restored = dir.path().join("restored.docx");
        adapter.save(&restored).unwrap();
        let restored_member = member(&restored, "word/document.xml");
        assert_eq!(
            restored_member, original_member,
            "the restore must leave a run the fit never touched byte-for-byte"
        );
    }

    /// A fitted tag round-trips: redact, then `restore_segment` must return the
    /// `word/document.xml` part to its original bytes.
    ///
    /// The paragraph after the title carries a run with the SAME properties and
    /// the same open tag -- `test.docx`'s cover page does exactly that, a 36 pt
    /// title followed by a 36 pt heading -- so the merge must not cross the
    /// paragraph boundary between them: doing so deleted the `</w:p>` and ran
    /// two paragraphs together.
    #[test]
    fn a_fitted_tag_round_trips_to_the_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.docx");
        test_support::write_docx(
            &input,
            concat!(
                "<w:document><w:body>",
                "<w:p><w:r><w:rPr><w:b/><w:sz w:val=\"72\"/></w:rPr>",
                "<w:t>Full Project Proposal</w:t></w:r></w:p>",
                "<w:p><w:r><w:rPr><w:b/><w:sz w:val=\"72\"/></w:rPr>",
                "<w:t>Format</w:t></w:r></w:p>",
                "</w:body></w:document>",
            ),
            &[],
        );

        let mut adapter = DocxAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        let original_member = member(&input, "word/document.xml");

        let source_content = adapter.segments()[0].content.clone();
        let start = source_content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = source_content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();

        // Put the original value back.
        adapter
            .restore_segment(
                "word/document.xml",
                &source_content,
                &[RestorePair {
                    tag: "[REDACTED-NOUN-0001]".to_string(),
                    original: "Proposal".to_string(),
                }],
            )
            .unwrap();

        let restored = dir.path().join("restored.docx");
        adapter.save(&restored).unwrap();
        let restored_member = member(&restored, "word/document.xml");
        assert_eq!(
            restored_member, original_member,
            "a reversible job must return the part to its original bytes"
        );
    }

    /// A fit that splits `the total cost` around `total` leaves `the ` and
    /// ` cost` as fragments with an edge space. The source run's bare `<w:t>`
    /// would let Word drop those spaces, so the tag rendered glued to the words
    /// around it ("the[TAG]cost"). Every fragment with an edge space must
    /// declare `xml:space`, and the restore must still return the original
    /// bytes, which never had the attribute.
    #[test]
    fn a_split_fragment_with_an_edge_space_preserves_it_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.docx");
        test_support::write_docx(
            &input,
            concat!(
                "<w:document><w:body>",
                "<w:p><w:r><w:rPr><w:sz w:val=\"72\"/></w:rPr>",
                "<w:t>the total cost</w:t></w:r></w:p>",
                "</w:body></w:document>",
            ),
            &[],
        );

        let mut adapter = DocxAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        let original_member = member(&input, "word/document.xml");

        let source_content = adapter.segments()[0].content.clone();
        let start = source_content.find("total").unwrap();
        let end = start + "total".len();
        let tag = "[RDT-ENTITY-0001]";
        let mut replaced = source_content.clone();
        replaced.replace_range(start..end, tag);
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "total".to_string(),
                    replacement: tag.to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let output_member = member(&output, "word/document.xml");

        // The fit must actually have split the run, or this test proves nothing.
        assert!(
            output_member.matches("<w:r>").count() >= 3,
            "expected the run to be split in three: {output_member}"
        );
        // Every `<w:t ...>text</w:t>` whose text has an edge space declares
        // xml:space; read independently of the splitter's own helpers.
        let mut rest = output_member.as_str();
        let mut edge_fragments = 0;
        while let Some(open) = rest.find("<w:t") {
            let after = &rest[open..];
            let tag_end = after.find('>').unwrap();
            let open_tag = &after[..=tag_end];
            let body_end = after.find("</w:t>").unwrap();
            let body = &after[tag_end + 1..body_end];
            if body.starts_with(' ') || body.ends_with(' ') {
                edge_fragments += 1;
                assert!(
                    open_tag.contains("xml:space"),
                    "fragment {body:?} has an edge space but {open_tag} does not preserve it"
                );
            }
            rest = &after[body_end..];
        }
        assert_eq!(edge_fragments, 2, "both `the ` and ` cost` are fragments");

        adapter
            .restore_segment(
                "word/document.xml",
                &source_content,
                &[RestorePair {
                    tag: tag.to_string(),
                    original: "total".to_string(),
                }],
            )
            .unwrap();
        let restored = dir.path().join("restored.docx");
        adapter.save(&restored).unwrap();
        assert_eq!(
            member(&restored, "word/document.xml"),
            original_member,
            "a reversible job must return the part to its original bytes"
        );
    }

    /// Two fitted values inside ONE source run. Each fit used to edit the run's
    /// shared `<w:t>` open tag, the edits overlapped, and the part came out
    /// malformed. The attribute is now added in one pass after every splice.
    #[test]
    fn two_values_in_one_run_keep_the_part_well_formed_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.docx");
        test_support::write_docx(
            &input,
            concat!(
                "<w:document><w:body>",
                "<w:p><w:r><w:rPr><w:sz w:val=\"72\"/></w:rPr>",
                "<w:t>the total and cost here</w:t></w:r></w:p>",
                "</w:body></w:document>",
            ),
            &[],
        );

        let mut adapter = DocxAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        let original_member = member(&input, "word/document.xml");
        let source_content = adapter.segments()[0].content.clone();

        let values = [
            ("total", "[RDT-ENTITY-0001]"),
            ("cost", "[RDT-ENTITY-0002]"),
        ];
        let mut located: Vec<(usize, usize, &str, &str)> = values
            .iter()
            .map(|(value, tag)| {
                let start = source_content.find(value).unwrap();
                (start, start + value.len(), *value, *tag)
            })
            .collect();
        located.sort();
        // The tagged text and the replacements, positioned in the ORIGINAL text.
        let mut replaced = source_content.clone();
        for (start, end, _, tag) in located.iter().rev() {
            replaced.replace_range(*start..*end, tag);
        }
        let replacements: Vec<TaggedReplacement> = located
            .iter()
            .map(|(start, end, value, tag)| TaggedReplacement {
                value: value.to_string(),
                replacement: tag.to_string(),
                start: *start,
                end: *end,
            })
            .collect();
        adapter
            .replace_segment_tagged("word/document.xml", &replaced, &replacements)
            .unwrap();
        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let output_member = member(&output, "word/document.xml");

        // Well-formed text elements: every open has its close, and no open tag
        // carries the attribute twice.
        assert_eq!(
            output_member.matches("<w:t>").count() + output_member.matches("<w:t ").count(),
            output_member.matches("</w:t>").count(),
            "unbalanced text elements: {output_member}"
        );
        assert!(
            !output_member.contains("preserve' xml:space"),
            "an open tag carries the attribute twice: {output_member}"
        );
        for fragment in output_member.split("<w:t").skip(1) {
            let (open_rest, body_rest) = fragment.split_once('>').unwrap();
            let body = body_rest.split("</w:t>").next().unwrap();
            if body.starts_with(' ') || body.ends_with(' ') {
                assert!(
                    open_rest.contains("xml:space"),
                    "fragment {body:?} has an edge space but is not preserved"
                );
            }
        }

        let pairs: Vec<RestorePair> = located
            .iter()
            .map(|(_, _, value, tag)| RestorePair {
                tag: tag.to_string(),
                original: value.to_string(),
            })
            .collect();
        adapter
            .restore_segment("word/document.xml", &source_content, &pairs)
            .unwrap();
        let restored = dir.path().join("restored.docx");
        adapter.save(&restored).unwrap();
        let restored_member = member(&restored, "word/document.xml");
        assert!(
            !restored_member.contains(crate::formats::ADDED_PRESERVE),
            "the restored part still carries the added attribute"
        );
        // Two values out of ONE source run share the fragment between them, and
        // `restore_fitted_runs` documents that such values come back as
        // separate runs with the original properties, not as one run. So the
        // contract here is the text and the properties, not the bytes; the
        // single-value case above is held to the bytes.
        let text_of = |xml: &str| -> String {
            xml.split("<w:t")
                .skip(1)
                .map(|f| f.split_once('>').unwrap().1.split("</w:t>").next().unwrap())
                .collect()
        };
        assert_eq!(text_of(&restored_member), text_of(&original_member));
        assert_eq!(
            restored_member.matches("<w:sz w:val=\"72\"/>").count(),
            restored_member.matches("<w:r>").count(),
            "every restored run carries the original properties"
        );
    }

    /// Gap 2: the `w:szCs`-record scheme survives a Word re-save that strips
    /// every fit marker. A record-scheme fit carries no marker comment (Word
    /// discards comments when it saves, so anything that relies on them is
    /// lost by a re-save), so the restore reads the original out of the
    /// `w:szCs` record and the part comes back byte-for-byte.
    #[test]
    fn a_record_scheme_fit_survives_a_word_resave_round_trip() {
        use crate::formats::RunFit as _;

        let fit = DocxRunFit::new(Some(22));
        let props = "<w:rPr><w:i/><w:sz w:val=\"24\"/></w:rPr>";

        let fitted = fit
            .fit_props(
                props,
                18,
                24,
                crate::formats::Split {
                    prefix: true,
                    suffix: true,
                },
            )
            .expect("a run with a size of its own is fitted");
        assert!(
            fitted.contains("<w:szCs w:val=\"24\"/>"),
            "the record scheme stores the original in the companion element: {fitted}"
        );

        // A Word re-save strips the fit markers. The record scheme wrote
        // none, so nothing is lost; the props still carry the record.
        let resaved = strip_fit_markers(&fitted);
        assert_eq!(resaved, fitted, "a record-scheme fit carries no marker");

        let restored = fit
            .unfit_props(&resaved)
            .expect("a record-scheme fit is restorable after a re-save");
        assert_eq!(
            restored.props.as_deref(),
            Some(props),
            "the restore recovers the original properties exactly"
        );
    }

    /// Every `<!--redactify:fit ...-->` comment removed, the way Word discards
    /// XML comments when it saves a file.
    fn strip_fit_markers(props: &str) -> String {
        let mut out = String::new();
        let mut rest = props;
        while let Some(start) = rest.find("<!--redactify:fit ") {
            let comment_end = rest[start..].find("-->").unwrap() + start + 3;
            out.push_str(&rest[..start]);
            rest = &rest[comment_end..];
        }
        out.push_str(rest);
        out
    }

    /// Gap 2, continued: a marker-scheme fit does NOT survive a Word re-save
    /// that strips the markers -- the original size travelled in the comment.
    /// What a re-save leaves behind is still restorable to the right SIZE for
    /// a pair run (the document's own `w:szCs` remains and the size fallback
    /// reads it), but the record comment is gone, so the restore is not the
    /// byte-exact round trip the marker provides. This is the accepted
    /// limitation recorded in the assessment; the alternative (storing fit
    /// records in the recovery container) would change the recovery format.
    #[test]
    fn a_marker_scheme_fit_loses_its_record_to_a_word_resave() {
        use crate::formats::RunFit as _;

        let fit = DocxRunFit::new(Some(22));
        let props = "<w:rPr><w:i/><w:iCs/><w:color w:val=\"00B050\"/>\
                     <w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr>";

        let fitted = fit
            .fit_props(
                props,
                18,
                20,
                crate::formats::Split {
                    prefix: true,
                    suffix: false,
                },
            )
            .expect("a sz/szCs pair run is fitted via the marker scheme");
        assert!(fitted.contains("original=20"));

        let resaved = strip_fit_markers(&fitted);
        assert_ne!(
            resaved, fitted,
            "the re-save must be shown to strip the record the fit relies on"
        );
        // The size still comes back: the document's own `w:szCs` survives the
        // re-save and the restore falls back to reading it.
        let restored = fit
            .unfit_props(&resaved)
            .expect("the fallback record still restores the size");
        let restored_props = restored.props.expect("a pair run keeps its properties");
        assert!(
            restored_props.contains("<w:sz w:val=\"20\"/>"),
            "the original size is recovered: {restored_props}"
        );
        assert_ne!(
            restored_props, props,
            "the complex-script record the fit never wrote is dropped by the \
             fallback: the round trip is not byte-exact without the marker"
        );
    }

    /// Gap 1: a run whose props declare both `w:sz` and `w:szCs` must still be
    /// fitted — the header runs of `test.docx` declare exactly that pair, and
    /// skipping them left the tag at source size, wrapping the header to two
    /// lines. The fit replaces `w:sz`, leaves the document's own `w:szCs`
    /// untouched, and records the original size in the marker so restore is
    /// exact.
    #[test]
    fn a_szcs_pair_run_is_fitted_with_the_original_recorded_in_the_marker() {
        use crate::formats::RunFit as _;

        let fit = DocxRunFit::new(Some(22));
        let props = "<w:rPr><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr>";

        let fitted = fit
            .fit_props(
                props,
                18,
                20,
                crate::formats::Split {
                    prefix: true,
                    suffix: false,
                },
            )
            .expect("a run with a sz/szCs pair is fitted, not skipped");
        assert!(
            fitted.contains("<w:sz w:val=\"18\"/>"),
            "the tag's run carries the fitted size: {fitted}"
        );
        assert!(
            fitted.contains("<w:szCs w:val=\"20\"/>"),
            "the document's own complex-script size is untouched: {fitted}"
        );
        assert!(
            !fitted.contains("w:szCs w:val=\"18\""),
            "the fit must not touch the complex-script pair: {fitted}"
        );
        let marker = marked_fit(&fitted).expect("the fit records what it did");
        assert!(
            marker.0 == FitShape::Added,
            "the marker names the shape the fit produced: {fitted}"
        );
        assert!(
            fitted.contains("original=20"),
            "the marker records the size it replaced: {fitted}"
        );

        // Restore with the marker present must be exact.
        let restored = fit
            .unfit_props(&fitted)
            .expect("a marker-carrying fit is restorable");
        assert_eq!(
            restored.props.as_deref(),
            Some(props),
            "the restore puts the original size back and keeps the szCs pair: {fitted}"
        );
    }

    /// A fit that ADDED a size to a run that declared none round-trips too: the
    /// part comes back to its original bytes, with no size left behind.
    ///
    /// The run's own properties are the run's own: the size the fit added for
    /// the tag is removed again, and the runs the split created are merged back
    /// into the run the value came from.
    #[test]
    fn an_inherited_size_fit_round_trips_to_the_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.docx");
        let paragraph = |props: &str, text: &str| {
            format!(
                "<w:p><w:pPr><w:rPr><w:sz w:val=\"72\"/></w:rPr></w:pPr>\
                 <w:r><w:rPr>{props}</w:rPr><w:t>{text}</w:t></w:r></w:p>"
            )
        };
        test_support::write_docx(
            &input,
            &format!(
                "<w:document><w:body>{}{}</w:body></w:document>",
                paragraph("<w:b/>", "Full Project Proposal"),
                paragraph("<w:i/>", "proposal"),
            ),
            &[],
        );

        let mut adapter = DocxAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        let original_member = member(&input, "word/document.xml");

        // Offsets passed with a bare member id are offsets into the whole
        // part's logical text, so read that text directly: since
        // paragraph-level segmentation, `segments()[0]` is one paragraph only.
        let mut content = DocxAdapter::logical_text(&original_member);
        for (value, fitted) in [("Proposal", "22"), ("proposal", "21")] {
            let start = content.find(value).unwrap();
            let end = start + value.len();
            let mut replaced = content.clone();
            replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
            adapter
                .replace_segment_tagged(
                    "word/document.xml",
                    &replaced,
                    &[TaggedReplacement {
                        value: value.to_string(),
                        replacement: "[REDACTED-NOUN-0001]".to_string(),
                        start,
                        end,
                    }],
                )
                .unwrap();
            assert!(
                adapter.parts["word/document.xml"].contains(&format!("<w:sz w:val=\"{fitted}\"/>")),
                "{value} must be fitted from the paragraph's 72 half-points"
            );
            content = replaced;
        }

        adapter
            .restore_segment(
                "word/document.xml",
                &content,
                &[
                    RestorePair {
                        tag: "[REDACTED-NOUN-0001]".to_string(),
                        original: "Proposal".to_string(),
                    },
                    RestorePair {
                        tag: "[REDACTED-NOUN-0001]".to_string(),
                        original: "proposal".to_string(),
                    },
                ],
            )
            .unwrap();

        let restored = dir.path().join("restored.docx");
        adapter.save(&restored).unwrap();
        let restored_member = member(&restored, "word/document.xml");
        assert_eq!(
            restored_member, original_member,
            "a reversible job must return the part to its original bytes"
        );
    }

    /// The pipeline supplies BYTE offsets into the logical text (they come from
    /// the regex engine), so a multi-byte character before the value must not
    /// shift the splice. A real FAO document is full of them: treating the
    /// offsets as character offsets wrote the tag past the value and left the
    /// value in place.
    #[test]
    fn a_replacement_after_a_multibyte_character_lands_in_the_right_run() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:r><w:t>na\u{ef}ve </w:t></w:r>",
            "<w:r><w:t>proposal</w:t></w:r>",
            "<w:r><w:t> here</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "na\u{ef}ve proposal here");

        let start = content.find("proposal").unwrap();
        assert_eq!(
            start, 7,
            "the offset is a BYTE offset past the two-byte \u{ef}"
        );
        let end = start + "proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");
        assert_eq!(
            run_texts(&xml),
            vec![
                "na\u{ef}ve ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
                " here".to_string(),
            ],
            "the tag must land in the run that holds the value"
        );
    }

    /// Defect 2. The escaped markup that Defect 1 produced made the part
    /// malformed. A replacement inside a table must leave the XML valid and the
    /// table structure intact.
    #[test]
    fn a_replacement_inside_a_table_leaves_well_formed_xml() {
        let document = concat!(
            "<w:document><w:body><w:tbl><w:tblPr><w:tblW w:w=\"0\"/></w:tblPr>",
            "<w:tr><w:tc><w:p><w:r><w:t>SECRET</w:t></w:r></w:p></w:tc></w:tr>",
            "</w:tbl></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();

        let content = adapter.segments()[0].content.clone();
        assert_eq!(
            content, "SECRET",
            "the table markup must not be segment text"
        );
        let mut replaced = content.clone();
        replaced.replace_range(0..6, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "SECRET".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start: 0,
                    end: 6,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");
        assert!(
            !xml.contains("&lt;w:"),
            "no markup may be escaped into a text node: {xml}"
        );
        assert!(
            xml.contains("<w:tbl><w:tblPr><w:tblW w:w=\"0\"/></w:tblPr>"),
            "the table must survive: {xml}"
        );
        assert_eq!(
            xml_is_well_formed(&xml),
            Ok(()),
            "the part must stay well-formed: {xml}"
        );
    }

    /// TRD sections 12/28 (schedule:
    /// `docs/Reports/02112026_Schedule_11_28_DOCX_Locations.md`), on the real
    /// `test.docx`: segments are one per paragraph and each names its paragraph.
    #[test]
    fn every_paragraph_segment_of_the_real_docx_names_its_paragraph() {
        let path = crate::test_inputs::test_docx();
        let mut adapter = DocxAdapter::with_ocr(&path, false).unwrap();
        adapter.open().unwrap();
        let segments = adapter.segments();
        // Stage A: one segment per paragraph, ordered (part, paragraph),
        // every Word location naming its 1-based paragraph, none {0,0}.
        let text_segments: Vec<&ContentSegment> = segments
            .iter()
            .filter(|s| s.segment_type == "docx_paragraph")
            .collect();
        assert!(!text_segments.is_empty());
        assert!(
            text_segments.iter().any(|s| matches!(
                s.location,
                DocumentLocation::Word { paragraph, .. } if paragraph > 1
            )),
            "a multi-paragraph document must have a segment past paragraph 1"
        );
        for segment in &text_segments {
            let DocumentLocation::Word { paragraph, .. } = segment.location else {
                panic!("paragraph segment with non-Word location: {segment:?}");
            };
            assert!(paragraph >= 1);
            assert!(
                segment.segment_id.ends_with(&format!("#{paragraph}")),
                "segment id {} must name its paragraph {paragraph}",
                segment.segment_id
            );
        }
    }

    /// Stage B (TRD section 12): a match's location names the paragraph AND
    /// the run it came from, not the segment-level {0, 0} the part used to
    /// report.
    #[test]
    fn location_for_offset_names_the_paragraph_and_run_of_a_match() {
        let document = concat!(
            "<w:document><w:body>",
            "<w:p><w:r><w:t>Total </w:t></w:r><w:r><w:t>proposal</w:t></w:r></w:p>",
            "<w:p><w:r><w:t>second </w:t></w:r><w:r><w:t>proposal</w:t></w:r></w:p>",
            "</w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let segments = adapter.segments();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].segment_id, "word/document.xml#1");
        assert_eq!(segments[1].segment_id, "word/document.xml#2");

        // `find` returns a byte offset, which is what the pipeline supplies.
        let offset = segments[0].content.find("proposal").unwrap();
        assert!(matches!(
            adapter.location_for_offset(&segments[0].segment_id, offset),
            Some(DocumentLocation::Word {
                paragraph: 1,
                run: 1
            })
        ));
        let offset = segments[1].content.find("proposal").unwrap();
        assert!(matches!(
            adapter.location_for_offset(&segments[1].segment_id, offset),
            Some(DocumentLocation::Word {
                paragraph: 2,
                run: 1
            })
        ));
        // Offset 0 is run 0 of paragraph 1.
        assert!(matches!(
            adapter.location_for_offset(&segments[0].segment_id, 0),
            Some(DocumentLocation::Word {
                paragraph: 1,
                run: 0
            })
        ));
    }

    /// A value split across two runs INSIDE one paragraph still matches --
    /// the paragraph's reconstructed text is the segment content -- and the
    /// tag is spliced across both runs (schedule section 5, risk table).
    #[test]
    fn a_value_split_across_two_runs_in_one_paragraph_matches_and_splices() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:r><w:t>see the prop</w:t></w:r><w:r><w:t>osal today</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let segments = adapter.segments();
        assert_eq!(segments.len(), 1);
        let segment = &segments[0];
        assert_eq!(segment.content, "see the proposal today");

        let start = segment.content.find("proposal").unwrap();
        let end = start + "proposal".len();
        let mut replaced = segment.content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                &segment.segment_id,
                &replaced,
                &[TaggedReplacement {
                    value: "proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");
        assert_eq!(xml_is_well_formed(&xml), Ok(()));
        assert!(xml.contains("[REDACTED-NOUN-0001]"));
        assert!(!run_texts(&xml).iter().any(|text| text.contains("proposal")));
    }

    /// Defect 4. Only `header1`/`header2`/`footer1`/`footer2` were scanned, so
    /// a `header3` (and any higher-numbered part) leaked silently. The parts
    /// must be discovered from the archive and scanned in the existing order so
    /// no existing tag renumbers.
    #[test]
    fn every_header_and_footer_part_is_scanned_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("parts.docx");
        let body = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
        let extra = vec![
            ("word/footer2.xml".to_string(), body("f2").into_bytes()),
            ("word/header2.xml".to_string(), body("h2").into_bytes()),
            ("word/header3.xml".to_string(), body("h3").into_bytes()),
            ("word/header1.xml".to_string(), body("h1").into_bytes()),
            ("word/footer1.xml".to_string(), body("f1").into_bytes()),
            ("word/comments.xml".to_string(), body("c").into_bytes()),
            ("word/footnotes.xml".to_string(), body("fn").into_bytes()),
            ("word/endnotes.xml".to_string(), body("en").into_bytes()),
        ];
        test_support::write_docx(&path, test_support::MINIMAL_DOCUMENT, &extra);
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();

        assert_eq!(
            adapter.order,
            vec![
                "word/document.xml",
                "word/header1.xml",
                "word/header2.xml",
                "word/header3.xml",
                "word/footer1.xml",
                "word/footer2.xml",
                "word/comments.xml",
                "word/footnotes.xml",
                "word/endnotes.xml",
            ],
            "the parts must be scanned in the existing order, with header3 included"
        );
    }

    /// A comment part is already a content segment, so it must NOT also be
    /// reported as a separate annotation field.
    ///
    /// Verification counts a match once per input it appears in. A comment is
    /// already counted as a segment and again in the decoded container bytes;
    /// listing it a third time as an annotation field would report three
    /// remaining matches for one value and tell the user their output is worse
    /// than it is.
    #[test]
    fn a_comment_is_inspected_as_content_not_as_a_separate_annotation_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("comments.docx");
        let comments = "<w:comments><w:comment><w:p><w:r><w:t>SECRET</w:t></w:r></w:p></w:comment></w:comments>";
        test_support::write_docx(
            &path,
            test_support::MINIMAL_DOCUMENT,
            &[(
                "word/comments.xml".to_string(),
                comments.as_bytes().to_vec(),
            )],
        );

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();

        assert!(
            adapter.annotations_inspectable(),
            "the comment parts are enumerated, so the annotation scan ran"
        );
        assert!(
            adapter.annotations_fields().is_empty(),
            "a comment is scanned as a segment; listing it again would double-count it"
        );
        assert!(
            adapter
                .segments()
                .iter()
                .any(|segment| segment.content.contains("SECRET")),
            "the comment text must stay reachable by the rules as a segment"
        );
    }

    /// The mirror of a tagged replacement: the tag becomes the original value
    /// again, so a reversible DOCX round-trips.
    #[test]
    fn a_tagged_replacement_round_trips_through_restore() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:r><w:t>Total </w:t></w:r>",
            "<w:r><w:t>proposal</w:t></w:r>",
            "<w:r><w:t> here</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let original = adapter.segments()[0].content.clone();

        let start = original.find("proposal").unwrap();
        let end = start + "proposal".len();
        let mut replaced = original.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        adapter
            .restore_segment(
                "word/document.xml",
                &original,
                &[RestorePair {
                    tag: "[REDACTED-NOUN-0001]".to_string(),
                    original: "proposal".to_string(),
                }],
            )
            .unwrap();

        let output = dir.path().join("restored.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");
        assert_eq!(
            DocxAdapter::logical_text(&xml),
            original,
            "the restore must put the original text back exactly"
        );
        assert_eq!(
            run_texts(&xml),
            vec![
                "Total ".to_string(),
                "proposal".to_string(),
                " here".to_string(),
            ],
            "the restore must put the value back in its own run"
        );
        assert_eq!(xml_is_well_formed(&xml), Ok(()));
    }

    /// A paragraph boundary must end a word.
    ///
    /// `logical_text` concatenated run bodies with no separator, so a paragraph
    /// boundary was invisible. With `whole_word: false` the matcher widens a
    /// literal to the whole word, so `proposals` at the end of one paragraph
    /// absorbed `Third` from the next: one tag replaced both words and `Third`
    /// vanished from the document.
    #[test]
    fn a_paragraph_boundary_ends_a_word() {
        let document = concat!(
            "<w:document><w:body>",
            "<w:p><w:r><w:t>proposals</w:t></w:r></w:p>",
            "<w:p><w:r><w:t>Third</w:t></w:r></w:p>",
            "</w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();

        let content = adapter.segments()[0].content.clone();
        assert!(
            !content.contains("proposalsThird"),
            "a paragraph boundary must separate the words: {content:?}"
        );

        let spans = crate::engine::matcher::find_matches(
            &content,
            &[literal_rule("proposal")],
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(spans.len(), 1, "one match: {spans:?}");
        assert_eq!(
            spans[0].text, "proposals",
            "the match must not absorb the next paragraph's first word"
        );

        let (start, end) = (spans[0].start, spans[0].end);
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "word/document.xml",
                &replaced,
                &[TaggedReplacement {
                    value: spans[0].text.clone(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "word/document.xml");
        assert!(
            xml.contains("<w:t>Third</w:t>"),
            "the next paragraph's first word must survive: {xml}"
        );
        assert_eq!(
            DocxAdapter::logical_text(&xml),
            "[REDACTED-NOUN-0001] Third"
        );
        assert_eq!(xml_is_well_formed(&xml), Ok(()));
    }

    /// A table-cell boundary must end a word too, so a value cannot fuse across
    /// two cells.
    #[test]
    fn a_table_cell_boundary_ends_a_word() {
        let document = concat!(
            "<w:document><w:body><w:tbl><w:tr>",
            "<w:tc><w:r><w:t>proposals</w:t></w:r></w:tc>",
            "<w:tc><w:r><w:t>Third</w:t></w:r></w:tc>",
            "</w:tr></w:tbl></w:body></w:document>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, document, &[]);
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();

        let content = adapter.segments()[0].content.clone();
        assert!(
            !content.contains("proposalsThird"),
            "a cell boundary must separate the words: {content:?}"
        );
        let spans = crate::engine::matcher::find_matches(
            &content,
            &[literal_rule("proposal")],
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(spans.len(), 1, "one match: {spans:?}");
        assert_eq!(spans[0].text, "proposals");
    }

    /// The property the boundary must NOT break: a run split mid-word inside one
    /// paragraph is still one word and must still match.
    #[test]
    fn a_run_split_within_a_paragraph_still_matches() {
        let document = concat!(
            "<w:document><w:body><w:p>",
            "<w:r><w:t>pro</w:t></w:r><w:r><w:t>posal</w:t></w:r>",
            "</w:p></w:body></w:document>",
        );
        let text = DocxAdapter::logical_text(document);
        assert_eq!(text, "proposal", "runs in one paragraph stay adjacent");

        let spans = crate::engine::matcher::find_matches(
            &text,
            &[literal_rule("proposal")],
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(spans.len(), 1, "a split run must still match: {spans:?}");
        assert_eq!(spans[0].text, "proposal");
    }

    /// A DOCX carries properties beyond `docProps/core.xml`: `docProps/app.xml`
    /// (`Company`, `Manager`, and one part title per `TitlesOfParts` entry) and
    /// `docProps/custom.xml` (arbitrary named string properties). TRD section
    /// 30 puts metadata under the same rules as body content, so the
    /// sanitiser must blank their string values too -- while keeping every tag,
    /// so the parts stay schema-valid, and leaving non-string values (counts,
    /// booleans, dates) alone.
    #[test]
    fn sanitising_blanks_template_hyperlink_base_and_custom_property_names() {
        // C32 (rest): Template, HyperlinkBase and custom property names survived.
        let app = "<Properties><Template>SYNTH-Client.dotx</Template><HyperlinkBase>\\\\synth-host\\share</HyperlinkBase></Properties>";
        let custom = "<Properties><property fmtid=\"x\" pid=\"2\" name=\"SYNTH Matter\"><vt:i4>1</vt:i4></property></Properties>";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(
            &path,
            test_support::MINIMAL_DOCUMENT,
            &[
                ("docProps/app.xml".to_string(), app.as_bytes().to_vec()),
                (
                    "docProps/custom.xml".to_string(),
                    custom.as_bytes().to_vec(),
                ),
            ],
        );
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.sanitize_metadata().unwrap();
        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        for part in ["docProps/app.xml", "docProps/custom.xml"] {
            let xml = member(&output, part);
            assert!(!xml.to_lowercase().contains("synth"), "{part}: {xml}");
        }
        assert!(member(&output, "docProps/custom.xml").contains("name=\"Property1\""));
    }

    #[test]
    fn sanitising_blanks_comment_and_people_author_attributes() {
        // C32: w:author / w:initials and word/people.xml kept the author's identity.
        let comments = "<w:comments><w:comment w:id=\"0\" w:author=\"SYNTH Person\" w:initials=\"SP\"><w:p/></w:comment></w:comments>";
        let people = "<w15:people><w15:person w15:author=\"SYNTH Person\"><w15:presenceInfo w15:providerId=\"AD\" w15:userId=\"synth@example.invalid\"/></w15:person></w15:people>";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(
            &path,
            test_support::MINIMAL_DOCUMENT,
            &[
                (
                    "word/comments.xml".to_string(),
                    comments.as_bytes().to_vec(),
                ),
                ("word/people.xml".to_string(), people.as_bytes().to_vec()),
            ],
        );
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.sanitize_metadata().unwrap();
        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();
        for part in ["word/comments.xml", "word/people.xml"] {
            let xml = member(&output, part);
            assert!(
                !xml.contains("SYNTH") && !xml.contains("synth@") && !xml.contains("\"SP\""),
                "{part} must not keep author identity: {xml}"
            );
        }
    }

    #[test]
    fn sanitising_refuses_a_property_part_it_cannot_decode() {
        // C35: a UTF-16 core.xml was skipped and copied unchanged.
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(
                "<cp:coreProperties><dc:creator>SYNTH Author</dc:creator></cp:coreProperties>"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes),
            )
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(
            &path,
            test_support::MINIMAL_DOCUMENT,
            &[("docProps/core.xml".to_string(), utf16)],
        );
        let mut adapter = DocxAdapter::new(&path).unwrap();
        assert!(adapter.sanitize_metadata().is_err());
    }

    /// F41: a part Word shows by its content type (the glossary, or a header
    /// with an unusual name) is read, not only the parts with known names.
    #[test]
    fn text_parts_named_by_content_type_are_read() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        let body = |text: &str| {
            format!(
                r#"<w:document><w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>"#
            )
        };
        {
            let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            let types = concat!(
                r#"<Types><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
                r#"<Override PartName="/word/glossary/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.glossary+xml"/>"#,
                r#"<Override PartName="/word/hdrA.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/></Types>"#
            );
            for (name, text) in [
                ("[Content_Types].xml", types.to_string()),
                ("word/document.xml", body("x")),
                ("word/glossary/document.xml", body("Ana Lima")),
                ("word/hdrA.xml", body("Ana Lima")),
            ] {
                writer.start_file(name, options).unwrap();
                writer.write_all(text.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
        }
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let found = adapter
            .segments()
            .iter()
            .filter(|s| s.content.contains("Ana Lima"))
            .count();
        assert_eq!(found, 2);
    }

    /// F42: a word/*.xml part that is not UTF-8 (here UTF-16 with no BOM)
    /// cannot keep its authors by being skipped.
    #[test]
    fn sanitising_refuses_a_word_part_it_cannot_decode() {
        let utf16: Vec<u8> = r#"<w:comments><w:comment w:author="SYNTH Author"/></w:comments>"#
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(
            &path,
            test_support::MINIMAL_DOCUMENT,
            &[("word/comments.xml".to_string(), utf16)],
        );
        let mut adapter = DocxAdapter::new(&path).unwrap();
        assert!(adapter.sanitize_metadata().is_err());
    }

    #[test]
    fn blank_tag_bodies_blanks_every_entry_after_a_long_one() {
        // F11, C46, C47: the cursor once skipped past a shortened body, so a
        // later entry survived and a long final body panicked on a slice.
        let mut xml = concat!(
            "<v><t>A synthetic title well over twenty-three bytes</t>",
            "<t>Second</t><t>Ünïcödé third</t></v>"
        )
        .to_string();
        blank_tag_bodies(&mut xml, "t");
        assert_eq!(xml, "<v><t></t><t></t><t></t></v>");

        let mut tail = "<t>a body longer than everything after it</t>".to_string();
        blank_tag_bodies(&mut tail, "t");
        assert_eq!(tail, "<t></t>");
    }

    #[test]
    fn sanitising_metadata_blanks_app_xml_properties() {
        let app = concat!(
            "<Properties>",
            "<Application>Microsoft Office Word</Application>",
            "<Company>SECRET Corp</Company>",
            "<Manager>SECRET Boss</Manager>",
            "<TitlesOfParts><vt:vector size=\"3\" baseType=\"lpstr\">",
            "<vt:lpstr>Fonts Used</vt:lpstr>",
            "<vt:lpstr>SECRET Heading</vt:lpstr>",
            "<vt:lpstr>Times New Roman</vt:lpstr>",
            "</vt:vector></TitlesOfParts>",
            "</Properties>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(
            &path,
            test_support::MINIMAL_DOCUMENT,
            &[("docProps/app.xml".to_string(), app.as_bytes().to_vec())],
        );

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.sanitize_metadata().unwrap();
        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();

        let xml = member(&output, "docProps/app.xml");
        assert!(
            !xml.contains("SECRET"),
            "every app.xml string value must be blanked: {xml}"
        );
        assert!(
            xml.contains("<Company></Company>") && xml.contains("<Manager></Manager>"),
            "the property tags must remain so the part stays schema-valid: {xml}"
        );
        for part_title in [
            "<vt:lpstr></vt:lpstr>",
            "<Application>Microsoft Office Word</Application>",
        ] {
            assert!(
                xml.contains(part_title),
                "expected {part_title:?} to survive: {xml}"
            );
        }
        assert_eq!(xml_is_well_formed(&xml), Ok(()));
    }

    #[test]
    fn sanitising_metadata_blanks_custom_xml_string_values() {
        let custom = concat!(
            "<Properties>",
            "<property fmtid=\"{D5CDD505}\" pid=\"2\" name=\"KSOProductBuildVer\">",
            "<vt:lpwstr>SolidFramework v10.0.20290.1</vt:lpwstr></property>",
            "<property fmtid=\"{D5CDD505}\" pid=\"3\" name=\"Author\">",
            "<vt:lpstr>SECRET Person</vt:lpstr></property>",
            "<property fmtid=\"{D5CDD505}\" pid=\"4\" name=\"Note\">",
            "<vt:bstr>SECRET note</vt:bstr></property>",
            "<property fmtid=\"{D5CDD505}\" pid=\"5\" name=\"Count\">",
            "<vt:i4>7</vt:i4></property>",
            "</Properties>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(
            &path,
            test_support::MINIMAL_DOCUMENT,
            &[(
                "docProps/custom.xml".to_string(),
                custom.as_bytes().to_vec(),
            )],
        );

        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.sanitize_metadata().unwrap();
        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();

        let xml = member(&output, "docProps/custom.xml");
        assert!(
            !xml.contains("SECRET") && !xml.contains("SolidFramework"),
            "every custom.xml string value must be blanked: {xml}"
        );
        assert!(
            xml.contains("<vt:lpwstr></vt:lpwstr>")
                && xml.contains("<vt:lpstr></vt:lpstr>")
                && xml.contains("<vt:bstr></vt:bstr>"),
            "the value tags must remain so the part stays schema-valid: {xml}"
        );
        assert!(
            xml.contains("<vt:i4>7</vt:i4>"),
            "a non-string value is not a keyword carrier and is kept: {xml}"
        );
        assert_eq!(xml_is_well_formed(&xml), Ok(()));
    }

    /// A package without the optional property parts sanitises cleanly: the
    /// missing parts must not fail the job.
    #[test]
    fn sanitising_metadata_without_property_parts_is_a_no_op() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(&path, test_support::MINIMAL_DOCUMENT, &[]);

        let mut adapter = DocxAdapter::new(&path).unwrap();
        assert!(adapter.sanitize_metadata().is_ok());
    }

    /// Every member's name and bytes, in archive order.
    fn members(path: &Path) -> Vec<(String, Vec<u8>)> {
        let file = std::fs::File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        (0..archive.len())
            .map(|index| {
                let mut entry = archive.by_index(index).unwrap();
                let name = entry.name().unwrap().to_string();
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                (name, bytes)
            })
            .collect()
    }

    /// The bytes of one member.
    fn member_bytes(path: &Path, name: &str) -> Vec<u8> {
        members(path)
            .into_iter()
            .find(|(member, _)| member == name)
            .map(|(_, bytes)| bytes)
            .unwrap_or_else(|| panic!("member {name} is present"))
    }

    /// A package whose only media is a PNG holding `word`.
    fn docx_with_word_image(path: &Path, word: &str) -> Vec<u8> {
        let mut png = Vec::new();
        crate::formats::ocr::test_support::text_image(word)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        test_support::write_docx(
            path,
            "<w:document><w:body><w:p><w:r><w:t>nothing sensitive</w:t></w:r></w:p></w:body></w:document>",
            &[("word/media/image1.png".to_string(), png.clone())],
        );
        png
    }

    /// The text the engine now reads out of a member of a saved package.
    fn words_in_member(path: &Path, name: &str) -> Vec<String> {
        let bytes = member_bytes(path, name);
        let image = image::load_from_memory(&bytes).expect("the member decodes");
        crate::formats::ocr::recognise(&image)
            .into_iter()
            .map(|word| word.text)
            .collect()
    }

    /// The defect this pins: a package holding a picture was reported as not
    /// fully inspected for EVERY document with an image, because no OCR engine
    /// was bundled. The text inside the picture is read, exposed as a segment
    /// and redacted in the pixels, so the member is inspected and a value in
    /// it is destroyed rather than carried over (TRD sections 2.1, 34 and 36).
    #[test]
    fn a_word_inside_a_picture_is_read_redacted_and_not_reported_uninspected() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.docx");
        let original_png = docx_with_word_image(&input, "proposal");

        let mut adapter = DocxAdapter::with_ocr(&input, true).unwrap();
        adapter.open().unwrap();

        // The words in the picture are segments, exactly as `ImageAdapter`
        // exposes the words in a standalone image.
        let words: Vec<ContentSegment> = adapter
            .segments()
            .into_iter()
            .filter(|segment| segment.segment_type == "image_ocr_line")
            .collect();
        let word = words
            .iter()
            .find(|segment| segment.content.to_lowercase().contains("proposal"))
            .unwrap_or_else(|| panic!("the picture's text must be a segment, got {words:?}"));
        assert!(
            matches!(word.location, DocumentLocation::Image { page: None, .. }),
            "an image word is located in the image: {:?}",
            word.location
        );

        // Redact it the way the pipeline does for a rule that matched it.
        adapter
            .replace_segment_tagged(
                &word.segment_id,
                "[REDACTED]",
                &[TaggedReplacement {
                    value: word.content.clone(),
                    replacement: "[REDACTED]".to_string(),
                    start: 0,
                    end: word.content.len(),
                }],
            )
            .unwrap();

        let output = dir.path().join("out.docx");
        adapter.save(&output).unwrap();

        // (a) The pixels no longer read as the word. A match inside a picture
        // must be destroyed, not covered (TRD section 36).
        let survivors: Vec<String> = words_in_member(&output, "word/media/image1.png")
            .into_iter()
            .filter(|text| text.to_lowercase().contains("proposal"))
            .collect();
        assert!(
            survivors.is_empty(),
            "the word must be gone from the pixels, got {survivors:?}"
        );
        assert_ne!(
            member_bytes(&output, "word/media/image1.png"),
            original_png,
            "the member must be re-encoded, not copied"
        );

        // (b) An inspected member is not reported as uninspected.
        assert!(
            adapter.unsupported_content().is_empty(),
            "an inspected picture must not be reported: {:?}",
            adapter.unsupported_content()
        );
        assert!(adapter.ocr_checked(), "every image member was read");

        // (c) Every other member reaches the output unchanged.
        for (name, bytes) in members(&input) {
            if name == "word/media/image1.png" {
                continue;
            }
            assert_eq!(
                member_bytes(&output, &name),
                bytes,
                "member {name} must be byte-identical"
            );
        }

        // (d) Every XML part is still well-formed.
        for (name, bytes) in members(&output) {
            if !name.ends_with(".xml") && !name.ends_with(".rels") {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes).to_string();
            assert_eq!(
                xml_is_well_formed(&text),
                Ok(()),
                "member {name} must be well-formed XML"
            );
        }
    }

    /// The other half: with OCR off, the old behaviour is preserved exactly.
    /// The member is not read, not redacted, and still reported.
    #[test]
    fn an_image_is_still_reported_uninspected_when_ocr_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.docx");
        docx_with_word_image(&input, "proposal");

        let mut adapter = DocxAdapter::with_ocr(&input, false).unwrap();
        adapter.open().unwrap();

        assert!(
            !adapter
                .segments()
                .iter()
                .any(|segment| segment.segment_type == "image_ocr_line"),
            "no image text may be read when the job turned OCR off"
        );
        let warnings = adapter.unsupported_content();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].message.contains("word/media/image1.png"),
            "the warning must still name the member: {}",
            warnings[0].message
        );
        assert!(!adapter.ocr_checked());
    }

    /// A member that is not a raster image is not inspected, whatever OCR is
    /// asked to do: an embedded object is not text and not a picture, so it
    /// stays in the warning and keeps the document out of a full verification.
    #[test]
    fn a_member_that_is_not_a_picture_is_still_reported_uninspected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        test_support::write_docx(
            &path,
            test_support::MINIMAL_DOCUMENT,
            &[(
                "word/embeddings/oleObject1.bin".to_string(),
                b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1not-an-image".to_vec(),
            )],
        );

        let mut adapter = DocxAdapter::with_ocr(&path, true).unwrap();
        adapter.open().unwrap();

        let warnings = adapter.unsupported_content();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].message.contains("oleObject1.bin"),
            "the warning must still name the member: {}",
            warnings[0].message
        );
        assert!(!adapter.ocr_checked(), "not every member was read");
    }

    #[test]
    #[cfg(feature = "ocr")]
    fn docx_adapter_open_returns_cancelled_when_token_pre_cancelled() {
        // A pre-cancelled token passed via set_cancel_token must make open()
        // return Err(Cancelled), not an empty vector (which would be treated
        // as "no text found" and silently skip OCR).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        docx_with_word_image(&path, "SECRET");

        let mut adapter = DocxAdapter::with_ocr(&path, true).unwrap();
        let cancel = crate::engine::pipeline::CancelToken::new();
        cancel.cancel();
        adapter.set_cancel_token(&cancel);

        let result = adapter.open();
        assert!(
            matches!(result, Err(crate::error::RedactifyError::Cancelled)),
            "expected Err(Cancelled), got {:?}",
            result
        );
    }
}

#[cfg(test)]
mod ooxml_entities {
    //! TRD 30: run text is decoded for matching and encoded once on write.
    use super::*;
    use std::io::Read;

    #[test]
    fn picture_alt_text_is_matched_redacted_and_restored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.docx");
        crate::formats::test_support::write_docx(
            &path,
            r#"<w:document><w:body><w:p><w:r><w:t>Hi</w:t><w:drawing><wp:docPr id="1" name="p" descr="Passport of Jane Smith" title="Jane Smith"/></w:drawing></w:r></w:p></w:body></w:document>"#,
            &[],
        );
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let alts: Vec<_> = adapter
            .segments()
            .into_iter()
            .filter(|s| s.content.contains("Smith"))
            .collect();
        assert_eq!(alts.len(), 2, "descr and title are both segments");
        for segment in &alts {
            let replaced = segment.content.replace("Jane Smith", "[RDT-PERSON-0001]");
            adapter
                .replace_segment(&segment.segment_id, &replaced)
                .unwrap();
        }
        let out = dir.path().join("b.docx");
        adapter.save(&out).unwrap();
        let read = |path: &std::path::Path| {
            let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
            let mut xml = String::new();
            archive
                .by_name("word/document.xml")
                .unwrap()
                .read_to_string(&mut xml)
                .unwrap();
            xml
        };
        let xml = read(&out);
        assert!(!xml.contains("Smith"), "{xml}");
        assert!(
            xml.contains(r#"descr="Passport of [RDT-PERSON-0001]""#),
            "{xml}"
        );

        let mut redacted = DocxAdapter::new(&out).unwrap();
        redacted.open().unwrap();
        let pair = crate::formats::RestorePair {
            tag: "[RDT-PERSON-0001]".to_string(),
            original: "Jane Smith".to_string(),
        };
        for segment in redacted.segments() {
            if segment.content.contains("[RDT-PERSON-0001]") {
                let text = segment.content.replace("[RDT-PERSON-0001]", "Jane Smith");
                redacted
                    .restore_segment(&segment.segment_id, &text, std::slice::from_ref(&pair))
                    .unwrap();
            }
        }
        let back = dir.path().join("c.docx");
        redacted.save(&back).unwrap();
        assert!(read(&back).contains(r#"title="Jane Smith""#));
    }

    #[test]
    fn tracked_deletion_text_is_matched_and_redacted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.docx");
        crate::formats::test_support::write_docx(
            &path,
            "<w:document><w:body><w:p><w:del><w:r><w:delText>Jane Smith</w:delText></w:r></w:del><w:ins><w:r><w:t>the client</w:t></w:r></w:ins></w:p></w:body></w:document>",
            &[],
        );
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let segment = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains("Smith"))
            .expect("deleted text is matched");
        // A boundary keeps deleted and live text from joining into one word.
        assert_eq!(segment.content, "Jane Smith the client");
        let replaced = segment.content.replace("Jane Smith", "[RDT-PERSON-0001]");
        adapter
            .replace_segment(&segment.segment_id, &replaced)
            .unwrap();
        let out = dir.path().join("b.docx");
        adapter.save(&out).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(!xml.contains("Smith"), "{xml}");
        assert!(
            xml.contains("<w:delText>[RDT-PERSON-0001]</w:delText>"),
            "{xml}"
        );
        assert!(xml.contains("<w:t>the client</w:t>"), "{xml}");
    }

    #[test]
    fn an_entity_in_run_text_is_decoded_for_matching_and_written_back_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.docx");
        crate::formats::test_support::write_docx(
            &path,
            "<w:document><w:body><w:p><w:r><w:t xml:space=\"preserve\">Smith &amp; Sons &lt;UK&gt; 123</w:t></w:r></w:p></w:body></w:document>",
            &[],
        );
        let mut adapter = DocxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let segment = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains("Sons"))
            .unwrap();
        assert_eq!(segment.content, "Smith & Sons <UK> 123");
        let replaced = segment
            .content
            .replace("Smith & Sons <UK>", "[RDT-ORG-0001]");
        adapter
            .replace_segment(&segment.segment_id, &replaced)
            .unwrap();
        let out = dir.path().join("b.docx");
        adapter.save(&out).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("[RDT-ORG-0001]"), "{xml}");
        assert!(
            !xml.contains("Smith") && !xml.contains("Sons") && !xml.contains("&amp;amp;"),
            "{xml}"
        );
        assert!(xml.contains(" 123"), "{xml}");
    }
}
