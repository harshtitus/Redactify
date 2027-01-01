//! PPTX adapter (TRD section 32).
//!
//! Supports slide text, text shapes, tables, speaker notes, hidden slides and
//! document properties. PowerPoint splits text across XML elements, so each
//! `<a:t>` run is treated as a unit and the logical text of a text frame is
//! reconstructed before matching.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter, UnsupportedContent};
use crate::models::DocumentLocation;

/// The element names a PPTX run is written with.
pub(crate) const PPTX_SYNTAX: super::RunSyntax = super::RunSyntax {
    run: "a:r",
    props: "a:rPr",
    text: "a:t",
    paragraph: "a:p",
    paragraph_props: "a:pPr",
    alt_text: None,
};

/// The `a:ext` uri a fitted PPTX run records its original size under.
///
/// DrawingML's `a:ext` is the official extension point: a consumer that does not
/// know this uri ignores the extension rather than refusing the presentation, so
/// a fitted slide still opens in PowerPoint. The uri is GUID-shaped because the
/// schema's `a:ext/@uri` is typed as one.
const PPTX_FIT_URI: &str = "{6F3A1C2E-9B47-4D51-A0C6-1E5B7F2D8A34}";

/// The namespace of the child element that carries the original size.
const PPTX_FIT_NAMESPACE: &str = "urn:redactify:ooxml:fit";

/// How a PPTX run records its font size.
///
/// `a:rPr/@sz` is the size in HUNDREDTHS of a point, where DOCX's `w:sz` is in
/// half-points. `a:rPr` has no companion size element, so the original size is
/// recorded in an `a:extLst`/`a:ext` extension ([`PPTX_FIT_URI`]) that restore
/// removes again. A run whose properties already carry a record is skipped.
///
/// A run that declares no size of its own is DRAWN at the size its paragraph's
/// default run properties declare, or else at the presentation's default text
/// style, or else at [`PptxRunFit::ASSUMED_HUNDREDTHS`]. The fit then only ADDS
/// a size for the tag, and the record says so, because restore has to take that
/// attribute away again instead of putting a size back.
pub(crate) struct PptxRunFit {
    /// The `a:defRPr/@sz` of the presentation's `p:defaultTextStyle`, in
    /// hundredths of a point, read once when the presentation is opened. `None`
    /// when the part declares none, which is why the chain does not end here.
    default_hundredths: Option<u32>,
}

impl PptxRunFit {
    /// The 18 pt PowerPoint draws text at when nothing declares a size.
    ///
    /// A last resort, not a guess about the presentation: a tag written for an
    /// assumed 18 pt is still far narrower than the unfitted tag it replaces,
    /// so the text frame does not overflow either way, and the run's own
    /// properties are untouched -- only the tag's own run is sized.
    const ASSUMED_HUNDREDTHS: u32 = 1800;

    /// The fitter for a presentation whose default text size is
    /// `default_hundredths`.
    pub(crate) fn new(default_hundredths: Option<u32>) -> Self {
        Self { default_hundredths }
    }
}

impl super::RunFit for PptxRunFit {
    fn drawn_half_points(&self, props: Option<&str>, paragraph_props: Option<&str>) -> Option<u32> {
        // The run's own size, then the paragraph's default run properties, then
        // the presentation's default text style, then the assumed one. The
        // chain is total so that a tag is fitted wherever a run holds one.
        let hundredths = props
            .and_then(|props| attribute_value(props, "a:rPr", "sz"))
            .and_then(|value| value.parse().ok())
            .or_else(|| paragraph_props.and_then(paragraph_default_hundredths))
            .or(self.default_hundredths)
            .unwrap_or(Self::ASSUMED_HUNDREDTHS);
        Some((hundredths / 50).max(1))
    }

    fn fit_props(
        &self,
        props: &str,
        half_points: u32,
        original_half_points: u32,
        split: super::Split,
    ) -> Option<String> {
        if props.contains(PPTX_FIT_NAMESPACE) {
            return None;
        }
        let hundredths = (half_points * 50).to_string();
        let declared = FitRecord {
            empty: false,
            own_size: true,
            created: false,
            split,
        };
        if props.is_empty() {
            // The run declares no properties at all, so the fit writes the
            // whole element for the tag's own run; `unfit_props` removes it
            // again, and the record names the fragments the split wrote beside
            // it, because the element holds nothing of the source run's for a
            // restore to recognise them by.
            let record = fit_record(
                original_half_points * 50,
                &FitRecord {
                    own_size: false,
                    created: true,
                    ..declared
                },
            );
            return Some(format!(
                "<a:rPr sz=\"{hundredths}\"><a:extLst>{record}</a:extLst></a:rPr>"
            ));
        }
        let (fitted, own_size) = match set_attribute(props, "sz", &hundredths) {
            Some(fitted) => (fitted, true),
            // The run's properties declare no size of their own: the fit adds
            // one, and the record says so, because restore has to take the
            // attribute away again rather than put a size back.
            None => (add_attribute(props, "sz", &hundredths)?, false),
        };
        // `a:extLst` is the last element of the properties sequence, so the
        // record goes after everything the run already carries. A list the run
        // already has keeps its own extensions and gains this one.
        if let Some(close) = fitted.find("</a:extLst>") {
            let record = fit_record(
                original_half_points * 50,
                &FitRecord {
                    own_size,
                    ..declared
                },
            );
            let mut out = String::from(&fitted[..close]);
            out.push_str(&record);
            out.push_str(&fitted[close..]);
            return Some(out);
        }
        let gt = super::tag_end(&fitted, 0)?;
        if fitted[..gt].trim_end().ends_with('/') {
            // The properties element is empty, so it has to grow children to
            // carry the extension. The record says so, because restore has to
            // put the empty element back in exactly the form it was found in.
            let slash = fitted[..gt].rfind('/')?;
            let record = fit_record(
                original_half_points * 50,
                &FitRecord {
                    empty: true,
                    own_size,
                    ..declared
                },
            );
            let mut out = String::from(&fitted[..slash]);
            out.push('>');
            out.push_str(&format!("<a:extLst>{record}</a:extLst>"));
            out.push_str("</a:rPr>");
            out.push_str(&fitted[gt + 1..]);
            return Some(out);
        }
        let record = fit_record(
            original_half_points * 50,
            &FitRecord {
                own_size,
                ..declared
            },
        );
        let at = fitted.rfind("</a:rPr>")?;
        let mut out = String::from(&fitted[..at]);
        out.push_str(&format!("<a:extLst>{record}</a:extLst>"));
        out.push_str(&fitted[at..]);
        Some(out)
    }

