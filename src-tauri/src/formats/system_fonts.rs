//! System-font tag rendering (TRD sections 27.1 and 58).
//!
//! A replacement tag is drawn in the page's own font wherever that font can
//! draw it. When it cannot — an embedded subset carries only the glyphs the
//! original document used, and a tag's brackets and digits are usually not
//! among them — the previous behaviour fell back to one of the standard-14
//! fonts, whose look-alike quality is poor: a Cambria document got Helvetica
//! tags, visibly different from the text around them.
//!
//! This module closes most of that gap with the fonts the operating system
//! already has. `font-kit` enumerates the installed fonts and supplies the
//! PostScript name, glyph coverage, advance widths and vertical metrics;
//! nothing is embedded and nothing is downloaded. The reader already resolves
//! `/BaseFont` against the installed fonts, so a font that exists here
//! renders in the reader too.
//!
//! The standard-14 fallback remains as the last resort, and the substitution
//! warning names what was used so the report stays honest.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use font_kit::loaders::default::Font as SystemLoader;
use font_kit::source::SystemSource;

/// The printable-ASCII range the width table covers, codes 32..=126 — the
/// same range the standard-14 tables use, and every character a tag can
/// contain (`[REDACTED-<LABEL>-<NNNN>]` is ASCII by construction).
/// The first ASCII code the width table covers (space).
pub const TABLE_FIRST: u32 = 32;
/// The last ASCII code the width table covers (tilde).
pub const TABLE_LAST: u32 = 126;

/// A system font that can draw a tag, reduced to the plain data a tag write
/// needs.
///
/// The DirectWrite loader behind `font-kit` is not `Send`/`Sync`, so the
/// loader cannot be kept in a process-wide table: everything the writer
/// needs — the PostScript name, the ASCII advance-width table in 1/1000 em,
/// and the vertical box — is extracted once at enumeration time.
#[derive(Debug, Clone)]
pub struct SystemFont {
    /// The `/BaseFont` name to write into the page's `/Font` dictionary.
    pub base_font: String,
    /// Advance width of each character from `TABLE_FIRST` to `TABLE_LAST`,
    /// in 1/1000 em. A zero entry means the font has no glyph for that code.
    widths: Vec<f32>,
    /// The font's ascent, in 1/1000 em.
    ascent: f32,
    /// The font's descent, as a positive magnitude in 1/1000 em.
    descent: f32,
    /// The height of a capital letter, in 1/1000 em.
    cap_height: f32,
    /// The box around every glyph, `[left, bottom, right, top]`, in 1/1000 em.
    bounding_box: [f32; 4],
}

impl SystemFont {
    /// The width of `text`, in 1/1000 em.
    ///
    /// `None` when any character has no glyph in this font: the caller must
    /// then try the next candidate or fall back to the standard-14 fonts.
    /// A character with no glyph would render as `notdef` boxes.
    pub fn text_width(&self, text: &str) -> Option<f32> {
        let mut total = 0.0f32;
        for character in text.chars() {
            let code = character as u32;
            if !(TABLE_FIRST..=TABLE_LAST).contains(&code) {
                return None;
            }
            let width = *self.widths.get((code - TABLE_FIRST) as usize)?;
            if width <= 0.0 {
                return None;
            }
            total += width;
        }
        Some(total)
    }

    /// The ascent, in 1/1000 em.
    pub fn ascent(&self) -> f32 {
        self.ascent
    }

    /// The descent, as a positive magnitude in 1/1000 em.
    pub fn descent(&self) -> f32 {
        self.descent
    }

    /// The height of a capital letter, in 1/1000 em.
    pub fn cap_height(&self) -> f32 {
        self.cap_height
    }

    /// The box around every glyph, `[left, bottom, right, top]`, in 1/1000 em.
    pub fn bounding_box(&self) -> [f32; 4] {
        self.bounding_box
    }

