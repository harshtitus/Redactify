//! PDF support for rehydration (TRD section 37.5).
//!
//! The lopdf adapter in `pdf.rs` edits a content stream in place, which works
//! for a PDF Redactify wrote itself but not for one an external tool has
//! regenerated: those use embedded subset fonts, text split across runs and
//! object layouts lopdf cannot interpret. PDFium reads all of them, so this
//! adapter uses it for the returned document only. Redaction and exact
//! restoration still use `PdfAdapter`.
//!
//! What it does to a returned document:
//!
//! 1. `open` reads the text of every page, so reconciliation can find tags.
//! 2. `restore_segment` records which occurrence of which tag becomes which
//!    original value (the restoration plan, in document order).
//! 3. `save` rewrites each text object that holds an approved tag. An object
//!    whose font is not embedded is edited in place. An object in an embedded
//!    (subset) font cannot draw letters the subset lacks, so it is replaced by
//!    a new object at the same position and size in an installed font. An
//!    occurrence that cannot be located is left as a tag and reported, never
//!    guessed at: the restoration's own verification then fails closed.
//!
//! The PDFium library is loaded at run time from `pdfium/` (see
//! `pdfium/SOURCE.md`). If it cannot be found, opening a PDF for rehydration
//! fails with an explicit error and nothing is written.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pdfium_render::prelude::*;

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter, RestorePair, UnsupportedContent};
use crate::models::{BoundingBox, DocumentLocation};

/// Operator override for the library's folder, mirroring `REDACTIFY_OCR_MODELS`.
const LIBRARY_ENV: &str = "REDACTIFY_PDFIUM";

/// The folders searched, in order: the override, the build-time `src-tauri/pdfium`
/// (what `cargo test` sees) and `pdfium/` beside the running executable (where
/// the bundler puts a resource, so what the installed application uses).
fn library_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os(LIBRARY_ENV).filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    // The installed copy first, and a release build never loads from the
    // build machine's source tree, which another local user may be able to
    // write to (F20).
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir.join("pdfium"));
    }
    if cfg!(debug_assertions) {
        dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pdfium"));
    }
    dirs
}

/// The process-wide library. Loading is cheap but binding twice is not allowed,
/// and a failure is cached so a missing library is reported once, not retried
/// for every call.
pub fn library() -> Result<&'static Pdfium> {
    static LIBRARY: OnceLock<Option<Pdfium>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            library_dirs().into_iter().find_map(|dir| {
                let path = Pdfium::pdfium_platform_library_name_at_path(&dir);
                Pdfium::bind_to_library(path).ok().map(Pdfium::new)
            })
        })
        .as_ref()
        .ok_or(RedactifyError::UnsupportedFileType)
}

/// One planned replacement on a page: the `index`-th occurrence (0-based, in
/// reading order) of `tag` on the page becomes `original`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PageEdit {
    tag: String,
    original: String,
    index: usize,
}

/// Reads and writes a returned PDF through PDFium, for rehydration (TRD 37.5).
pub struct PdfRehydrationAdapter {
    path: PathBuf,
    /// Text of each page, 1-based page number first. Empty pages are kept so
    /// that numbering matches the document.
    pages: Vec<(u32, String)>,
    /// Edits per page number.
    edits: Vec<(u32, Vec<PageEdit>)>,
    /// How many planned occurrences could not be placed during `save`.
    unplaced: std::cell::Cell<usize>,
}

impl PdfRehydrationAdapter {
    /// An adapter for the PDF at `path`. Nothing is read until `open`.
    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            pages: Vec::new(),
            edits: Vec::new(),
            unplaced: std::cell::Cell::new(0),
        })
    }

    /// Occurrences of `tag` in `text`, as byte offsets.
    fn occurrences(text: &str, tag: &str) -> Vec<usize> {
        if tag.is_empty() {
            return Vec::new();
        }
        text.match_indices(tag).map(|(at, _)| at).collect()
    }

    /// Turn the restoration plan for one page into per-tag occurrence indexes.
    ///
    /// The plan is `(tag, original)` pairs in document order, and the user may
    /// have kept some occurrences as tags, so the k-th pair is not always the
    /// k-th occurrence. `content` is the page as it is, `restored` the page as
    /// it should become; walking both together tells which occurrences were
    /// replaced.
    fn plan_edits(content: &str, restored: &str, pairs: &[RestorePair]) -> Vec<PageEdit> {
        let mut edits = Vec::new();
        // `c` walks `content`, `r` walks `restored`; they advance together.
        let (mut c, mut r) = (0usize, 0usize);
        for pair in pairs {
            let found = Self::occurrences(content, &pair.tag)
                .into_iter()
                .enumerate()
                .find(|&(_, start)| {
                    start >= c && {
                        let gap = start - c;
                        content.get(c..start) == restored.get(r..r + gap)
                            && restored
                                .get(r + gap..)
                                .is_some_and(|rest| rest.starts_with(&pair.original))
                    }
                });
            if let Some((index, start)) = found {
                r += (start - c) + pair.original.len();
                c = start + pair.tag.len();
                edits.push(PageEdit {
                    tag: pair.tag.clone(),
                    original: pair.original.clone(),
                    index,
                });
            }
        }
        edits
    }
}