    fn unfit_props(&self, props: &str) -> Option<super::RestoredProps> {
        let record = fitted_record_in(props)?;
        let original: u32 = attribute_value(&record, "rdx:fit", "sz")?.parse().ok()?;
        if attribute_value(&record, "rdx:fit", "created").is_some() {
            // The fit wrote the whole element for a run that declared no
            // properties, so it goes -- and only the fragments it names may be
            // merged back, because every run without properties has the same
            // head.
            return Some(super::RestoredProps {
                props: None,
                split: marked_split(&record),
            });
        }
        // A fit over an EMPTY properties element grew that element children, so
        // restore has to shrink it back to the self-closing form it had.
        let was_empty = attribute_value(&record, "rdx:fit", "empty").is_some();
        // A record without `own` is a fit over a run that declared no size: the
        // attribute goes rather than being put back.
        let own_size = attribute_value(&record, "rdx:fit", "own").is_none();
        // Remove the whole extension list when the fit created it, so the run's
        // properties come back byte-for-byte; a list the document already had
        // keeps its own extensions.
        let list = format!("<a:extLst>{record}</a:extLst>");
        let without = match props.find(&list) {
            Some(at) => {
                let mut out = String::from(&props[..at]);
                out.push_str(&props[at + list.len()..]);
                out
            }
            None => {
                let at = props.find(&record)?;
                let mut out = String::from(&props[..at]);
                out.push_str(&props[at + record.len()..]);
                out
            }
        };
        let restored = if own_size {
            set_attribute(&without, "sz", &original.to_string())?
        } else {
            remove_attribute(&without, "sz")?
        };
        // The run's own properties are what identify its fragments.
        let split = super::Split {
            prefix: true,
            suffix: true,
        };
        if !was_empty {
            return Some(super::RestoredProps {
                props: Some(restored),
                split,
            });
        }
        let body = restored.strip_suffix("</a:rPr>")?;
        let mut out = String::from(body.strip_suffix('>')?);
        out.push_str("/>");
        Some(super::RestoredProps {
            props: Some(out),
            split,
        })
    }
}

/// What a fit record has to state about the change it made.
#[derive(Clone, Copy)]
struct FitRecord {
    /// The source element was self-closing and had to grow children to carry
    /// the extension.
    empty: bool,
    /// The source properties declared a `sz` of their own, so restore puts the
    /// original back; `false` means the fit added one and restore removes it.
    own_size: bool,
    /// The fit created the whole element, for a run that declared none.
    created: bool,
    /// The fragments the split wrote beside the tag's run.
    split: super::Split,
}

/// The `a:ext` a fitted run records its fit in.
fn fit_record(original_hundredths: u32, record: &FitRecord) -> String {
    let mut attributes = format!("sz=\"{original_hundredths}\"");
    if record.empty {
        attributes.push_str(" empty=\"1\"");
    }
    if !record.own_size {
        attributes.push_str(" own=\"0\"");
    }
    if record.created {
        attributes.push_str(" created=\"1\"");
    }
    if record.split.prefix {
        attributes.push_str(" prefix=\"1\"");
    }
    if record.split.suffix {
        attributes.push_str(" suffix=\"1\"");
    }
    format!(
        "<a:ext uri=\"{PPTX_FIT_URI}\"><rdx:fit xmlns:rdx=\"{PPTX_FIT_NAMESPACE}\" \
         {attributes}/></a:ext>"
    )
}

/// The fragments a record names, when the fit created the properties element.
fn marked_split(record: &str) -> super::Split {
    super::Split {
        prefix: attribute_value(record, "rdx:fit", "prefix").is_some(),
        suffix: attribute_value(record, "rdx:fit", "suffix").is_some(),
    }
}

/// The `a:defRPr/@sz` a paragraph's properties declare, in hundredths of a
/// point: the size the runs in the paragraph are drawn at when they declare
/// none of their own.
fn paragraph_default_hundredths(paragraph_props: &str) -> Option<u32> {
    attribute_value(paragraph_props, "a:defRPr", "sz")?
        .parse()
        .ok()
}