    /// Whether every character a tag can hold has the same width.
    pub fn is_fixed_pitch(&self) -> bool {
        self.widths.windows(2).all(|pair| pair[0] == pair[1])
    }

    /// The ASCII width table in 1/1000 em, for a metrics map entry.
    pub fn widths_for_metrics(&self) -> Vec<f32> {
        self.widths.clone()
    }
}

/// The system fonts, loaded once. An empty map means the system could not be
/// read and the caller falls back to the standard-14 fonts.
fn system_fonts() -> &'static BTreeMap<String, SystemFont> {
    static FONTS: OnceLock<BTreeMap<String, SystemFont>> = OnceLock::new();
    FONTS.get_or_init(load_system_fonts)
}

/// Read every installed font once.
///
/// Each family is queried for its regular, bold, italic and bold-italic face,
/// so a bold request can still find a bold face rather than falling back.
/// A face whose file cannot be parsed is skipped rather than failing the
/// whole enumeration: one damaged font must not disable the fallback.
fn load_system_fonts() -> BTreeMap<String, SystemFont> {
    let mut fonts = BTreeMap::new();

    let source = SystemSource::new();
    let families = match source.all_families() {
        Ok(families) => families,
        Err(_) => return fonts,
    };

    for family in families {
        for properties in face_variants() {
            let handle = match source.select_best_match(
                &[font_kit::family_name::FamilyName::Title(family.clone())],
                &properties,
            ) {
                Ok(handle) => handle,
                Err(_) => continue,
            };
            let font = match handle.load() {
                Ok(font) => font,
                Err(_) => continue,
            };
            record_font(font, &mut fonts);
        }
    }
    fonts
}

/// The face variants a family is enumerated with, so bold and italic faces
/// are recorded as well as the regular one.
fn face_variants() -> [font_kit::properties::Properties; 4] {
    use font_kit::properties::{Properties, Style, Weight};
    let mut regular = Properties::new();
    regular.style = Style::Normal;
    let mut bold = Properties::new();
    bold.style = Style::Normal;
    bold.weight = Weight::BOLD;
    let mut italic = Properties::new();
    italic.style = Style::Italic;
    let mut bold_italic = Properties::new();
    bold_italic.style = Style::Italic;
    bold_italic.weight = Weight::BOLD;
    [regular, bold, italic, bold_italic]
}

/// Record one loaded font, reduced to plain data, under its PostScript name.
fn record_font(font: SystemLoader, fonts: &mut BTreeMap<String, SystemFont>) {
    let Some(base_font) = font.postscript_name() else {
        return;
    };
    if fonts.contains_key(&base_font) {
        return;
    }
    let metrics = font.metrics();
    if metrics.units_per_em == 0 {
        return;
    }
    let scale = 1000.0 / metrics.units_per_em as f32;

    // The advance widths of the printable-ASCII range, in 1/1000 em. A glyph
    // the font does not carry advances as 0 (DirectWrite reports the notdef
    // advance, which is 0 for the fonts Windows ships), and `text_width`
    // refuses such a font rather than writing a tag of boxes.
    let mut widths = Vec::with_capacity((TABLE_LAST - TABLE_FIRST + 1) as usize);
    for code in TABLE_FIRST..=TABLE_LAST {
        let character = char::from_u32(code).unwrap_or('\u{FFFD}');
        let width = match font.glyph_for_char(character) {
            Some(glyph) => font
                .advance(glyph)
                .map(|vector| vector.x() * scale)
                .unwrap_or(0.0),
            None => 0.0,
        };
        widths.push(width);
    }

    fonts.insert(
        base_font.clone(),
        SystemFont {
            base_font,
            widths,
            ascent: metrics.ascent * scale,
            descent: (metrics.descent * scale).abs(),
            cap_height: metrics.cap_height * scale,
            bounding_box: [
                metrics.bounding_box.min_x() * scale,
                metrics.bounding_box.min_y() * scale,
                metrics.bounding_box.max_x() * scale,
                metrics.bounding_box.max_y() * scale,
            ],
        },
    );
}