impl DocumentAdapter for PdfRehydrationAdapter {
    fn format_name(&self) -> &'static str {
        "pdf"
    }

    fn page_count(&self) -> Option<u32> {
        Some(self.pages.len() as u32)
    }

    fn open(&mut self) -> Result<()> {
        let library = library()?;
        let document = library
            .load_pdf_from_file(&self.path, None)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        self.pages.clear();
        for (index, page) in document.pages().iter().enumerate() {
            let text = page.text().map(|text| text.all()).unwrap_or_default();
            self.pages.push((index as u32 + 1, text));
        }
        if self.pages.is_empty() {
            return Err(RedactifyError::CorruptedDocument);
        }
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        self.pages
            .iter()
            .filter(|(_, text)| !text.trim().is_empty())
            .map(|(number, text)| ContentSegment {
                segment_id: format!("page{number}"),
                content: text.clone(),
                location: DocumentLocation::Pdf {
                    page: *number,
                    bounds: BoundingBox {
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                    },
                },
                segment_type: "pdf_text".to_string(),
            })
            .collect()
    }

    fn replace_segment(&mut self, _segment_id: &str, _new_content: &str) -> Result<()> {
        // Redaction of a PDF uses `PdfAdapter`; this adapter only restores.
        Err(RedactifyError::UnsupportedFileType)
    }

    fn restore_segment(
        &mut self,
        segment_id: &str,
        restored_text: &str,
        pairs: &[RestorePair],
    ) -> Result<()> {
        let Some(number) = segment_id
            .strip_prefix("page")
            .and_then(|n| n.parse::<u32>().ok())
        else {
            return Ok(());
        };
        let Some((_, content)) = self.pages.iter().find(|(n, _)| *n == number) else {
            return Ok(());
        };
        let edits = Self::plan_edits(content, restored_text, pairs);
        self.unplaced
            .set(self.unplaced.get() + pairs.len().saturating_sub(edits.len()));
        self.edits.push((number, edits));
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        Ok(())
    }

    fn save(&self, destination: &Path) -> Result<()> {
        let library = library()?;
        let mut document = library
            .load_pdf_from_file(&self.path, None)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        for (number, edits) in &self.edits {
            if edits.is_empty() {
                continue;
            }
            let pages = document.pages();
            let Ok(mut page) = pages.get((*number - 1) as i32) else {
                continue;
            };
            let placed = apply_edits(&mut document, &mut page, edits)?;
            self.unplaced
                .set(self.unplaced.get() + edits.len().saturating_sub(placed));
        }
        document
            .save_to_file(destination)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        strip_active_content(destination)
    }

    fn unsupported_content(&self) -> Vec<UnsupportedContent> {
        let blank = self
            .pages
            .iter()
            .filter(|(_, text)| text.trim().is_empty())
            .count();
        if blank == 0 {
            return Vec::new();
        }
        vec![UnsupportedContent::new(
            blank,
            format!(
                "{blank} page(s) have no text PDFium can read (scanned images or drawn outlines), \
                 so any tag on them cannot be found or restored."
            ),
        )]
    }
}

/// C58: the returned PDF is untrusted, and the restored file carries the
/// originals, so nothing in it may run on open or send data: document
/// scripts, open and additional actions, and script, launch and submit
/// actions are removed. Plain links stay.
fn strip_active_content(path: &Path) -> Result<()> {
    use lopdf::Object;
    let mut document =
        lopdf::Document::load(path).map_err(|_| RedactifyError::CorruptedDocument)?;
    const ACTIVE: [&[u8]; 4] = [b"JavaScript", b"Launch", b"SubmitForm", b"ImportData"];
    for object in document.objects.values_mut() {
        let dictionary = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        dictionary.remove(b"OpenAction");
        dictionary.remove(b"AA");
        dictionary.remove(b"XFA");
        if let Ok(Object::Dictionary(names)) = dictionary.get_mut(b"Names") {
            names.remove(b"JavaScript");
        }
        if matches!(dictionary.get(b"S"), Ok(Object::Name(n)) if ACTIVE.contains(&n.as_slice())) {
            dictionary.remove(b"JS");
            dictionary.remove(b"F");
            dictionary.set("S", Object::Name(b"GoTo".to_vec()));
        }
    }
    document.prune_objects();
    document.save(path).map_err(|_| RedactifyError::IoError)?;
    Ok(())
}