/// The `a:defRPr/@sz` a presentation's `p:defaultTextStyle` declares, in
/// hundredths of a point: the size every run that declares none of its own and
/// inherits none from its paragraph is drawn at.
fn presentation_default_hundredths(presentation: &str) -> Option<u32> {
    let (start, end) = element_span(presentation, "p:defaultTextStyle")?;
    attribute_value(&presentation[start..end], "a:defRPr", "sz")?
        .parse()
        .ok()
}

/// The Redactify `a:ext` in `props`, if it carries one.
fn fitted_record_in(props: &str) -> Option<String> {
    let start = props.find(&format!("<a:ext uri=\"{PPTX_FIT_URI}\""))?;
    let gt = super::tag_end(props, start)?;
    let end = props[gt..].find("</a:ext>")? + gt + "</a:ext>".len();
    Some(props[start..end].to_string())
}

/// The span of the first `<name .../>` or `<name ...>...</name>` element in
/// `text`, matched by exact name.
fn element_span(text: &str, name: &str) -> Option<(usize, usize)> {
    let open = format!("<{name}");
    let start = text.find(&open)?;
    let after = text[start + open.len()..].chars().next();
    let exact = matches!(
        after,
        Some(character) if character == '>' || character == '/' || character.is_whitespace()
    );
    if !exact {
        return None;
    }
    let gt = super::tag_end(text, start)?;
    if text[start..gt].trim_end().ends_with('/') {
        return Some((start, gt + 1));
    }
    let close = format!("</{name}>");
    let end = text[gt..].find(&close)? + gt + close.len();
    Some((start, end))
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

/// `props` with `attribute` set to `value` on its own open tag.
fn set_attribute(props: &str, attribute: &str, value: &str) -> Option<String> {
    let gt = super::tag_end(props, 0)?;
    let open = format!("{attribute}=\"");
    let at = props[..gt].find(&open)? + open.len();
    let close = props[at..].find('"')? + at;
    let mut out = String::from(&props[..at]);
    out.push_str(value);
    out.push_str(&props[close..]);
    Some(out)
}

/// `props` with `attribute` ADDED to its own open tag, which a run whose
/// properties declare no such attribute needs.
fn add_attribute(props: &str, attribute: &str, value: &str) -> Option<String> {
    let gt = super::tag_end(props, 0)?;
    let at = if props[..gt].trim_end().ends_with('/') {
        props[..gt].rfind('/')?
    } else {
        gt
    };
    let mut out = String::from(&props[..at]);
    out.push_str(&format!(" {attribute}=\"{value}\""));
    out.push_str(&props[at..]);
    Some(out)
}

/// `props` with `attribute` removed from its own open tag, the attribute's own
/// leading space going with it.
fn remove_attribute(props: &str, attribute: &str) -> Option<String> {
    let gt = super::tag_end(props, 0)?;
    let open = format!("{attribute}=\"");
    let at = props[..gt].find(&open)?;
    let close = props[at + open.len()..].find('"')? + at + open.len() + 1;
    let start = if props[..at].ends_with(' ') {
        at - 1
    } else {
        at
    };
    let mut out = String::from(&props[..start]);
    out.push_str(&props[close..]);
    Some(out)
}

/// Adapter for `.pptx` files.
pub struct PptxAdapter {
    path: PathBuf,
    parts: HashMap<String, String>,
    segments: Vec<ContentSegment>,
    locations: HashSet<String>,
    /// Archive members that are neither XML nor relationships: media and
    /// OLE objects no text extraction reaches.
    binary_parts: Vec<String>,
    /// The presentation's default text size (`p:defaultTextStyle`'s first
    /// `a:defRPr/@sz`), in hundredths of a point, read once when the
    /// presentation is opened: the size a run that declares none of its own and
    /// inherits none from its paragraph is drawn at.
    default_text_hundredths: Option<u32>,
}

impl PptxAdapter {
    /// Write `text` as the value of the alt-text attribute that `segment_id`
    /// (`<member>@alt<n>`) names. False when the id names no alt text (C18).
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
            .ok_or(RedactifyError::InvalidDocument)?;
        let rebuilt = super::docx::rewrite_alt_text(xml, index, text)?;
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

    /// Build an adapter for `path`.
    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            parts: HashMap::new(),
            segments: Vec::new(),
            locations: HashSet::new(),
            binary_parts: Vec::new(),
            default_text_hundredths: None,
        })
    }

    /// The fitter for this presentation, carrying the default it read.
    fn run_fit(&self) -> PptxRunFit {
        PptxRunFit::new(self.default_text_hundredths)
    }

    /// The runs of a part and the reconstructed text they form.
    ///
    /// The shared helper matches the element name exactly, so `<a:tbl>`,
    /// `<a:tr>` and `<a:tc>` are not mistaken for runs, and it inserts a
    /// separator at every paragraph, line, text-box or table-cell boundary.
    fn layout(xml: &str) -> super::RunLayout {
        super::extract_run_layout(xml, PPTX_SYNTAX)
    }

    /// The logical text of a part: every run body concatenated, with a separator
    /// where a paragraph, line, text-box or table-cell boundary sits between two runs.
    fn logical_text(xml: &str) -> String {
        Self::layout(xml).text
    }
}