/// The closest installed system font to a document font's `/BaseFont` name.
///
/// Matching is on name parts: every word of the requested name (lower-cased,
/// with subset prefixes and the common `MT`/`PS` suffixes stripped) must
/// appear in the candidate's name, and the requested style (bold/italic) must
/// agree. This is deliberately conservative — an approximate match would put
/// a serif tag in a sans-serif line.
///
/// `None` when no installed font matches closely enough; the caller falls
/// back to the standard-14 fonts.
pub fn closest_system_font(base_font: &str) -> Option<&'static SystemFont> {
    let fonts = system_fonts();
    if fonts.is_empty() {
        return None;
    }

    // Strip the subset prefix (`ABCDEE+Cambria` -> `Cambria`) and split the
    // common packed suffixes, so `TimesNewRomanPS-BoldMT` matches
    // `TimesNewRoman-Bold`.
    let without_subset = base_font.rsplit('+').next().unwrap_or(base_font);
    let spaced = without_subset
        .replace("MT", " ")
        .replace("PS-", " ")
        .replace("PS", " ");
    let words: Vec<String> = spaced
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if words.is_empty() {
        return None;
    }
    let wants_bold = words.iter().any(|word| word == "bold" || word == "black");
    let wants_italic = words
        .iter()
        .any(|word| word == "italic" || word == "oblique");

    let mut best: Option<(&SystemFont, usize)> = None;
    for font in fonts.values() {
        // The candidate is normalised the same way as the request: the packed
        // `MT` suffix is split off first. Without it, `TimesNewRomanPS-BoldMT`
        // yields the single word `boldmt`, which matches neither the style
        // test's `bold` nor any request word, and the real installed bold
        // font is passed over for the standard-14 fallback.
        let candidate = font.base_font.to_ascii_lowercase().replace("mt", " ");
        let candidate_words: Vec<String> = candidate
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();

        // Style must agree first: a bold request matched with a regular font
        // is worse than the standard-14 bold fallback.
        let candidate_bold = candidate_words.iter().any(|word| word == "bold");
        let candidate_italic = candidate_words.iter().any(|word| word == "italic");
        if wants_bold != candidate_bold || wants_italic != candidate_italic {
            continue;
        }

        // Every word of the request must be present in the candidate, matched
        // by prefix so `times` matches `timesnewromanps` (DirectWrite packs
        // the words together in its PostScript names).
        let candidate_packed = candidate.replace(['-', ' '], "");
        let matches = words
            .iter()
            .all(|word| candidate_packed.contains(word.as_str()));
        if !matches {
            continue;
        }

        // The fewer EXTRA words the candidate carries, the closer the match
        // (`Cambria` beats `CambriaMath` for a `Cambria` request).
        let score = candidate_words.len();
        if best.map_or(true, |(_, best_score)| score < best_score) {
            best = Some((font, score));
        }
    }
    best.map(|(font, _)| font)
}

/// Whether the system-font path found any fonts at all, for the warning text.
pub fn system_fonts_available() -> bool {
    !system_fonts().is_empty()
}

/// The loaded table, keyed by PostScript name, for name lookups.
pub fn table() -> &'static BTreeMap<String, SystemFont> {
    system_fonts()
}

/// A unique, name-safe PDF resource name for a system font.
///
/// Each installed font a page's tags are drawn in needs its own entry in the
/// page's `/Font` dictionary, so the name cannot be shared between fonts. It
/// is derived from the font's own name (readable in a PDF inspector) with a
/// checksum so distinct names cannot collide after sanitising.
pub fn resource_name(base_font: &str) -> String {
    let sanitized: String = base_font
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .take(24)
        .collect();
    // A cheap, stable checksum keeps `My-Font` and `MyFont` apart.
    let hash: u32 = base_font.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    format!("Rdx{sanitized}{hash:04X}")
}