/// One text object that holds approved tags, with the text it should have.
struct ObjectChange {
    index: usize,
    new_text: String,
}

/// The text objects that need changing, and how many planned edits they cover.
///
/// Occurrences are counted per tag across the page's text objects in drawing
/// order, which is the order the page text was read in, so the k-th occurrence
/// counted here is the k-th the plan names. An edit whose occurrence is not
/// inside a single text object (a tag split across two objects, or drawn in a
/// nested form) is not found and stays a tag.
fn plan_object_changes(page: &PdfPage<'_>, edits: &[PageEdit]) -> (Vec<ObjectChange>, usize) {
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut changes = Vec::new();
    let mut placed = 0usize;
    let objects = page.objects();
    for index in 0..objects.len() {
        let Ok(object) = objects.get(index) else {
            continue;
        };
        let Some(text_object) = object.as_text_object() else {
            continue;
        };
        let text = text_object.text();
        // Every approved tag in this object, left to right.
        let mut hits: Vec<(usize, &PageEdit)> = Vec::new();
        for tag in edits
            .iter()
            .map(|edit| edit.tag.as_str())
            .collect::<std::collections::BTreeSet<_>>()
        {
            for (start, _) in text.match_indices(tag) {
                let counter = seen.entry(tag).or_default();
                let occurrence = *counter;
                *counter += 1;
                if let Some(edit) = edits.iter().find(|e| e.tag == tag && e.index == occurrence) {
                    hits.push((start, edit));
                }
            }
        }
        if hits.is_empty() {
            continue;
        }
        hits.sort_by_key(|(start, _)| *start);
        let mut new_text = String::new();
        let mut at = 0usize;
        for (start, edit) in &hits {
            new_text.push_str(&text[at..*start]);
            new_text.push_str(&edit.original);
            at = start + edit.tag.len();
        }
        new_text.push_str(&text[at..]);
        placed += hits.len();
        changes.push(ObjectChange { index, new_text });
    }
    (changes, placed)
}

/// An installed font close to `family`, as TrueType bytes, or `None`.
fn system_font_bytes(family: &str, bold: bool, italic: bool) -> Option<Vec<u8>> {
    use font_kit::family_name::FamilyName;
    use font_kit::properties::{Properties, Style, Weight};
    use font_kit::source::SystemSource;
    let base = family.rsplit('+').next().unwrap_or(family);
    let name = base
        .split(['-', ',', ' '])
        .next()
        .unwrap_or(base)
        .trim_end_matches("MT")
        .trim_end_matches("PS");
    let mut properties = Properties::new();
    if bold {
        properties.weight = Weight::BOLD;
    }
    if italic {
        properties.style = Style::Italic;
    }
    let handle = SystemSource::new()
        .select_best_match(
            &[FamilyName::Title(name.to_string()), FamilyName::SansSerif],
            &properties,
        )
        .ok()?;
    let font = handle.load().ok()?;
    font.copy_font_data().map(|data| data.as_ref().clone())
}