impl DocumentAdapter for PptxAdapter {
    fn format_name(&self) -> &'static str {
        "pptx"
    }

    fn open(&mut self) -> Result<()> {
        let file = std::fs::File::open(&self.path)?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|_| RedactifyError::CorruptedDocument)?;

        // A member-count flood is refused before any member is opened.
        super::check_archive(&mut archive)?;

        if archive.by_name("[Content_Types].xml").is_err()
            || archive.by_name("ppt/presentation.xml").is_err()
        {
            return Err(RedactifyError::CorruptedDocument);
        }

        // Record the members no text extraction reaches, so the adapter can
        // report them as uninspected instead of staying silent about them.
        self.binary_parts = super::zip_non_text_members(&self.path);

        // The presentation's default text size, read once: a run that declares
        // no size of its own and inherits none from its paragraph is drawn at
        // this one. A presentation that declares none leaves the chain to its
        // assumed default.
        if let Ok(mut entry) = archive.by_name("ppt/presentation.xml") {
            let bytes = super::read_member_bounded(&mut entry)?;
            let presentation =
                String::from_utf8(bytes).map_err(|_| RedactifyError::CorruptedDocument)?;
            self.default_text_hundredths = presentation_default_hundredths(&presentation);
        }

        let names: Vec<String> = (0..archive.len())
            .filter_map(|index| {
                archive
                    .by_index(index)
                    .ok()
                    .and_then(|entry| entry.name().ok().map(|name| name.to_string()))
            })
            .filter(|name| {
                name.starts_with("ppt/slides/slide")
                    || name.starts_with("ppt/notesSlides/notesSlide")
                    || name.starts_with("ppt/comments")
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

            let text = Self::logical_text(&buffer);
            let alts = super::docx::alt_text_ranges(&buffer);
            if text.is_empty() && alts.is_empty() {
                continue;
            }

            let slide = name
                .rsplit_once("slide")
                .and_then(|(_, value)| value.trim_end_matches(".xml").parse().ok())
                .unwrap_or(1usize);

            if !text.is_empty() {
                self.segments.push(ContentSegment {
                    segment_id: name.clone(),
                    content: text,
                    location: DocumentLocation::PowerPoint { slide, shape: 0 },
                    segment_type: "pptx_text_frame".to_string(),
                });
                self.locations.insert(name.clone());
            }
            // C18: a shape's alt text and title are segments of their own.
            for (index, range) in alts.into_iter().enumerate() {
                let content = super::unescape_xml_text(&buffer[range]);
                if content.trim().is_empty() {
                    continue;
                }
                self.segments.push(ContentSegment {
                    segment_id: format!("{name}@alt{index}"),
                    content,
                    location: DocumentLocation::PowerPoint { slide, shape: 0 },
                    segment_type: "pptx_alt_text".to_string(),
                });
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

    /// Replace a part's text, deriving the changed region from the two texts.
    ///
    /// This is the fallback for a caller that supplies no per-value offsets.
    /// It never collapses the part into one run: only the characters that
    /// actually changed are rewritten, so every other run keeps its text.
    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        if self.write_alt_text(segment_id, new_content)? {
            return Ok(());
        }
        if !self.locations.contains(segment_id) {
            return Err(RedactifyError::InvalidDocument);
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
    /// This overrides the text-only path because a PPTX is edited in place: the
    /// runs are spliced, so a tag lands in the run that held the value and every
    /// other run is left byte-for-byte untouched. The old path wrote the whole
    /// text frame's text into the first run and emptied the rest, and put
    /// escaped markup inside `<a:tbl>` when a table made the extractor read
    /// markup as a run.
    fn replace_segment_tagged(
        &mut self,
        segment_id: &str,
        new_content: &str,
        replacements: &[crate::formats::TaggedReplacement],
    ) -> Result<()> {
        // A call with no tags is the fallback caller's ordinary case.
        if self.write_alt_text(segment_id, new_content)? {
            return Ok(());
        }
        if replacements.is_empty() {
            return self.replace_segment(segment_id, new_content);
        }
        if !self.locations.contains(segment_id) {
            return Err(RedactifyError::InvalidDocument);
        }
        let xml = self
            .parts
            .get(segment_id)
            .ok_or(RedactifyError::InvalidDocument)?
            .clone();
        let layout = Self::layout(&xml);
        if layout.runs.is_empty() {
            return Err(RedactifyError::InvalidDocument);
        }
        let fit = self.run_fit();
        let rebuilt = super::splice_runs(&xml, &layout, replacements, PPTX_SYNTAX, Some(&fit))
            .ok_or(RedactifyError::InvalidDocument)?;
        self.parts.insert(segment_id.to_string(), rebuilt);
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
    /// A PPTX is edited in place, so the value cannot be recovered by diffing
    /// the finished text: the caller supplies the pairs, and each tag is located
    /// in the logical text and spliced back into its run.
    ///
    /// A tag wider than the value it replaced was written in its own, smaller
    /// run, and that run was split out of the value's run. Both are undone
    /// first, so the part comes back byte-for-byte: the fit's size is reverted,
    /// its extension removed, and the runs it split are merged again.
    fn restore_segment(
        &mut self,
        segment_id: &str,
        restored_text: &str,
        pairs: &[crate::formats::RestorePair],
    ) -> Result<()> {
        if self.write_alt_text(segment_id, restored_text)? {
            return Ok(());
        }
        if !self.locations.contains(segment_id) {
            return Err(RedactifyError::InvalidDocument);
        }
        let xml = self
            .parts
            .get(segment_id)
            .ok_or(RedactifyError::InvalidDocument)?
            .clone();
        let tags: Vec<String> = pairs
            .iter()
            .filter(|pair| !pair.tag.is_empty())
            .map(|pair| pair.tag.clone())
            .collect();
        let fit = self.run_fit();
        let xml = super::restore_fitted_runs(&xml, PPTX_SYNTAX, &fit, &tags)
            .ok_or(RedactifyError::InvalidDocument)?;
        let layout = Self::layout(&xml);
        if layout.runs.is_empty() {
            return Err(RedactifyError::InvalidDocument);
        }
        let replacements = super::restore_replacements(&layout.text, pairs)
            .ok_or(RedactifyError::RecoveryHashMismatch)?;
        let rebuilt = super::splice_runs(&xml, &layout, &replacements, PPTX_SYNTAX, None)
            .ok_or(RedactifyError::InvalidDocument)?;
        self.parts.insert(segment_id.to_string(), rebuilt);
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
            // C62: capped like every other member read; a bomb aborts the save.
            let mut contents = super::read_member_bounded(&mut entry)?;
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
        // Only the members that actually exist are uninspected; a presentation
        // with no media and no embedded objects was inspected in full.
        if self.binary_parts.is_empty() {
            return Vec::new();
        }
        // One sentence, one count, and the same closing clause as DOCX:
        // `save` copies every member it does not replace, and a non-text
        // member is never in `parts`, so these reach the output byte-for-byte.
        vec![UnsupportedContent::new(
            self.binary_parts.len(),
            format!(
                "{} package member(s) are not text (media or OLE objects) and were not \
                 inspected: {:?}. They are carried over to the output unchanged, because \
                 redaction cannot scan them; review them yourself before distributing.",
                self.binary_parts.len(),
                self.binary_parts
            ),
        )]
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
    /// Every `ppt/comments` member is read as a content segment, so its text
    /// passes through the same rules as slide text.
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
    /// in a property part or any other XML member is caught here even though
    /// it is no slide run.
    fn raw_container_bytes(&self) -> Result<Vec<Vec<u8>>> {
        super::zip_member_bytes(&self.path)
    }

    fn raw_content_inspectable(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::test_support;
    use crate::formats::TaggedReplacement;
    use std::io::Read;

    /// The run bodies of a part, in document order.
    fn run_texts(xml: &str) -> Vec<String> {
        PptxAdapter::layout(xml)
            .runs
            .into_iter()
            .map(|run| run.text)
            .collect()
    }

    #[test]
    fn sanitising_metadata_blanks_app_and_custom_properties() {
        // C10: only core.xml was blanked; Company, Manager and custom strings survived.
        let app =
            "<Properties><Company>SYNTH Corp</Company><Manager>SYNTH Boss</Manager></Properties>";
        let custom = "<Properties><property name=\"Client\"><vt:lpwstr>SYNTH Client</vt:lpwstr></property></Properties>";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.pptx");
        test_support::write_pptx(
            &path,
            "<p:sld/>",
            &[
                ("docProps/app.xml".to_string(), app.as_bytes().to_vec()),
                (
                    "docProps/custom.xml".to_string(),
                    custom.as_bytes().to_vec(),
                ),
            ],
        );
        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.sanitize_metadata().unwrap();
        let output = dir.path().join("out.pptx");
        adapter.save(&output).unwrap();
        for part in ["docProps/app.xml", "docProps/custom.xml"] {
            let xml = member(&output, part);
            assert!(!xml.contains("SYNTH"), "{part} must be blanked: {xml}");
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

    /// `<a:t` is a prefix of `<a:tbl>`, `<a:tr>` and `<a:tc>`, so a table made
    /// the extractor read markup as run text.
    #[test]
    fn a_table_element_is_not_read_as_run_text() {
        let xml = "<a:tbl><a:tr><a:tc><a:t>SECRET</a:t></a:tc></a:tr></a:tbl>";
        assert_eq!(
            run_texts(xml),
            vec!["SECRET".to_string()],
            "only the exact `<a:t>` element is a run; the table markup is not"
        );
        assert_eq!(PptxAdapter::logical_text(xml), "SECRET");
    }

    /// A paragraph boundary must end a word, so a value cannot fuse with the
    /// first word of the next paragraph.
    #[test]
    fn a_paragraph_boundary_ends_a_word() {
        let slide = concat!(
            "<p:sld><p:cSld><p:spTree>",
            "<a:p><a:r><a:t>proposals</a:t></a:r></a:p>",
            "<a:p><a:r><a:t>Third</a:t></a:r></a:p>",
            "</p:spTree></p:cSld></p:sld>",
        );
        let layout = PptxAdapter::layout(slide);
        assert_eq!(layout.runs.len(), 2);
        assert_eq!(
            layout.text, "proposals Third",
            "a paragraph boundary must separate the words"
        );
    }

    /// Runs inside one paragraph stay adjacent, so a run split mid-word still
    /// matches.
    #[test]
    fn a_run_split_within_a_paragraph_still_matches() {
        let slide = concat!(
            "<p:sld><p:cSld><p:spTree><a:p>",
            "<a:r><a:t>pro</a:t></a:r><a:r><a:t>posal</a:t></a:r>",
            "</a:p></p:spTree></p:cSld></p:sld>",
        );
        assert_eq!(PptxAdapter::logical_text(slide), "proposal");
    }

    /// A replacement must land in the run that holds the value and leave every
    /// other run untouched.
    #[test]
    fn a_tagged_replacement_splices_into_the_run_that_holds_the_value() {
        let slide = concat!(
            "<p:sld><p:cSld><p:spTree>",
            "<a:p><a:r><a:t>Total </a:t></a:r>",
            "<a:r><a:t>proposal</a:t></a:r>",
            "<a:r><a:t> tail</a:t></a:r></a:p>",
            "</p:spTree></p:cSld></p:sld>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.pptx");
        test_support::write_pptx(&path, slide, &[]);

        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "Total proposal tail");

        let start = content.find("proposal").unwrap();
        let end = start + "proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "ppt/slides/slide1.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.pptx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "ppt/slides/slide1.xml");
        assert_eq!(
            run_texts(&xml),
            vec![
                "Total ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
                " tail".to_string(),
            ],
            "the tag replaces the value inside its own run; the other runs keep their text"
        );
    }

    /// A tag wider than the value it replaces is written in its own run at a
    /// smaller size, so a fixed-size text box does not overflow, and the fit is
    /// recorded in an `a:ext` extension so a reversible job can undo it.
    #[test]
    fn a_tag_wider_than_its_value_gets_its_own_smaller_run() {
        let slide = concat!(
            "<p:sld><p:cSld><p:spTree><a:p>",
            "<a:r><a:rPr lang=\"en-AU\" sz=\"3600\"/><a:t>Full Project Proposal</a:t></a:r>",
            "</a:p></p:spTree></p:cSld></p:sld>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.pptx");
        test_support::write_pptx(&path, slide, &[]);

        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "Full Project Proposal");

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "ppt/slides/slide1.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.pptx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "ppt/slides/slide1.xml");

        assert_eq!(
            run_texts(&xml),
            vec![
                "Full Project ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
            ],
            "the tag replaces the value inside its own run; the other runs keep their text"
        );
        assert!(
            xml.contains("<a:rPr lang=\"en-AU\" sz=\"3600\"/>"),
            "the text before the value keeps the source rPr verbatim: {xml}"
        );
        assert!(
            xml.contains("sz=\"1100\""),
            "the tag's run is fitted to 1100 hundredths of a point (11 pt): {xml}"
        );
        assert!(
            xml.contains(&format!("uri=\"{PPTX_FIT_URI}\"")),
            "the fit records the original size in an a:ext: {xml}"
        );
    }

    /// A run that declares no size of its own is fitted from the size its
    /// paragraph's default run properties declare.
    ///
    /// PowerPoint writes the size on the paragraph (`a:pPr/a:defRPr`) and
    /// leaves the runs to inherit it, so a fitter that reads only the run's own
    /// `sz` is a no-op exactly where the tag is widest.
    #[test]
    fn a_run_without_its_own_size_is_fitted_from_its_paragraphs_default() {
        let slide = concat!(
            "<p:sld><p:cSld><p:spTree><a:p>",
            "<a:pPr><a:defRPr sz=\"3600\"/></a:pPr>",
            "<a:r><a:rPr lang=\"en-AU\"/><a:t>Full Project Proposal</a:t></a:r>",
            "</a:p></p:spTree></p:cSld></p:sld>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.pptx");
        test_support::write_pptx(&path, slide, &[]);

        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();
        assert_eq!(content, "Full Project Proposal");

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "ppt/slides/slide1.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.pptx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "ppt/slides/slide1.xml");

        assert!(
            xml.contains("<a:rPr lang=\"en-AU\" sz=\"1100\""),
            "the tag's run must be fitted to 1100 hundredths of a point (11 pt) \
             from the paragraph's 3600, keeping the run's own attributes: {xml}"
        );
        assert!(
            xml.contains("own=\"0\""),
            "the record must say the fit ADDED the size, so restore removes it \
             again: {xml}"
        );
    }

    /// A run that declares no size and inherits none from its paragraph is
    /// drawn at the PRESENTATION default, so that is the size it is fitted
    /// from.
    #[test]
    fn a_run_without_any_other_size_is_fitted_from_the_presentation_default() {
        let presentation = concat!(
            "<p:presentation><p:defaultTextStyle><a:lvl1pPr>",
            "<a:defRPr sz=\"2800\"/></a:lvl1pPr></p:defaultTextStyle></p:presentation>",
        );
        let slide = concat!(
            "<p:sld><p:cSld><p:spTree><a:p>",
            "<a:r><a:rPr lang=\"en-AU\"/><a:t>Full Project Proposal</a:t></a:r>",
            "</a:p></p:spTree></p:cSld></p:sld>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.pptx");
        test_support::write_pptx_with_presentation(&path, presentation, slide, &[]);

        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        assert_eq!(
            adapter.default_text_hundredths,
            Some(2800),
            "the presentation's default text size must be read from the part"
        );
        let content = adapter.segments()[0].content.clone();

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "ppt/slides/slide1.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.pptx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "ppt/slides/slide1.xml");

        assert!(
            xml.contains("<a:rPr lang=\"en-AU\" sz=\"900\""),
            "the tag's run must be fitted to 900 hundredths of a point (9 pt) \
             from the presentation default of 2800, floored at the minimum tag size: {xml}"
        );
    }

    /// A presentation that declares no size anywhere is still fitted, from the
    /// assumed default.
    #[test]
    fn a_run_with_no_size_anywhere_is_fitted_from_the_assumed_default() {
        let slide = concat!(
            "<p:sld><p:cSld><p:spTree><a:p>",
            "<a:r><a:rPr lang=\"en-AU\"/><a:t>Full Project Proposal</a:t></a:r>",
            "</a:p></p:spTree></p:cSld></p:sld>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.pptx");
        // `write_pptx` writes `<p:presentation/>`, which declares no default.
        test_support::write_pptx(&path, slide, &[]);

        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        assert_eq!(
            adapter.default_text_hundredths, None,
            "the fixture must declare no presentation default, or the assumed \
             one is not exercised"
        );
        let content = adapter.segments()[0].content.clone();

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "ppt/slides/slide1.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.pptx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "ppt/slides/slide1.xml");

        assert!(
            xml.contains("<a:rPr lang=\"en-AU\" sz=\"900\""),
            "the tag's run must be fitted from the assumed 18 pt (900 \
             hundredths after the minimum-size floor): {xml}"
        );
    }

    /// A run that declares no `a:rPr` at all still gets a fitted tag: the tag
    /// is written in its own run, and that run carries the properties the tag
    /// needs.
    #[test]
    fn a_run_that_declares_no_properties_gets_a_sized_run_of_its_own() {
        let slide = concat!(
            "<p:sld><p:cSld><p:spTree><a:p>",
            "<a:pPr><a:defRPr sz=\"3600\"/></a:pPr>",
            "<a:r><a:t>Full Project Proposal</a:t></a:r>",
            "</a:p></p:spTree></p:cSld></p:sld>",
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.pptx");
        test_support::write_pptx(&path, slide, &[]);

        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let content = adapter.segments()[0].content.clone();

        let start = content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "ppt/slides/slide1.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.pptx");
        adapter.save(&output).unwrap();
        let xml = member(&output, "ppt/slides/slide1.xml");

        assert_eq!(
            run_texts(&xml),
            vec![
                "Full Project ".to_string(),
                "[REDACTED-NOUN-0001]".to_string(),
            ],
            "the tag replaces the value inside its own run: {xml}"
        );
        assert!(
            xml.contains("<a:rPr sz=\"1100\">"),
            "the tag's own run must carry the fitted size, taken from the \
             paragraph's 3600: {xml}"
        );
        assert!(
            xml.contains("created=\"1\"") && xml.contains("prefix=\"1\""),
            "the record must say the fit wrote the element and name the \
             fragment it split off: {xml}"
        );
        assert!(
            xml.contains("<a:r><a:t>Full Project </a:t></a:r>"),
            "the text before the value must keep the run it came from, with no \
             properties added: {xml}"
        );
    }

    /// A fit over a run that declared no size round-trips: the slide part comes
    /// back to its original bytes, whether the fit added the size to the run's
    /// own properties or wrote the element itself.
    #[test]
    fn an_inherited_size_fit_round_trips_to_the_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.pptx");
        test_support::write_pptx(
            &input,
            concat!(
                "<p:sld><p:cSld><p:spTree>",
                "<a:p><a:pPr><a:defRPr sz=\"3600\"/></a:pPr>",
                "<a:r><a:rPr lang=\"en-AU\"/><a:t>Full Project Proposal</a:t></a:r></a:p>",
                "<a:p><a:pPr><a:defRPr sz=\"3600\"/></a:pPr>",
                "<a:r><a:t>Total proposal</a:t></a:r></a:p>",
                "</p:spTree></p:cSld></p:sld>",
            ),
            &[],
        );

        let mut adapter = PptxAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        let original_member = member(&input, "ppt/slides/slide1.xml");

        let mut content = adapter.segments()[0].content.clone();
        for (value, fitted) in [("Proposal", "1100"), ("proposal", "1050")] {
            let start = content.find(value).unwrap();
            let end = start + value.len();
            let mut replaced = content.clone();
            replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
            adapter
                .replace_segment_tagged(
                    "ppt/slides/slide1.xml",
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
                adapter.parts["ppt/slides/slide1.xml"].contains(&format!("sz=\"{fitted}\"")),
                "{value} must be fitted from the paragraph's 3600 hundredths"
            );
            content = replaced;
        }

        adapter
            .restore_segment(
                "ppt/slides/slide1.xml",
                &content,
                &[
                    crate::formats::RestorePair {
                        tag: "[REDACTED-NOUN-0001]".to_string(),
                        original: "Proposal".to_string(),
                    },
                    crate::formats::RestorePair {
                        tag: "[REDACTED-NOUN-0001]".to_string(),
                        original: "proposal".to_string(),
                    },
                ],
            )
            .unwrap();

        let restored = dir.path().join("restored.pptx");
        adapter.save(&restored).unwrap();
        let restored_member = member(&restored, "ppt/slides/slide1.xml");
        assert_eq!(
            restored_member, original_member,
            "a reversible job must return the part to its original bytes"
        );
    }

    /// A fitted tag round-trips: redact, then `restore_segment` must return the
    /// slide part to its original bytes.
    #[test]
    fn a_fitted_tag_round_trips_to_the_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.pptx");
        test_support::write_pptx(
            &input,
            "<p:sld><p:cSld><p:spTree><a:p><a:r><a:rPr lang=\"en-AU\" sz=\"3600\"/><a:t>Full Project Proposal</a:t></a:r></a:p></p:spTree></p:cSld></p:sld>",
            &[],
        );

        let mut adapter = PptxAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        let original_member = member(&input, "ppt/slides/slide1.xml");

        let source_content = adapter.segments()[0].content.clone();
        let start = source_content.find("Proposal").unwrap();
        let end = start + "Proposal".len();
        let mut replaced = source_content.clone();
        replaced.replace_range(start..end, "[REDACTED-NOUN-0001]");
        adapter
            .replace_segment_tagged(
                "ppt/slides/slide1.xml",
                &replaced,
                &[TaggedReplacement {
                    value: "Proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start,
                    end,
                }],
            )
            .unwrap();

        let output = dir.path().join("out.pptx");
        adapter.save(&output).unwrap();

        adapter
            .restore_segment(
                "ppt/slides/slide1.xml",
                &source_content,
                &[crate::formats::RestorePair {
                    tag: "[REDACTED-NOUN-0001]".to_string(),
                    original: "Proposal".to_string(),
                }],
            )
            .unwrap();

        let restored = dir.path().join("restored.pptx");
        adapter.save(&restored).unwrap();
        let restored_member = member(&restored, "ppt/slides/slide1.xml");
        assert_eq!(
            restored_member, original_member,
            "a reversible job must return the part to its original bytes"
        );
    }
}

#[cfg(test)]
mod ooxml_entities {
    //! TRD 32: slide text is decoded for matching and encoded once on write.
    use super::*;
    use std::io::Read;

    /// C18: a shape's alt text and title are matched, redacted and restored.
    #[test]
    fn shape_alt_text_is_matched_redacted_and_restored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pptx");
        crate::formats::test_support::write_pptx(
            &path,
            r#"<p:sld><p:cSld><p:spTree><p:pic><p:nvPicPr><p:cNvPr id="2" name="p" descr="Photo of Jane Smith"/></p:nvPicPr></p:pic></p:spTree></p:cSld></p:sld>"#,
            &[],
        );
        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let segment = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains("Smith"))
            .expect("alt text is a segment");
        let tagged = segment.content.replace("Jane Smith", "[RDT-PERSON-0001]");
        adapter
            .replace_segment(&segment.segment_id, &tagged)
            .unwrap();
        let out = dir.path().join("b.pptx");
        adapter.save(&out).unwrap();
        let read = |path: &std::path::Path| {
            let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
            let mut xml = String::new();
            archive
                .by_name("ppt/slides/slide1.xml")
                .unwrap()
                .read_to_string(&mut xml)
                .unwrap();
            xml
        };
        assert!(!read(&out).contains("Smith"));
        let mut redacted = PptxAdapter::new(&out).unwrap();
        redacted.open().unwrap();
        let segment = redacted
            .segments()
            .into_iter()
            .find(|s| s.content.contains("[RDT-PERSON-0001]"))
            .unwrap();
        let pair = crate::formats::RestorePair {
            tag: "[RDT-PERSON-0001]".to_string(),
            original: "Jane Smith".to_string(),
        };
        redacted
            .restore_segment(
                &segment.segment_id,
                &segment.content.replace("[RDT-PERSON-0001]", "Jane Smith"),
                &[pair],
            )
            .unwrap();
        let back = dir.path().join("c.pptx");
        redacted.save(&back).unwrap();
        assert!(read(&back).contains(r#"descr="Photo of Jane Smith""#));
    }

    #[test]
    fn an_entity_in_slide_text_is_decoded_for_matching_and_written_back_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pptx");
        let slide = "<p:sld xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Smith &amp; Sons 123</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>";
        crate::formats::test_support::write_pptx(&path, slide, &[]);
        let mut adapter = PptxAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let text = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains("Sons"))
            .unwrap();
        assert_eq!(text.content, "Smith & Sons 123");
        adapter
            .replace_segment(&text.segment_id, "Smith & Sons [RDT-ID-0001]")
            .unwrap();
        let out = dir.path().join("b.pptx");
        adapter.save(&out).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut xml = String::new();
        archive
            .by_name("ppt/slides/slide1.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        // The tag may be written in its own fitted run (tag fit), so the
        // kept text and the tag are checked separately.
        assert!(xml.contains("<a:t>Smith &amp; Sons </a:t>"), "{xml}");
        assert!(xml.contains("<a:t>[RDT-ID-0001]</a:t>"), "{xml}");
        assert!(!xml.contains("123"), "{xml}");
        assert!(!xml.contains("&amp;amp;"), "{xml}");
    }
}