/// Rewrite the text objects that hold approved tags. Returns how many planned
/// edits were placed.
fn apply_edits<'a>(
    document: &mut PdfDocument<'a>,
    page: &mut PdfPage<'a>,
    edits: &[PageEdit],
) -> Result<usize> {
    let (changes, placed) = plan_object_changes(page, edits);
    // Fonts loaded for replacements, keyed by (family, bold, italic, wide), so a
    // page with many tags embeds each font once.
    let mut fallback: std::collections::HashMap<(String, bool, bool, bool), PdfFontToken> =
        std::collections::HashMap::new();

    for change in changes {
        let Ok(mut object) = page.objects_mut().get(change.index) else {
            continue;
        };
        let Some(text_object) = object.as_text_object_mut() else {
            continue;
        };

        // A font that is not embedded is resolved by name at draw time, so
        // `set_text` can write any letter. An embedded subset holds only the
        // glyphs the original text used, so the replacement goes into a new
        // object in an installed font.
        let embedded = text_object.font().is_embedded().unwrap_or(true);
        if !embedded && text_object.set_text(&change.new_text).is_ok() {
            continue;
        }

        let family = text_object.font().family();
        let bold = matches!(
            text_object.font().weight(),
            Ok(PdfFontWeight::Weight600
                | PdfFontWeight::Weight700Bold
                | PdfFontWeight::Weight800
                | PdfFontWeight::Weight900)
        );
        let italic = text_object.font().is_italic();
        let size = text_object.unscaled_font_size();
        let matrix = text_object.matrix().ok();
        let color = text_object.fill_color().ok();
        let wide = !change.new_text.chars().all(|c| (c as u32) <= 0xFF);
        let key = (family.clone(), bold, italic, wide);
        let token = match fallback.get(&key) {
            Some(token) => *token,
            None => {
                let token = match system_font_bytes(&family, bold, italic).and_then(|bytes| {
                    document
                        .fonts_mut()
                        .load_true_type_from_bytes(&bytes, wide)
                        .ok()
                }) {
                    Some(token) => token,
                    None => document.fonts_mut().helvetica(),
                };
                fallback.insert(key, token);
                token
            }
        };
        // The new object takes the old one's place in the drawing order, so the
        // page's reading order (and every later object's index) is unchanged.
        let mut replacement = PdfPageTextObject::new(document, &change.new_text, token, size)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        if let Some(matrix) = matrix {
            let _ = replacement.apply_matrix(matrix);
        }
        if let Some(color) = color {
            let _ = replacement.set_fill_color(color);
        }
        page.objects_mut()
            .insert_object_at_index(change.index, PdfPageObject::Text(replacement))
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        page.objects_mut()
            .remove_object(object)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
    }
    page.regenerate_content()
        .map_err(|_| RedactifyError::CorruptedDocument)?;
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F20: the PDFium beside the executable is tried before the build tree.
    #[test]
    fn the_installed_library_is_tried_before_the_build_tree() {
        let dirs = library_dirs();
        let exe = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("pdfium");
        let build = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pdfium");
        let at = |dir: &PathBuf| dirs.iter().position(|d| d == dir);
        assert!(at(&exe) < at(&build) || at(&build).is_none(), "{dirs:?}");
    }

    /// C58: script the AI tool planted must not reach the restored file.
    #[test]
    fn active_content_is_stripped_from_the_restored_file() {
        use lopdf::{dictionary, Document, Object};
        let mut doc = Document::with_version("1.7");
        let js = doc.add_object(
            dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("app.alert(1)") },
        );
        let names = doc.add_object(
            dictionary! { "Names" => vec![Object::string_literal("a"), Object::Reference(js)] },
        );
        let link = doc
            .add_object(dictionary! { "S" => "URI", "URI" => Object::string_literal("https://x") });
        let catalog = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "OpenAction" => Object::Reference(js),
            "AA" => dictionary! { "WC" => Object::Reference(js) },
            "Names" => dictionary! { "JavaScript" => Object::Reference(names) },
            "Link" => Object::Reference(link),
        });
        doc.trailer.set("Root", Object::Reference(catalog));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("r.pdf");
        doc.save(&path).unwrap();
        strip_active_content(&path).unwrap();
        let saved = std::fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&saved);
        assert!(!text.contains("app.alert"), "script survived");
        assert!(!text.contains("/OpenAction"), "OpenAction survived");
        let reloaded = Document::load(&path).unwrap();
        let has_uri = reloaded
            .objects
            .values()
            .any(|o| matches!(o, Object::Dictionary(d) if d.get(b"URI").is_ok()));
        assert!(has_uri, "a plain link must be kept");
    }

    fn pair(tag: &str, original: &str) -> RestorePair {
        RestorePair {
            tag: tag.to_string(),
            original: original.to_string(),
        }
    }

    #[test]
    fn every_pair_is_aligned_to_its_occurrence() {
        let content = "A [T1] b [T2] c [T1]";
        let restored = "A one b two c one";
        let edits = PdfRehydrationAdapter::plan_edits(
            content,
            restored,
            &[
                pair("[T1]", "one"),
                pair("[T2]", "two"),
                pair("[T1]", "one"),
            ],
        );
        let indexes: Vec<(&str, usize)> = edits.iter().map(|e| (e.tag.as_str(), e.index)).collect();
        assert_eq!(indexes, vec![("[T1]", 0), ("[T2]", 0), ("[T1]", 1)]);
    }

    #[test]
    fn a_kept_occurrence_is_skipped_not_mistaken_for_a_replaced_one() {
        // The user kept the FIRST [T1] as a tag; only the second is restored.
        let content = "A [T1] b [T1] c";
        let restored = "A [T1] b one c";
        let edits = PdfRehydrationAdapter::plan_edits(content, restored, &[pair("[T1]", "one")]);
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].index, 1);
    }

    #[test]
    fn a_pair_with_no_matching_occurrence_is_not_planned() {
        let edits = PdfRehydrationAdapter::plan_edits("nothing", "nothing", &[pair("[T1]", "one")]);
        assert!(edits.is_empty());
    }
}
