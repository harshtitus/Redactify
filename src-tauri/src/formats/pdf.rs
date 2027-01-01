//! PDF adapter (TRD section 29).
//!
//! PDF support is security critical. The requirements are explicit that a
//! visual overlay is not redaction, so this adapter rewrites the text rather
//! than covering it:
//!
//! * Every page's content stream is decompressed and its text-showing
//!   operators (`Tj`, `TJ`, `'`, `"`) have their string operands rewritten.
//!   The original glyph codes are gone from the stream; there is nothing left
//!   to extract, copy or search.
//! * A replacement is written INTO the operand the value occupied, so the
//!   extracted text reads the tag exactly where the value was
//!   (`ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦[REDACTED-NOUN-0001] requested fundingÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦`). The tag renders with the
//!   operand's own font and text matrix. Drawing it on top as a separate text
//!   object would be an overlay and would detach the tag from the line it
//!   replaced, so that approach is not used.
//! * Only the matched bytes change. Every other operator, font reference and
//!   text matrix is left exactly as it was, so a page keeps its own fonts and
//!   its layout. Replacing the whole stream with a single text object destroys
//!   Identity-H (CID) fonts, which have no usable encoding once their resource
//!   is gone, and a reader then shows the page as garbage.
//! * A match that spans several operands is resolved by mapping the decoded
//!   text back to the individual operand ranges, so a value split across
//!   operators is still removed in full.
//! * Metadata, XMP, annotations, form values, hidden text and embedded files
//!   are all sanitised.
//! * A page that requires the OCR path (no text layer, an all-invisible text
//!   layer, or a full-page scan, TRD section 34) has its placed images read
//!   by the bundled OCR engine, and a matched word is painted out of the
//!   image pixels, so a value that lives only in the scan is destroyed
//!   rather than merely reported.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use image::{DynamicImage, ImageBuffer, Rgb};
use lopdf::{Document, Object, ObjectId};

use crate::engine::residual::LowConfidenceOcrWord;
use crate::error::{RedactifyError, Result};
use crate::formats::image::OcrWord;
use crate::formats::pdf_filters::name_str;
use crate::formats::system_fonts;
use crate::formats::traits::{ContentSegment, DocumentAdapter, RestorePair, UnsupportedContent};
use crate::models::{BoundingBox, DocumentLocation};

/// The glyph widths of one simple font, in 1/1000 em.
///
/// Read from the font object's `/Widths` array, indexed from `/FirstChar`.
/// A character outside the array uses `/MissingWidth`. A tag is longer than
/// the value it replaced, and the width the tag adds beyond the value is what
/// the reflow uses to move the text that follows it; guessing that width from
/// character counts alone is wrong by tens of points on a real document, so
/// the widths are read where they are available.
#[derive(Debug, Clone)]
struct FontMetrics {
    first_char: u32,
    widths: Vec<f32>,
    missing_width: f32,
    /// The font's `/BaseFont`, used to pick a look-alike fallback.
    base_font: String,
    /// The font's ascent, as a fraction of the em (its `/FontDescriptor`
    /// `/Ascent`, or the top of `/FontBBox`).
    ///
    /// This is what bounds a replacement's height: a tag drawn in a fallback
    /// font must fit inside the vertical box the value's own font would have
    /// occupied, or it spills onto the line above or below.
    ascent: f32,
    /// The font's descent, as a positive fraction of the em.
    descent: f32,
    /// The widths of the characters whose code is not their own Unicode value,
    /// which `widths` cannot be indexed by.
    by_char: BTreeMap<char, f32>,
}

impl FontMetrics {
    /// The width of one character, in 1/1000 em.
    fn char_width(&self, ch: char) -> f32 {
        if let Some(width) = self.by_char.get(&ch) {
            return *width;
        }
        let code = ch as u32;
        if code < self.first_char {
            return self.missing_width;
        }
        let index = (code - self.first_char) as usize;
        self.widths
            .get(index)
            .copied()
            .unwrap_or(self.missing_width)
    }

    /// The width of `text`, in 1/1000 em.
    fn text_width(&self, text: &str) -> f32 {
        text.chars().map(|ch| self.char_width(ch)).sum()
    }

    /// Whether the font has a glyph for every character of `text`.
    ///
    /// An embedded subset lists a zero width (or no width at all) for every
    /// code it does not carry, so a tag written in it renders as blanks or
    /// missing-glyph boxes.
    ///
    /// A code outside the `/Widths` range is only treated as missing for an
    /// embedded subset (`ABCDEF+Name`): a font that is not embedded is drawn
    /// by the reader from a full system font, which has the glyph.
    fn covers(&self, text: &str) -> bool {
        let subset = self.is_subset();
        text.chars().all(|ch| {
            let code = ch as u32;
            match code
                .checked_sub(self.first_char)
                .and_then(|index| self.widths.get(index as usize))
            {
                Some(width) => *width > 0.0,
                None => !subset,
            }
        })
    }

    /// Whether `/BaseFont` carries the six-capital subset tag, e.g. `ABCDEE+Cambria`.
    fn is_subset(&self) -> bool {
        let bytes = self.base_font.as_bytes();
        bytes.len() > 7 && bytes[6] == b'+' && bytes[..6].iter().all(u8::is_ascii_uppercase)
    }
}

/// How one font's string codes read as text (ISO 32000-1, 9.10).
///
/// shortcut: a composite font is read as two-byte codes, which every
/// `Identity` font uses; add the `/Encoding` CMap's code lengths if a file with
/// another predefined CMap has to be read.
#[derive(Debug, Default)]
struct FontCodes {
    /// Whether each code is two bytes (a Type0 font) rather than one.
    composite: bool,
    text: BTreeMap<u32, String>,
    /// The code that draws a piece of text, for writing it back.
    code: BTreeMap<String, u32>,
    /// F37: codes the font names a glyph with no known character; they read
    /// as U+FFFD, not Latin-1.
    unread: std::collections::BTreeSet<u32>,
}

impl FontCodes {
    fn new(document: &Document, font: &lopdf::Dictionary) -> Self {
        let mut codes = Self {
            composite: font.get(b"Subtype").ok().and_then(name_str) == Some("Type0"),
            ..Self::default()
        };
        let limit = crate::formats::MAX_MEMBER_BYTES;
        if let (false, Ok(encoding)) = (codes.composite, font.get(b"Encoding")) {
            // `lopdf` reads only the encoding of a font given nothing else.
            let mut one = lopdf::Dictionary::new();
            one.set("Type", "Font");
            one.set("Encoding", encoding.clone());
            let named = difference_codes(document, encoding);
            if let Ok(encoding) = one.get_font_encoding_with_limit(document, limit as usize) {
                for byte in 0..=u8::MAX {
                    // F37: lopdf drops a glyph name it does not know, so the
                    // code would fall back to the base encoding's letter.
                    let known = matches!(&encoding,
                        lopdf::Encoding::Differences(d) if d.map.contains_key(&byte));
                    if named.contains(&byte) && !known {
                        codes.unread.insert(byte.into());
                        continue;
                    }
                    // A base encoding differs from ASCII only in its quote
                    // marks; a rule is written with the ASCII ones.
                    let renamed = match &encoding {
                        lopdf::Encoding::Differences(d) => d.map.contains_key(&byte),
                        _ => false,
                    };
                    if renamed || !byte.is_ascii() {
                        let text = encoding.bytes_to_string(&[byte]).unwrap_or_default();
                        codes.insert(byte.into(), &text);
                        if renamed && !codes.text.contains_key(&byte.into()) {
                            codes.unread.insert(byte.into());
                        }
                    }
                }
            }
        }
        let map = match font.get(b"ToUnicode") {
            Ok(Object::Reference(id)) => document.get_object(*id).ok(),
            other => other.ok(),
        };
        if let Some(Object::Stream(stream)) = map {
            if let Ok(decoded) = crate::formats::pdf_filters::decode(stream, limit) {
                let highest = if codes.composite { 0xFFFF } else { 0xFF };
                for (code, text) in read_unicode_map(&decoded.bytes, highest) {
                    codes.insert(code, &text);
                    if codes.text.contains_key(&code) {
                        codes.unread.remove(&code);
                    } else if text.contains('\u{FFFD}') {
                        codes.unread.insert(code);
                    }
                }
            }
        }
        for (code, text) in &codes.text {
            codes.code.entry(text.clone()).or_insert(*code);
        }
        codes
    }

    /// Record what `code` draws, spelled the way a rule spells it: a ligature
    /// as its letters, and each hyphen and space look-alike as the plain one.
    fn insert(&mut self, code: u32, text: &str) {
        let mut plain = String::new();
        for ch in text.chars() {
            match ch {
                '\u{AD}' | '\u{2010}' | '\u{2011}' => plain.push('-'),
                '\u{A0}' => plain.push(' '),
                '\u{FB00}' => plain.push_str("ff"),
                '\u{FB01}' => plain.push_str("fi"),
                '\u{FB02}' => plain.push_str("fl"),
                '\u{FB03}' => plain.push_str("ffi"),
                '\u{FB04}' => plain.push_str("ffl"),
                '\0' | '\u{FFFD}' => {}
                _ => plain.push(ch),
            }
        }
        if !plain.is_empty() {
            self.text.insert(code, plain);
        }
    }

    /// Whether `ch` is drawn by the code equal to its own character value.
    fn is_own_code(&self, ch: char) -> bool {
        let code = ch as u32;
        !self.composite && code < 0x100 && !self.text.contains_key(&code)
    }

    /// Whether the font draws `text` from its own character values, so a tag
    /// can be written into the page in this font as it is.
    fn draws(&self, text: &str) -> bool {
        !self.composite
            && text.chars().all(|ch| {
                self.text
                    .get(&(ch as u32))
                    .is_none_or(|drawn| drawn.chars().eq([ch]))
            })
    }

    /// The codes that draw `text`, or `None` when the font lacks part of it.
    fn encode(&self, text: &str) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let (end, code) = if self.is_own_code(first) {
                (first.len_utf8(), first as u32)
            } else {
                // The longest entry: a subset may hold only the ligature.
                rest.char_indices()
                    .map(|(at, ch)| at + ch.len_utf8())
                    .take(3)
                    .filter_map(|end| self.code.get(&rest[..end]).map(|code| (end, *code)))
                    .last()?
            };
            if self.composite {
                bytes.push((code >> 8) as u8);
            }
            bytes.push(code as u8);
            rest = &rest[end..];
        }
        Some(bytes)
    }
}

/// The codes a font's `/Encoding` `/Differences` array gives a glyph name.
fn difference_codes(document: &Document, encoding: &Object) -> std::collections::BTreeSet<u8> {
    let mut codes = std::collections::BTreeSet::new();
    let Ok((_, Object::Dictionary(dictionary))) = document.dereference(encoding) else {
        return codes;
    };
    let Ok(differences) = dictionary.get(b"Differences") else {
        return codes;
    };
    let Ok((_, Object::Array(items))) = document.dereference(differences) else {
        return codes;
    };
    let mut next: Option<i64> = None;
    for item in items {
        match document.dereference(item).map(|(_, object)| object) {
            Ok(Object::Integer(code)) => next = Some(*code),
            Ok(Object::Name(_)) => {
                if let Some(code) = next.filter(|code| (0..=255).contains(code)) {
                    codes.insert(code as u8);
                }
                next = next.map(|code| code + 1);
            }
            _ => {}
        }
    }
    codes
}

/// The entries of a `/ToUnicode` map for codes up to `highest` (ISO 32000-1,
/// 9.10.3).
///
/// Read here and not by `lopdf`, whose parser refuses the whole map over a line
/// break it does not expect, and an unread map is text no rule can see.
fn read_unicode_map(data: &[u8], highest: u32) -> Vec<(u32, String)> {
    let text_of = |units: &[u16]| String::from_utf16_lossy(units);
    let value = |bytes: &[u8]| bytes.iter().fold(0u32, |all, b| (all << 8) | u32::from(*b));
    // F45: one entry per code, the last one read, so repeated ranges cannot
    // grow the map past the number of codes.
    let mut entries: BTreeMap<u32, String> = BTreeMap::new();
    // The strings of the entry being read, how many codes begin one (one in
    // `bfchar`, two in `bfrange`, none outside both), and how many targets of
    // an array were taken.
    let mut pending: Vec<Vec<u8>> = Vec::new();
    let (mut leading, mut in_array, mut taken) = (0usize, false, 0u32);
    let mut index = 0usize;
    while index < data.len() {
        let rest = &data[index..];
        match rest[0] {
            b'%' => {
                index += rest
                    .iter()
                    .take_while(|b| !matches!(b, b'\r' | b'\n'))
                    .count()
            }
            b'<' if rest.get(1) != Some(&b'<') => {
                let Some(end) = string_end(data, index) else {
                    break;
                };
                let bytes = decode_pdf_string(&data[index..end]).0;
                index = end;
                if pending.len() < leading {
                    pending.push(bytes);
                    continue;
                }
                if leading == 0 {
                    continue;
                }
                // A destination is at most 512 bytes (ISO 32000-1, 9.10.3).
                let mut units: Vec<u16> = bytes
                    .chunks(2)
                    .take(256)
                    .map(|pair| value(pair) as u16)
                    .collect();
                let first = value(&pending[0]);
                let last = value(&pending[leading - 1]).min(highest);
                if in_array {
                    if first.saturating_add(taken) <= last {
                        entries.insert(first + taken, text_of(&units));
                    }
                    taken += 1;
                    continue;
                }
                for code in first..=last {
                    entries.insert(code, text_of(&units));
                    if let Some(unit) = units.last_mut() {
                        *unit = unit.wrapping_add(1);
                    }
                }
                pending.clear();
            }
            b'[' => {
                (in_array, taken) = (true, 0);
                index += 1;
            }
            b']' => {
                in_array = false;
                pending.clear();
                index += 1;
            }
            byte if byte.is_ascii_alphabetic() => {
                let word = rest
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric())
                    .count();
                match &rest[..word] {
                    b"beginbfchar" => leading = 1,
                    b"beginbfrange" => leading = 2,
                    b"endbfchar" | b"endbfrange" => leading = 0,
                    _ => {}
                }
                pending.clear();
                index += word;
            }
            _ => index += 1,
        }
    }
    entries.into_iter().collect()
}

/// Each font of a page by its resource name.
type PageFonts = BTreeMap<String, Arc<FontCodes>>;

/// The text-showing operator a run came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShowOperator {
    /// `(...) Tj`
    Single,
    /// `[(...) ...] TJ`
    Array,
    /// `'` or `"`, which also move to the next line.
    NextLine,
}

/// `Helvetica` glyph widths for codes 32..=126, in 1/1000 em (from the standard 14 font metrics).
const HELVETICA_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
/// `Helvetica-Bold` glyph widths for codes 32..=126, in 1/1000 em (from the standard 14 font metrics).
const HELVETICA_BOLD_WIDTHS: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667,
    611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556,
    278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];
/// `Times-Roman` glyph widths for codes 32..=126, in 1/1000 em (from the standard 14 font metrics).
///
/// Also the width model the OOXML adapters fit a tag against
/// (`formats::tag_fit`): one table for both strings of a ratio, so no installed
/// font is consulted.
pub(crate) const TIMES_ROMAN_WIDTHS: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];
/// `Times-Bold` glyph widths for codes 32..=126, in 1/1000 em (from the standard 14 font metrics).
const TIMES_BOLD_WIDTHS: [u16; 95] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 930, 722, 667, 722, 722, 667,
    611, 778, 778, 389, 500, 778, 667, 944, 722, 778, 611, 778, 722, 556, 667, 722, 722, 1000, 722,
    722, 667, 333, 278, 333, 581, 500, 333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556,
    278, 833, 556, 500, 556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520,
];

/// A standard 14 font a tag is written in when the page's own font cannot draw
/// it and no installed system font matches. Every PDF reader provides these,
/// so nothing is embedded.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FallbackFont {
    /// The resource name added to the page's `/Font` dictionary.
    resource: &'static str,
    base_font: &'static str,
    widths: &'static [u16; 95],
    /// The font's ascent, in 1/1000 em, so a tag's top edge can be kept below
    /// the page's top border and inside its line's box.
    ///
    /// These are the values readers actually apply to the standard fonts, which
    /// are much larger than the AFM `/FontBBox` figures (Times-Roman's is
    /// -168..898, but readers draw it with an ascent of 1053). Using the AFM
    /// figures made the height bound far too loose, so a tag overflowed its
    /// line and overlapped the line above it on a real page.
    ascent: u16,
    /// The font's descent (a positive magnitude), in 1/1000 em.
    descent: u16,
}

const FALLBACK_FONTS: [FallbackFont; 4] = [
    FallbackFont {
        resource: "RdxHelv",
        base_font: "Helvetica",
        widths: &HELVETICA_WIDTHS,
        ascent: 1075,
        descent: 299,
    },
    FallbackFont {
        resource: "RdxHelvB",
        base_font: "Helvetica-Bold",
        widths: &HELVETICA_BOLD_WIDTHS,
        ascent: 1075,
        descent: 299,
    },
    FallbackFont {
        resource: "RdxTimes",
        base_font: "Times-Roman",
        widths: &TIMES_ROMAN_WIDTHS,
        ascent: 1053,
        descent: 281,
    },
    FallbackFont {
        resource: "RdxTimesB",
        base_font: "Times-Bold",
        widths: &TIMES_BOLD_WIDTHS,
        ascent: 1044,
        descent: 341,
    },
];

impl FallbackFont {
    /// The closest standard font to `base_font`: serif or sans, bold or not.
    fn closest_to(base_font: &str) -> &'static FallbackFont {
        let name = base_font.to_ascii_lowercase();
        let serif = [
            "times", "cambria", "serif", "georgia", "garamond", "roman", "book", "caladea",
        ]
        .iter()
        .any(|hint| name.contains(hint))
            && !name.contains("sans");
        let bold = name.contains("bold") || name.contains("black") || name.contains("heavy");
        &FALLBACK_FONTS[usize::from(serif) * 2 + usize::from(bold)]
    }

    /// The width of `text` in 1/1000 em, or `None` if a character is outside
    /// printable ASCII and the font cannot be relied on to draw it.
    fn text_width(&self, text: &str) -> Option<f32> {
        text.chars()
            .map(|ch| {
                let code = ch as usize;
                (32..=126)
                    .contains(&code)
                    .then(|| f32::from(self.widths[code - 32]))
            })
            .collect::<Option<Vec<f32>>>()
            .map(|widths| widths.iter().sum())
    }
}

/// A string operand inside a text-showing operator.
#[derive(Debug, Clone)]
struct TextRun {
    /// Offset of the first character inside the quotes.
    operand_start: usize,
    /// Byte span of the whole `( ... )` operand, including its delimiters.
    ///
    /// A covered operand other than the one a tag is written into is removed
    /// whole, delimiters included, so the array is left well formed and no
    /// empty `()` fragment remains where a value used to be.
    operand_span: (usize, usize),
    /// The operand's decoded text.
    text: String,
    /// Byte offset of each character of `text`, relative to `operand_start`.
    ///
    /// `decode_pdf_string` maps one stream byte to one character except for an
    /// escape, which consumes two bytes and produces one character, so a
    /// character index is not always a byte offset. This is what maps a match
    /// back to the exact bytes to rewrite.
    char_bytes: Vec<usize>,
    /// Where each character's bytes end, relative to `operand_start`: past an
    /// escape or a whole glyph code. Characters of one ligature share a code.
    char_ends: Vec<usize>,
    /// How the operand's font reads, when the page names it.
    codes: Option<Arc<FontCodes>>,
    /// Whether the operand is written `<...>` rather than `(...)`.
    hex: bool,
    /// Identifies the text-showing operator this operand belongs to.
    ///
    /// Operands under one `TJ` are fragments of a single line, split only for
    /// kerning, so they join with nothing between them.
    array_id: usize,
    /// Which operator showed the run, so a tag can be split out of it.
    show: ShowOperator,
    /// The text matrix in effect when the run was shown.
    ///
    /// `Tm` sets it absolutely, `Td`/`TD`/`T*` compose it relatively, and a
    /// matrix before any positioning operator is unknown. A replacement tag
    /// renders where the operand's own matrix puts it, and the matrix of every
    /// run on the same line is what a reflow uses to move the text that
    /// follows a longer tag.
    matrix: Option<[f32; 6]>,
    /// The font name (without the slash) in effect when the run was shown.
    font: Option<String>,
    /// The font size in effect when the run was shown.
    ///
    /// Together with the font's glyph widths this is what sizes the width a
    /// tag adds beyond the value it replaced.
    font_size: Option<f32>,
    /// Whether the pen was explicitly positioned before this run was shown.
    ///
    /// A generator splits words across separately positioned fragments (each
    /// its own `BT` block with an absolute `Tm`), so two runs on the same
    /// visual line that were both positioned are parts of the flowing text.
    /// Two runs shown back to back under one `BT` with nothing between them
    /// are separate text objects the pen never moved between, and must not
    /// fuse.
    positioned_before: bool,
    /// The text object (`BT` ... `ET`) this run belongs to.
    ///
    /// The pen advances only within one text object: a run in a later `BT`
    /// block starts at its own matrix, so its position must not be computed by
    /// adding the widths of runs in an earlier block that happens to share the
    /// baseline. A header drawn as several positioned fragments is exactly
    /// that case.
    block: usize,
    /// The kerning adjustment applied after this operand, in points, from the
    /// spacing number that follows it in a `TJ` array.
    ///
    /// A run's position is the previous run's position plus its width PLUS
    /// this. Ignoring it under-states where the text actually sits, which let a
    /// tag grow past the page border on a real document.
    kerning_after: f32,
    /// The text render mode in effect when the run was shown (`Tr`).
    ///
    /// Mode 3 draws nothing: the glyphs are in the stream for extraction only.
    /// A page whose every run is mode 3 has no VISIBLE text layer ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â the
    /// content lives in the pixels ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â and is flagged for the OCR path.
    render_mode: u8,
    /// The clip rectangle in effect when the run was shown, as
    /// `[left, bottom, right, top]`.
    ///
    /// A run drawn outside its clip is invisible -- the renderer cuts it -- so
    /// the room a replacement tag may claim can never exceed the clip's right
    /// edge: a reflow that pushes the following `Tm`s past it makes the text
    /// disappear, which is what clipped the tail of a subtitle on a real
    /// title page. `None` when the stream sets no clip: the page box bounds
    /// the text instead.
    clip: Option<[f32; 4]>,
    /// The graphics CTM in effect when the run was shown (`cm`/`q`/`Q`). Text
    /// position code elsewhere works in text space; manual region removal
    /// (TRD 80) needs the page position, which the CTM carries.
    ctm: [f32; 6],
}

impl TextRun {
    /// The operand bytes that show `count` blanks in the run's own font. A
    /// font with no space shows nothing in hex, where white space is ignored.
    fn blanks(&self, count: usize) -> Vec<u8> {
        let space = match &self.codes {
            Some(codes) => codes.encode(" "),
            None => Some(vec![b' ']),
        };
        let mut out = Vec::new();
        for _ in 0..count {
            match (&space, self.hex) {
                (Some(code), true) => code
                    .iter()
                    .for_each(|b| out.extend_from_slice(format!("{b:02X}").as_bytes())),
                (Some(code), false) => out.extend_from_slice(&escape_pdf_bytes(code)),
                (None, true) => out.extend_from_slice(b"    "),
                (None, false) => out.extend_from_slice(&[0, 0]),
            }
        }
        out
    }

    /// One blank for each glyph drawn by the bytes `from..to` of the body.
    fn blanked(&self, from: usize, to: usize) -> Vec<u8> {
        let mut glyphs: Vec<usize> = self.char_bytes.clone();
        glyphs.dedup();
        self.blanks(glyphs.iter().filter(|at| (from..to).contains(*at)).count())
    }
}

/// An operator that sets where the next line of text starts.
#[derive(Debug, Clone, Copy)]
struct LinePosition {
    kind: PositionKind,
    /// The text matrix once the operator has run.
    values: [f32; 6],
    /// The font size in effect at the operator. A superscript fragment is drawn
    /// at a smaller size and raised above the line's baseline, so the size is
    /// what separates a superscript on the line from a genuinely different
    /// line when a reflow decides what moves.
    font_size: Option<f32>,
    /// Byte span of the `x` operand in the stream. Empty for `T*`, which has
    /// none: it marks where a move would be inserted.
    x_span: (usize, usize),
    /// The text object (`BT` ... `ET`) the operator belongs to.
    block: usize,
    /// The CTM in effect: the same `values` under another one are elsewhere.
    ctm: [f32; 6],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PositionKind {
    /// `Tm`: the position does not depend on what came before.
    Absolute,
    /// `Td`/`TD`: relative to the start of the current line.
    Relative,
    /// `T*`: the next line, at the current line's x.
    NextLine,
}

/// The outcome of writing one tag into the stream.
#[derive(Debug, Clone)]
struct TagWrite {
    /// The `(resource, base-font)` pair the tag was written in, when the
    /// page's font could not draw it. A system font carries the real
    /// installed font's PostScript name; a standard-14 font carries its
    /// classic name. The page must carry the font as a resource either way.
    fallback: Option<(String, String)>,
    /// The page font the value was drawn in, by `/BaseFont`. When `fallback`
    /// is set this is the font that could NOT draw the tag, and the pair is
    /// what the substitution warning reports.
    page_base_font: String,
    /// Every splice the write made, as `(byte offset, byte end, length
    /// change)`, so a re-flow can relocate a `Tm` span that lies after some of
    /// them and before others. A single offset/length pair cannot: the edits
    /// are applied right to left, so a `Tm` between two edits is shifted by
    /// only the edits before it, and using the total would move it too far and
    /// corrupt the stream.
    ///
    /// The end is also what lets a re-flow tell a `Tm` the write consumed:
    /// when a value spans two text objects the edit between them swallows the
    /// following `Tm` whole, and relocating a consumed span writes a line
    /// coordinate into the middle of the rewritten operators -- a real
    /// document gained `173.162TJ` glued into a kerning array that way.
    edits: Vec<(usize, usize, isize)>,
    /// The line the value was drawn on: the y of the line and the x of its
    /// start, from the operand's own `Tm`.
    line_y: f32,
    line_x: f32,
    /// The CTM the value was drawn under.
    ctm: [f32; 6],
    /// The font size the value was drawn at. A superscript on the same line
    /// is drawn smaller and raised, so the line's size is what the line test
    /// in the reflow scales its tolerance from.
    line_font_size: Option<f32>,
    /// Offset of the text-showing operator the tag was written into. A `Tm`
    /// whose operand starts at or before this offset positioned the tag's own
    /// operand or something earlier, and must not be moved by this tag.
    operator_offset: usize,
    /// The width in points the tag adds on the line: its drawn width minus the
    /// value's width. Negative when the tag is narrower than the value, which
    /// closes the gap the shorter tag leaves. The text that follows the tag
    /// moves by this so no glyph sits on top of another.
    delta: f32,
    /// The pieces of the value drawn by later operators, as `(operator offset,
    /// move in points)`: text after such a piece closes the room it left, while
    /// the piece's own operator starts right after the tag.
    pieces: Vec<(usize, f32)>,
    /// Whether the tag was scaled to the value's width, so the line's
    /// typography was adjusted to accommodate the replacement.
    refitted: bool,
}

/// How far one tag moves the text after it on its line. Redaction applies it
/// and restore applies it negated, through the same [`reposition`].
#[derive(Debug, Clone, Copy)]
struct LineShift {
    /// Byte offset of the tag's own text-showing operator in the stream the
    /// positions were read from. One at or before it positioned the tag or
    /// something earlier, so this tag did not move it.
    operator_offset: usize,
    /// The line the value was drawn on: the y of the line and the x of its
    /// start, from the tag run's own matrix.
    line_y: f32,
    line_x: f32,
    /// The CTM the line was drawn under.
    ctm: [f32; 6],
    /// The font size the value was drawn at, which the line test scales its
    /// tolerance from.
    line_font_size: Option<f32>,
    /// The width the tag added: its drawn width minus the value's.
    delta: f32,
}

/// An image XObject placed on the page, as the unit square of the image mapped
/// through the CTM in effect when it was drawn.
#[derive(Debug, Clone)]
struct PlacedImage {
    /// `[left, bottom, right, top]` of the placed image's bounding box, in the
    /// page's user space.
    rect: [f32; 4],
    /// The CTM the image was drawn with: the unit square mapped to the page.
    /// Manual region removal (TRD 80) inverts it to find the pixels a box covers.
    ctm: [f32; 6],
    /// The resource name the page's `Do` operand used, so a placement can be
    /// matched back to its XObject.
    name: String,
}

/// One word the OCR engine read out of a scanned page's placed image.
///
/// `word.bounds` is in the image's own pixel space; `page_bounds` is the same
/// box mapped through the placement into the page's user space, which is what
/// the match report shows.
#[derive(Debug, Clone)]
struct ScannedWord {
    image_object: ObjectId,
    word: OcrWord,
    page_bounds: BoundingBox,
}

/// The decoded pixels of one scanned image, held so a match can be painted
/// out at replace time and the redacted pixels written back at save time.
#[derive(Debug)]
struct ScannedImage {
    image: DynamicImage,
    width: u32,
    height: u32,
    /// A match was painted into the pixels, so the stream must be rewritten.
    dirty: bool,
}

/// Fraction of the page box a placed image must cover for the page to be
/// treated as a scan (TRD section 34).
///
/// A full-page scan covers essentially all of the page; a letterhead logo
/// covers a few per cent. Half splits the two with room on both sides.
const OCR_IMAGE_COVER_FRACTION: f32 = 0.5;

/// Whether a page's content can be redacted as text, or needs the OCR path.
///
/// The decision (TRD section 34) is made from three signals:
///
/// 1. **No text layer.** The page's content stream shows no text at all. (The
///    pre-existing rule; a blank page is included.)
/// 2. **Invisible text layer.** Every character is drawn with render mode 3:
///    the glyphs exist for extraction only, and the visible content is the
///    pixels underneath. Redacting the text layer would leave every value
///    fully legible in the image.
/// 3. **Scanned image.** A placed image covers at least
///    [`OCR_IMAGE_COVER_FRACTION`] of the page box. A searchable scan ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â text
///    layer over the original scan ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â is the case this catches: the text layer
///    can be redacted, but the scan underneath still holds every value.
#[derive(Debug, Clone)]
pub struct OcrAssessment {
    pub page: u32,
    /// Non-whitespace characters the page's text layer yields, visible or not.
    pub text_chars: usize,
    /// Fraction of the page box covered by placed image XObjects.
    pub image_coverage: f32,
    /// The page has a text layer, but every character is drawn invisibly.
    pub invisible_text: bool,
    /// Whether redacting the page requires the OCR/image path.
    pub requires_ocr: bool,
}

/// The bounding box of the unit square mapped through `ctm`.
fn placed_rect(ctm: [f32; 6]) -> [f32; 4] {
    let [a, b, c, d, e, f] = ctm;
    let xs = [e, a + e, c + e, a + c + e];
    let ys = [f, b + f, d + f, b + d + f];
    [
        xs.iter().cloned().fold(f32::INFINITY, f32::min),
        ys.iter().cloned().fold(f32::INFINITY, f32::min),
        xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
        ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
    ]
}

/// Assess one page's need for the OCR path (TRD section 34).
fn assess_page(
    page: u32,
    runs: &[TextRun],
    images: &[PlacedImage],
    page_box: [f32; 4],
) -> OcrAssessment {
    let mut total = 0usize;
    let mut visible = 0usize;
    for run in runs {
        let chars = run.text.chars().filter(|ch| !ch.is_whitespace()).count();
        total += chars;
        if run.render_mode != 3 {
            visible += chars;
        }
    }

    let area = (page_box[2] - page_box[0]) * (page_box[3] - page_box[1]);
    let covered: f32 = images
        .iter()
        .map(|image| {
            let left = image.rect[0].max(page_box[0]);
            let bottom = image.rect[1].max(page_box[1]);
            let right = image.rect[2].min(page_box[2]);
            let top = image.rect[3].min(page_box[3]);
            (right - left).max(0.0) * (top - bottom).max(0.0)
        })
        .sum();
    let coverage = if area > 0.0 {
        (covered / area).min(1.0)
    } else {
        0.0
    };

    let invisible_text = total > 0 && visible == 0;
    let requires_ocr = total == 0 || invisible_text || coverage >= OCR_IMAGE_COVER_FRACTION;
    OcrAssessment {
        page,
        text_chars: total,
        image_coverage: coverage,
        invisible_text,
        requires_ocr,
    }
}

/// The segment id the document's metadata is searched under.
///
/// Metadata is a place a value survives when the body text is clean, so it is
/// exposed as a segment of its own and the engine's rules apply to it exactly
/// as they do to page text (TRD sections 12 and 69).
const METADATA_SEGMENT: &str = "metadata";

/// Adapter for `.pdf` files.
pub struct PdfAdapter {
    document: Document,
    needs_ocr: Vec<u32>,
    /// Pages holding characters whose font gives no way to read them as text.
    unread_text: Vec<u32>,
    /// Pages that draw text through a form that could not be read.
    unread_forms: Vec<u32>,
    /// The per-page OCR assessment, computed at `open()` (TRD section 34).
    ocr_assessments: BTreeMap<u32, OcrAssessment>,
    /// Decompressed content stream of each page, by page number.
    ///
    /// Held so the segments and the rewrite read exactly the same bytes. If the
    /// two disagreed, a value found in the segment could not be located in the
    /// stream.
    page_streams: BTreeMap<u32, Vec<u8>>,
    /// How each page's fonts read as text, by page number.
    page_fonts: BTreeMap<u32, PageFonts>,
    /// Glyph widths of each simple font the page's resources name, by page
    /// number. Computed on first use: the widths are what sizes the width a
    /// tag adds beyond the value it replaced, which the reflow needs.
    font_metrics: BTreeMap<u32, BTreeMap<String, FontMetrics>>,
    /// The document information dictionary's entries, by key.
    ///
    /// Read once at `open()` so the metadata segment, the rewrite and the
    /// verification report all see the same values.
    metadata: Vec<(String, String)>,
    /// The bookmark titles, by the outline object that holds each one.
    ///
    /// Held apart from `metadata` because the two are written back to different
    /// places: `metadata` goes into the `/Info` dictionary, these go into the
    /// outline items they came from. Both are metadata strings for the purposes
    /// of TRD section 29, so both reach the rules and both are scanned by
    /// verification.
    outlines: Vec<(ObjectId, String)>,
    /// Warnings recorded while redacting, for the verification report.
    ///
    /// One `LAYOUT_ADJUSTED` per line whose geometry changed and one
    /// `FONT_SUBSTITUTED` per base font a tag could not be drawn in
    /// (TRD sections 29.1 and 70).
    verification_warnings: Vec<crate::models::VerificationWarning>,
    /// Base fonts whose glyphs could not draw a tag, deduplicated.
    substituted_fonts: std::collections::BTreeMap<String, String>,
    /// Lines whose geometry a replacement changed, deduplicated by page and
    /// line baseline so one line is warned about once, however many tags it
    /// carries.
    adjusted_lines: std::collections::BTreeSet<(u32, i32)>,
    /// The words the OCR engine read out of each scanned page's placed
    /// images, in reading order, by page number (TRD section 34).
    ocr_words: BTreeMap<u32, Vec<ScannedWord>>,
    /// The decoded pixels of every scanned image read at `open()`, keyed by
    /// (page number, image object id). A match is painted here and the
    /// redacted pixels are written back at save time.
    scanned_images: BTreeMap<(u32, ObjectId), ScannedImage>,
    /// Pages whose placed images were all read by the OCR engine. A page in
    /// this set no longer appears in `unsupported_content`.
    ocr_read_pages: std::collections::BTreeSet<u32>,
    /// D-180: OCR every page that places an image, not only scans.
    ocr_all_pages: bool,
    cancel_token: Option<crate::engine::pipeline::CancelToken>,
}

impl PdfAdapter {
    /// D-180: also OCR the images on text pages.
    pub fn with_ocr_all_pages(mut self, on: bool) -> Self {
        self.ocr_all_pages = on;
        self
    }

    /// Whether a page's images go to the OCR engine.
    fn wants_ocr(&self, assessment: &OcrAssessment) -> bool {
        assessment.requires_ocr || (self.ocr_all_pages && assessment.image_coverage > 0.0)
    }

    /// Build an adapter for `path`.
    pub fn new(path: &Path) -> Result<Self> {
        let mut document = Document::load(path).map_err(|_| RedactifyError::CorruptedDocument)?;
        normalise_info(&mut document);
        Ok(Self {
            document,
            needs_ocr: Vec::new(),
            unread_text: Vec::new(),
            unread_forms: Vec::new(),
            ocr_assessments: BTreeMap::new(),
            page_streams: BTreeMap::new(),
            page_fonts: BTreeMap::new(),
            font_metrics: BTreeMap::new(),
            metadata: Vec::new(),
            outlines: Vec::new(),
            verification_warnings: Vec::new(),
            substituted_fonts: std::collections::BTreeMap::new(),
            adjusted_lines: std::collections::BTreeSet::new(),
            ocr_words: BTreeMap::new(),
            scanned_images: BTreeMap::new(),
            ocr_read_pages: std::collections::BTreeSet::new(),
            ocr_all_pages: false,
            cancel_token: None,
        })
    }

    fn page_ids(document: &Document) -> Vec<ObjectId> {
        document.get_pages().into_values().collect()
    }

    /// Page number and page id named by a `page<N>` segment id.
    fn page_target(&self, segment_id: &str) -> Result<(u32, ObjectId)> {
        let page_number: u32 = segment_id
            .strip_prefix("page")
            .and_then(|value| value.parse().ok())
            .ok_or(RedactifyError::InvalidDocument)?;
        let pages = Self::page_ids(&self.document);
        let Some(page_id) = pages.get(page_number as usize - 1).copied() else {
            return Err(RedactifyError::InvalidDocument);
        };
        Ok((page_number, page_id))
    }

    /// The metadata as one searchable string.
    ///
    /// Fields are joined with a newline so a match can never span two of them,
    /// which would name a value that exists in neither.
    fn metadata_text(&self) -> String {
        let mut parts: Vec<&str> = self
            .metadata
            .iter()
            .map(|(_, value)| value.as_str())
            .collect();
        // The bookmark titles are metadata strings too (TRD section 29), so
        // they reach the rules from the same segment as the `/Info` values.
        parts.extend(self.outlines.iter().map(|(_, title)| title.as_str()));
        parts.join("\n")
    }

    /// Replace each entry's value in whichever metadata field holds it.
    ///
    /// Fields are searched in order and each entry consumes one occurrence, so
    /// a value repeated in two fields is redacted in both, and the redaction
    /// follows the same document order the segment presented.
    fn redact_metadata(&mut self, replacements: &[crate::formats::TaggedReplacement]) {
        for entry in replacements {
            let mut placed = false;
            for (_, value) in self.metadata.iter_mut() {
                if let Some(at) = value.find(&entry.value) {
                    value.replace_range(at..at + entry.value.len(), &entry.replacement);
                    placed = true;
                    break;
                }
            }
            if placed {
                continue;
            }
            // A bookmark title is rewritten in its own outline item, not in
            // the information dictionary.
            for (_, title) in self.outlines.iter_mut() {
                if let Some(at) = title.find(&entry.value) {
                    title.replace_range(at..at + entry.value.len(), &entry.replacement);
                    break;
                }
            }
        }
    }

    /// Blank each removed value in whichever metadata field holds it.
    fn blank_metadata(&mut self, removed: &[String]) {
        for target in removed {
            let filler: String = target.chars().map(|_| ' ').collect();
            let mut placed = false;
            for (_, value) in self.metadata.iter_mut() {
                if let Some(at) = value.find(target.as_str()) {
                    value.replace_range(at..at + target.len(), &filler);
                    placed = true;
                    break;
                }
            }
            if placed {
                continue;
            }
            for (_, title) in self.outlines.iter_mut() {
                if let Some(at) = title.find(target.as_str()) {
                    title.replace_range(at..at + target.len(), &filler);
                    break;
                }
            }
        }
    }

    /// Write the (possibly redacted) metadata values back into the document's
    /// information dictionary.
    ///
    /// The rules run over the metadata as a segment and [`PdfAdapter::redact_metadata`]
    /// updates the in-memory entries -- but unless those entries are written
    /// back into the `/Info` object the file is saved with, the original
    /// values are still in the document. That is exactly the leak the
    /// redaction is meant to prevent, so this write-back is what makes the
    /// metadata redaction real rather than cosmetic (TRD sections 12 and 69).
    fn write_metadata(&self, document: &mut Document) -> Result<()> {
        if let Ok(info) = document.trailer.get(b"Info").and_then(Object::as_reference) {
            let dictionary = document
                .get_dictionary_mut(info)
                .map_err(|_| RedactifyError::InvalidDocument)?;
            for (key, value) in &self.metadata {
                dictionary.set(key.as_str(), encode_metadata_string(value));
            }
        }
        // The bookmark titles as they now stand, written back into the outline
        // items they came from. Without this the redaction is cosmetic for a
        // bookmark exactly as it would be for `/Info` (TRD section 29).
        for (id, title) in &self.outlines {
            if let Ok(dictionary) = document.get_dictionary_mut(*id) {
                dictionary.set("Title", encode_metadata_string(title));
            }
        }
        Ok(())
    }

    /// Whether an annotation is a `/Link`.
    ///
    /// A link carries a target, not page text, so removing it would break the
    /// document's navigation without redacting anything. Every other
    /// annotation is removed, because its text cannot be reached by the rules.
    fn annotation_is_link(&self, annot: &Object) -> bool {
        let Some(Object::Dictionary(dictionary)) = self.resolve(annot) else {
            return false;
        };
        matches!(
            dictionary.get(b"Subtype").and_then(Object::as_name),
            Ok(name) if name == b"Link"
        )
    }

    /// Record the geometry and font warnings a page's writes produced.
    ///
    /// A tag is a different width to the value it replaced, so the text that
    /// followed it on the line moved; TRD section 29.1 makes that a warning
    /// rather than a silent change. A tag written in a standard font because
    /// the page's own font could not draw it is a substitution, per
    /// TRD section 70.
    fn record_warnings(&mut self, page_number: u32, writes: &[TagWrite]) {
        for write in writes {
            if write.refitted {
                // Keyed on the page and the line's baseline, so one line is
                // counted once however many tags it carries (TRD section 70).
                self.adjusted_lines
                    .insert((page_number, (write.line_y * 100.0) as i32));
            }
            // Which font drew each substitution, so the warning can say what
            // was used rather than only what failed. A write carries a
            // fallback exactly when the page's font could not draw the tag,
            // so the write itself pairs the page font with the look-alike
            // that was used.
            if let Some((_, used)) = &write.fallback {
                self.substituted_fonts
                    .insert(write.page_base_font.clone(), used.clone());
            }
        }
    }

    /// Rebuild the warning list from what has been recorded so far.
    fn rebuild_warnings(&mut self) {
        let mut warnings = Vec::new();
        if !self.adjusted_lines.is_empty() {
            warnings.push(crate::models::VerificationWarning::new(
                crate::models::verification_warning_code::LAYOUT_ADJUSTED,
                self.adjusted_lines.len(),
                format!(
                    "{} line(s) were re-flowed because a replacement is a different width to the \
                     value it replaced",
                    self.adjusted_lines.len()
                ),
            ));
        }
        if !self.substituted_fonts.is_empty() {
            warnings.push(crate::models::VerificationWarning::new(
                crate::models::verification_warning_code::FONT_SUBSTITUTED,
                self.substituted_fonts.len(),
                // The message names the page font that could not draw the
                // tag AND the font that was used instead, so the report says
                // what the reader will actually see rather than only what
                // failed. A system look-alike is the font the reader itself
                // has installed; nothing needs downloading.
                format!(
                    "{} font(s) could not draw a replacement; each tag was drawn in a look-alike \
                     font instead: {}",
                    self.substituted_fonts.len(),
                    self.substituted_fonts
                        .iter()
                        .map(|(from, used)| format!("{from} -> {used}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
        self.verification_warnings = warnings;
    }

    /// Add the standard fonts a tag was written in to the page's `/Font`
    /// resources, wherever those live: inline, referenced, or inherited from
    /// the page tree.
    fn add_fallback_fonts(&mut self, page_id: ObjectId, fonts: &[(&str, &str)]) -> Result<()> {
        // Each entry is `(resource name, base font)`. A system font is added
        // exactly like a standard-14 one: an unembedded TrueType entry whose
        // `/BaseFont` the reader resolves against the installed fonts. A
        // system entry also carries `/FirstChar`, `/LastChar` and `/Widths`
        // from the installed font's ASCII table, so the tag in it is
        // measurable like any other simple font (a tag's width is what the
        // reflow and the verification's border checks need).
        let entries: Vec<(&str, ObjectId)> = fonts
            .iter()
            .map(|(resource, base_font)| {
                let mut dictionary = lopdf::Dictionary::new();
                dictionary.set("Type", "Font");
                dictionary.set("Subtype", "TrueType");
                dictionary.set("BaseFont", *base_font);
                dictionary.set("Encoding", "WinAnsiEncoding");
                if let Some(system) = system_fonts::table().get(*base_font) {
                    dictionary.set("FirstChar", system_fonts::TABLE_FIRST as i64);
                    dictionary.set("LastChar", system_fonts::TABLE_LAST as i64);
                    dictionary.set(
                        "Widths",
                        Object::Array(
                            system
                                .widths_for_metrics()
                                .into_iter()
                                .map(Object::Real)
                                .collect(),
                        ),
                    );
                    let descriptor = self.document.add_object(font_descriptor(system));
                    dictionary.set("FontDescriptor", Object::Reference(descriptor));
                }
                let id = self.document.add_object(dictionary);
                (*resource, id)
            })
            .collect();

        // The node that holds `/Resources`: the page, or the nearest ancestor
        // that defines it. With none, the page gets its own.
        let mut holder = page_id;
        // C40: a /Parent loop in a malformed file must not hang.
        let mut hops = 0usize;
        loop {
            let node = self
                .document
                .get_dictionary(holder)
                .map_err(|_| RedactifyError::InvalidDocument)?;
            if node.has(b"Resources") {
                break;
            }
            match node.get(b"Parent").and_then(Object::as_reference) {
                Ok(parent) if hops < 64 => {
                    hops += 1;
                    holder = parent;
                }
                _ => {
                    holder = page_id;
                    break;
                }
            }
        }

        let node = self
            .document
            .get_dictionary(holder)
            .map_err(|_| RedactifyError::InvalidDocument)?;
        let resources_ref = node.get(b"Resources").and_then(Object::as_reference).ok();
        let font_ref = match resources_ref {
            Some(id) => self.document.get_dictionary(id).ok(),
            None => node.get(b"Resources").and_then(Object::as_dict).ok(),
        }
        .and_then(|resources| resources.get(b"Font").and_then(Object::as_reference).ok());

        let font_dict: &mut lopdf::Dictionary = if let Some(id) = font_ref {
            self.document
                .get_dictionary_mut(id)
                .map_err(|_| RedactifyError::InvalidDocument)?
        } else {
            let resources: &mut lopdf::Dictionary = match resources_ref {
                Some(id) => self
                    .document
                    .get_dictionary_mut(id)
                    .map_err(|_| RedactifyError::InvalidDocument)?,
                None => {
                    let node = self
                        .document
                        .get_dictionary_mut(holder)
                        .map_err(|_| RedactifyError::InvalidDocument)?;
                    if !node.has(b"Resources") {
                        node.set("Resources", lopdf::Dictionary::new());
                    }
                    node.get_mut(b"Resources")
                        .and_then(Object::as_dict_mut)
                        .map_err(|_| RedactifyError::InvalidDocument)?
                }
            };
            if !resources.has(b"Font") {
                resources.set("Font", lopdf::Dictionary::new());
            }
            resources
                .get_mut(b"Font")
                .and_then(Object::as_dict_mut)
                .map_err(|_| RedactifyError::InvalidDocument)?
        };
        for (name, id) in entries {
            font_dict.set(name, Object::Reference(id));
        }
        Ok(())
    }

    /// Follow one indirect reference to the object it names.
    fn resolve<'a>(&'a self, object: &'a Object) -> Option<&'a Object> {
        match object {
            Object::Reference(id) => self.document.get_object(*id).ok(),
            other => Some(other),
        }
    }

    /// The page's visible box as `[left, bottom, right, top]`.
    ///
    /// `/CropBox` is the region a reader actually shows, so it is preferred
    /// when the page defines one; `/MediaBox` is the fallback, and it is the
    /// format's own default for `/CropBox`. Clamping a label to the media box
    /// while the reader displays the smaller crop box would put the label
    /// outside the visible page even though it is inside the media box.
    ///
    /// Text matrices, the crop box and the media box are all in the page's
    /// unrotated user space, so a `/Rotate` entry does not change the
    /// comparison. Each box is inherited independently from the nearest
    /// ancestor that defines it; with neither, US Letter is assumed.
    fn page_box(&self, page_id: ObjectId) -> [f32; 4] {
        // F7: as PDFium shows it, the crop box clipped to the media box.
        let media = self
            .inherited_box(page_id, b"MediaBox")
            .unwrap_or([0.0, 0.0, 612.0, 792.0]);
        match self.inherited_box(page_id, b"CropBox") {
            Some(crop) => {
                let clipped = [
                    crop[0].max(media[0]),
                    crop[1].max(media[1]),
                    crop[2].min(media[2]),
                    crop[3].min(media[3]),
                ];
                if clipped[0] < clipped[2] && clipped[1] < clipped[3] {
                    clipped
                } else {
                    media
                }
            }
            None => media,
        }
    }

    /// The nearest `key` box in the page's ancestor chain, as four numbers.
    ///
    /// `/CropBox` and `/MediaBox` are each inheritable, and `/CropBox` defaults
    /// to `/MediaBox`. They are resolved separately, so a page that sets only
    /// `/MediaBox` under an ancestor that sets `/CropBox` is still cropped by
    /// the ancestor's box.
    fn inherited_box(&self, page_id: ObjectId, key: &[u8]) -> Option<[f32; 4]> {
        let mut current = page_id;
        // C40: a /Parent loop in a malformed file must not hang.
        let mut hops = 0usize;
        while let Ok(Object::Dictionary(page)) = self.document.get_object(current) {
            // F7: the box and its numbers may be indirect.
            let found = page
                .get(key)
                .and_then(|object| self.document.dereference(object));
            if let Ok((_, Object::Array(box_array))) = found {
                let values: Vec<f32> = box_array
                    .iter()
                    .filter_map(|object| self.document.dereference(object).ok())
                    .filter_map(|(_, object)| match object {
                        Object::Real(value) => Some(*value),
                        Object::Integer(value) => Some(*value as f32),
                        _ => None,
                    })
                    .collect();
                if values.len() == 4 {
                    // F7: a reversed box names the same rectangle.
                    return Some([
                        values[0].min(values[2]),
                        values[1].min(values[3]),
                        values[0].max(values[2]),
                        values[1].max(values[3]),
                    ]);
                }
            }
            match page.get(b"Parent").and_then(Object::as_reference) {
                Ok(parent) if hops < 64 => {
                    hops += 1;
                    current = parent;
                }
                _ => return None,
            }
        }
        None
    }

    /// The fonts the page's resources (inherited included) name. The nearest
    /// definition of a name wins.
    fn font_dictionaries(&self, page_id: ObjectId) -> BTreeMap<String, &lopdf::Dictionary> {
        let mut found = BTreeMap::new();
        let mut current = page_id;
        // Bounded: a malformed page tree can name itself as its own parent.
        for _ in 0..64 {
            let Ok(node) = self.document.get_dictionary(current) else {
                break;
            };
            let fonts = node
                .get(b"Resources")
                .ok()
                .and_then(|o| self.resolve(o))
                .and_then(|o| o.as_dict().ok())
                .and_then(|resources| resources.get(b"Font").ok())
                .and_then(|o| self.resolve(o))
                .and_then(|o| o.as_dict().ok());
            for (name, object) in fonts.into_iter().flat_map(|fonts| fonts.iter()) {
                let Ok(name) = std::str::from_utf8(name) else {
                    continue;
                };
                if let Some(Object::Dictionary(font)) = self.resolve(object) {
                    found.entry(name.to_string()).or_insert(font);
                }
            }
            match node.get(b"Parent").and_then(Object::as_reference) {
                Ok(parent) => current = parent,
                Err(_) => break,
            }
        }
        found
    }

    /// The runs of one page, each read through its own font.
    fn text_runs(&self, page_number: u32, stream: &[u8]) -> Vec<TextRun> {
        let none = PageFonts::new();
        let fonts = self.page_fonts.get(&page_number).unwrap_or(&none);
        scan_content(stream, &BTreeMap::new(), fonts).0
    }

    /// The widths of a composite font's characters and the width of any other
    /// (ISO 32000-1, 9.7.4.3: `/W` and `/DW` of the descendant font).
    fn composite_widths(
        &self,
        font: &lopdf::Dictionary,
        codes: &FontCodes,
    ) -> (BTreeMap<char, f32>, f32) {
        let number = |object: &Object| object.as_float().ok();
        let array = |object: &Object| {
            self.resolve(object)
                .and_then(|o| o.as_array().ok())
                .cloned()
        };
        let descendant = font
            .get(b"DescendantFonts")
            .ok()
            .and_then(array)
            .and_then(|fonts| self.resolve(fonts.first()?)?.as_dict().ok().cloned())
            .unwrap_or_default();
        let default = descendant
            .get(b"DW")
            .ok()
            .and_then(number)
            .unwrap_or(1000.0);
        let mut by_code: BTreeMap<u32, f32> = BTreeMap::new();
        let entries = descendant
            .get(b"W")
            .ok()
            .and_then(array)
            .unwrap_or_default();
        let mut index = 0usize;
        // C78: 65,536 codes is the whole two-byte code space; a /W array
        // that claims more is crafted, and the rest is ignored.
        let mut budget = 0x1_0000usize;
        while let Some(first) = entries.get(index).and_then(number) {
            if budget == 0 {
                break;
            }
            let first = first as u32;
            if let Some(widths) = entries.get(index + 1).and_then(array) {
                let take = widths.len().min(budget);
                budget -= take;
                for (code, width) in (first..).zip(widths.iter().take(take)) {
                    by_code.insert(code, number(width).unwrap_or(default));
                }
                index += 2;
            } else {
                let last = entries.get(index + 1).and_then(number).unwrap_or(0.0) as u32;
                let width = entries.get(index + 2).and_then(number).unwrap_or(default);
                for code in (first..=last.min(0xFFFF)).take(budget) {
                    by_code.insert(code, width);
                    budget -= 1;
                }
                index += 3;
            }
        }
        let width_of = |code: u32| by_code.get(&code).copied().unwrap_or(default);
        (char_widths(codes, width_of), default)
    }

    /// Glyph widths of each font the page's resources name, by name.
    ///
    /// The widths are what sizes the width a tag adds beyond the value it
    /// replaced, which the reflow uses to move the text that follows the tag.
    fn font_metrics_of(&mut self, page_number: u32) -> BTreeMap<String, FontMetrics> {
        if let Some(cached) = self.font_metrics.get(&page_number) {
            return cached.clone();
        }

        let mut metrics: BTreeMap<String, FontMetrics> = BTreeMap::new();

        let pages = Self::page_ids(&self.document);
        let fonts = pages
            .get(page_number as usize - 1)
            .map(|page_id| self.font_dictionaries(*page_id))
            .unwrap_or_default();
        for (font_name, font) in fonts {
            let codes = self
                .page_fonts
                .get(&page_number)
                .and_then(|fonts| fonts.get(&font_name));
            // A simple font indexes `/Widths` from `/FirstChar`. The array sits
            // inline or behind a reference; a fallback font written here
            // carries it inline.
            let mut widths: Vec<f32> = font
                .get(b"Widths")
                .ok()
                .and_then(|o| self.resolve(o))
                .and_then(|o| o.as_array().ok())
                .into_iter()
                .flatten()
                .filter_map(|o| o.as_float().ok())
                .collect();
            let mut first_char =
                font.get(b"FirstChar").and_then(Object::as_i64).unwrap_or(0) as u32;
            let mut missing_width = font
                .get(b"MissingWidth")
                .and_then(Object::as_i64)
                .unwrap_or(500) as f32;
            let by_char = if let Some(codes) = codes.filter(|codes| codes.composite) {
                let (by_char, default) = self.composite_widths(font, codes);
                missing_width = default;
                by_char
            } else {
                if widths.is_empty() {
                    // The standard fonts may leave `/Widths` out (ISO 32000-1,
                    // 9.6.2.2): every reader knows them.
                    let Some(standard) = standard_widths(font) else {
                        continue;
                    };
                    widths = standard;
                    first_char = 32;
                }
                let width_of = |code: u32| {
                    code.checked_sub(first_char)
                        .and_then(|index| widths.get(index as usize).copied())
                        .unwrap_or(missing_width)
                };
                codes
                    .map(|codes| char_widths(codes, width_of))
                    .unwrap_or_default()
            };
            let base_font = font
                .get(b"BaseFont")
                .ok()
                .and_then(name_str)
                .unwrap_or("")
                .to_string();
            // The vertical box the reader will draw this font in: the
            // descriptor's own figures when present, otherwise the font's
            // bounding box, otherwise a conservative serif default.
            let (ascent, descent) = font_vertical_metrics(&self.document, font);
            metrics.insert(
                font_name,
                FontMetrics {
                    first_char,
                    widths,
                    missing_width,
                    base_font,
                    ascent,
                    descent,
                    by_char,
                },
            );
        }

        self.font_metrics.insert(page_number, metrics.clone());
        metrics
    }

    /// The XObject names the page's resources (inherited included) place, with
    /// whether each is an image.
    ///
    /// Only image subtypes count toward the OCR assessment: a form XObject is
    /// drawn content but carries no pixels of its own. The nearest definition
    /// wins, so a page-level `/XObject` overrides an inherited one.
    fn page_image_names(&self, page_id: ObjectId) -> BTreeMap<String, bool> {
        let mut names: BTreeMap<String, bool> = BTreeMap::new();
        let mut current = page_id;
        // C40: a /Parent loop in a malformed file must not hang.
        let mut hops = 0usize;
        while let Ok(Object::Dictionary(node)) = self.document.get_object(current) {
            let resources_obj = node
                .get(b"Resources")
                .ok()
                .and_then(|o| self.resolve(o).cloned())
                .unwrap_or(Object::Null);
            if let Object::Dictionary(resources) = resources_obj {
                let xobjects_obj = resources
                    .get(b"XObject")
                    .ok()
                    .and_then(|o| self.resolve(o).cloned())
                    .unwrap_or(Object::Null);
                if let Object::Dictionary(xobjects) = xobjects_obj {
                    for (name, object) in xobjects.iter() {
                        let Ok(name) = std::str::from_utf8(name) else {
                            continue;
                        };
                        if names.contains_key(name) {
                            continue;
                        }
                        let resolved = self.resolve(object).cloned().unwrap_or(Object::Null);
                        let is_image = match resolved {
                            Object::Stream(stream) => matches!(
                                stream.dict.get(b"Subtype"),
                                Ok(Object::Name(subtype)) if subtype == b"Image"
                            ),
                            _ => false,
                        };
                        names.insert(name.to_string(), is_image);
                    }
                }
            }
            match node.get(b"Parent").and_then(Object::as_reference) {
                Ok(parent) if hops < 64 => {
                    hops += 1;
                    current = parent;
                }
                _ => break,
            }
        }
        names
    }
}

impl PdfAdapter {
    /// Decode and read every placed image of a page that requires the OCR
    /// path (TRD section 34).
    ///
    /// Words stay in the image's pixel space; the segment exposes the box
    /// mapped into the page's user space. An image that cannot be decoded
    /// leaves its page uninspected, which `unsupported_content` keeps
    /// reporting. A cancelled token aborts the open: the job must not
    /// report partial OCR as success.
    fn load_scanned_pages(&mut self) -> Result<()> {
        if self.needs_ocr.is_empty() || !super::ocr::is_available() {
            return Ok(());
        }
        let cancel = self.cancel_token.clone().unwrap_or_default();
        let pages = Self::page_ids(&self.document);
        for page_number in self.needs_ocr.clone() {
            let Some(page_id) = pages.get(page_number as usize - 1).copied() else {
                continue;
            };
            let image_names = self.page_image_names(page_id);
            let Some(content) = self.page_streams.get(&page_number) else {
                continue;
            };
            let (_, images) = collect_content(content, &image_names, &PageFonts::new());
            let mut all_read = true;
            for image in &images {
                let Some((object_id, _)) = self.page_image_object(page_id, &image.name) else {
                    all_read = false;
                    continue;
                };
                let Some(decoded) = self.decode_image_object(object_id) else {
                    all_read = false;
                    continue;
                };
                let width = decoded.width();
                let height = decoded.height();
                let words = crate::formats::ocr::recognise_with_cancel(&decoded, &cancel)?;
                let page_words = self.ocr_words.entry(page_number).or_default();
                for word in words {
                    if word.text.trim().is_empty() {
                        continue;
                    }
                    let page_bounds = map_word_to_page(&word.bounds, image.rect, width, height);
                    page_words.push(ScannedWord {
                        image_object: object_id,
                        word,
                        page_bounds,
                    });
                }
                self.scanned_images.insert(
                    (page_number, object_id),
                    ScannedImage {
                        image: decoded,
                        width,
                        height,
                        dirty: false,
                    },
                );
            }
            // A page with no placed image is a blank page: the engine read
            // everything there was to read. A form XObject or an inline image
            // OCR did not read is not blank (F5).
            if all_read && !draws_unread_images(content, images.len()) {
                self.ocr_read_pages.insert(page_number);
            }
        }
        Ok(())
    }

    /// The object id of one of the page's image XObjects, by resource name.
    ///
    /// Only an indirect reference can be rewritten at save time, so a stream
    /// the dictionary holds directly returns `None` and the page stays
    /// uninspected.
    fn page_image_object(&self, page_id: ObjectId, wanted: &str) -> Option<(ObjectId, ())> {
        let mut current = page_id;
        // C40: a /Parent loop in a malformed file must not hang.
        let mut hops = 0usize;
        while let Ok(Object::Dictionary(node)) = self.document.get_object(current) {
            let resources_obj = node
                .get(b"Resources")
                .ok()
                .and_then(|o| self.resolve(o).cloned())
                .unwrap_or(Object::Null);
            if let Object::Dictionary(resources) = resources_obj {
                let xobjects_obj = resources
                    .get(b"XObject")
                    .ok()
                    .and_then(|o| self.resolve(o).cloned())
                    .unwrap_or(Object::Null);
                if let Object::Dictionary(xobjects) = xobjects_obj {
                    for (name, object) in xobjects.iter() {
                        let Ok(name) = std::str::from_utf8(name) else {
                            continue;
                        };
                        if name != wanted {
                            continue;
                        }
                        if let Object::Reference(id) = object {
                            return Some((*id, ()));
                        }
                        let resolved = self.resolve(object).cloned().unwrap_or(Object::Null);
                        if matches!(resolved, Object::Stream(_)) {
                            // A direct stream has no object id to rewrite.
                            return None;
                        }
                    }
                }
            }
            match node.get(b"Parent").and_then(Object::as_reference) {
                Ok(parent) if hops < 64 => {
                    hops += 1;
                    current = parent;
                }
                _ => return None,
            }
        }
        None
    }

    /// Decode an image XObject's pixels into an RGB image.
    ///
    /// Containers the `image` crate reads (JPEG, PNG) decode directly; a raw
    /// `FlateDecode` stream of 8-bit samples is inflated and read by
    /// colourspace. Anything else returns `None`, which keeps the page
    /// uninspected rather than guessing at the pixels.
    fn decode_image_object(&self, object_id: ObjectId) -> Option<DynamicImage> {
        let Object::Stream(stream) = self.document.get_object(object_id).ok()? else {
            return None;
        };
        let width = dict_integer(&stream.dict, b"Width")? as u32;
        let height = dict_integer(&stream.dict, b"Height")? as u32;
        if width == 0 || height == 0 {
            return None;
        }
        let filters = dict_names(&stream.dict, b"Filter");
        let raw = stream.content.clone();
        if filters.iter().any(|name| name == "DCTDecode") {
            let image = image::load_from_memory(&raw).ok()?;
            return Some(DynamicImage::ImageRgb8(image.to_rgb8()));
        }
        // Raw 8-bit samples: flate-compressed or, as PDF allows, stored with
        // no filter at all. The colourspace decides the component layout.
        if let Some(components) = self.image_components(object_id) {
            if !filters.iter().all(|name| name == "FlateDecode") {
                // A filter this code does not decode: refuse rather than
                // misread the sample layout.
                return None;
            }
            // Through the shared filter chain, so a PNG or TIFF predictor is
            // undone (F15); an incomplete read is refused, not guessed at.
            let decoded =
                super::pdf_filters::decode(stream, crate::formats::MAX_MEMBER_BYTES).ok()?;
            if !decoded.complete {
                return None;
            }
            // A /Decode array remaps sample values; refuse rather than
            // misread them (F33).
            if stream.dict.has(b"Decode") {
                return None;
            }
            let samples = match dict_integer(&stream.dict, b"BitsPerComponent").unwrap_or(8) {
                8 => decoded.bytes,
                // 16-bit samples are big-endian: keep the high byte (F33).
                16 => decoded
                    .bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| pair[0])
                    .collect(),
                _ => return None,
            };
            return rgb_from_samples(&samples, width, height, components);
        }
        // No recognised raw layout: a container (PNG) the decoder may read.
        let image = image::load_from_memory(&raw).ok()?;
        Some(DynamicImage::ImageRgb8(image.to_rgb8()))
    }

    /// The number of colour components an image XObject's samples carry.
    fn image_components(&self, object_id: ObjectId) -> Option<usize> {
        let Object::Stream(stream) = self.document.get_object(object_id).ok()? else {
            return None;
        };
        let colorspace = stream
            .dict
            .get(b"ColorSpace")
            .ok()
            .and_then(|object| self.resolve(object).cloned())
            .unwrap_or(Object::Null);
        match &colorspace {
            Object::Name(name) => match name.as_slice() {
                b"DeviceRGB" => Some(3),
                b"DeviceGray" => Some(1),
                _ => None,
            },
            Object::Array(array) => {
                let first = array.first()?;
                match first {
                    Object::Name(name) => match name.as_slice() {
                        b"DeviceRGB" => Some(3),
                        b"DeviceGray" => Some(1),
                        // `[/ICCBased <ref>]`: the ICC stream's /N names the
                        // components.
                        b"ICCBased" => match array.get(1) {
                            Some(Object::Reference(id)) => {
                                let Object::Stream(icc) = self.document.get_object(*id).ok()?
                                else {
                                    return None;
                                };
                                match icc.dict.get(b"N") {
                                    Ok(Object::Integer(n)) if *n == 1 => Some(1),
                                    Ok(Object::Integer(n)) if *n == 3 => Some(3),
                                    _ => None,
                                }
                            }
                            _ => None,
                        },
                        _ => None,
                    },
                    Object::Reference(id) => {
                        // `[/ICCBased <ref>]`: the stream's /N names the
                        // components.
                        let Object::Stream(icc) = self.document.get_object(*id).ok()? else {
                            return None;
                        };
                        match icc.dict.get(b"N") {
                            Ok(Object::Integer(n)) if *n == 1 => Some(1),
                            Ok(Object::Integer(n)) if *n == 3 => Some(3),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Paint one scanned word's box opaque black in its image's pixels.
    ///
    /// The fill happens on the decoded pixels the save writes back, so the
    /// value's original bytes are destroyed rather than covered (TRD
    /// section 29). A low-confidence match is flagged for review (TRD
    /// section 35).
    ///
    /// Only the words each matched value covers are painted; without the
    /// matched ranges, every word of the line is: more than the match, never
    /// less.
    fn paint_ocr_segment(
        &mut self,
        segment_id: &str,
        replacements: &[crate::formats::TaggedReplacement],
    ) -> Result<()> {
        let Some((page_number, line)) = parse_ocr_segment(segment_id) else {
            return Err(RedactifyError::InvalidDocument);
        };
        let Some(page_words) = self.ocr_words.get(&page_number) else {
            return Ok(());
        };
        let (words, lines) = page_lines(page_words);
        let Some(line) = lines.get(line) else {
            return Ok(());
        };
        let painted: Vec<usize> = if replacements.is_empty() {
            line.words.clone()
        } else {
            replacements
                .iter()
                .flat_map(|value| line.words_in(value.start, value.end, &words))
                .collect()
        };
        for index in painted {
            self.paint_ocr_word(page_number, index);
        }
        Ok(())
    }

    /// Paint one recognised word of a scanned page.
    fn paint_ocr_word(&mut self, page_number: u32, index: usize) {
        let Some(scanned) = self
            .ocr_words
            .get(&page_number)
            .and_then(|words| words.get(index))
        else {
            return;
        };
        let low_confidence = scanned.word.band() == "low";
        let (left, top, right, bottom) = (
            scanned.word.bounds.x,
            scanned.word.bounds.y,
            scanned.word.bounds.x + scanned.word.bounds.width,
            scanned.word.bounds.y + scanned.word.bounds.height,
        );
        let key = (page_number, scanned.image_object);
        let Some(entry) = self.scanned_images.get_mut(&key) else {
            return;
        };
        let left = left.max(0.0).floor() as u32;
        let top = top.max(0.0).floor() as u32;
        let right = (right.ceil() as u32).min(entry.width);
        let bottom = (bottom.ceil() as u32).min(entry.height);
        if let Some(pixels) = entry.image.as_mut_rgb8() {
            for y in top..bottom {
                for x in left..right {
                    pixels.put_pixel(x, y, Rgb([0, 0, 0]));
                }
            }
        }
        entry.dirty = true;
        if low_confidence {
            self.verification_warnings.push(
                crate::models::VerificationWarning {
                    code: "LOW_CONFIDENCE_OCR".to_string(),
                    count: 1,
                    message: format!(
                        "page {page_number}: a matched value was recognised at low OCR confidence (below 0.75); review it"
                    ),
                },
            );
        }
    }

    /// Write every painted scanned image back into its XObject stream.
    ///
    /// The pixels are re-encoded as 8-bit RGB, flate-compressed with no
    /// predictor, which replaces any original filter, decode array or
    /// transparency mask. A stream that cannot be rewritten aborts the save:
    /// shipping the original pixels silently would report a redaction that
    /// did not happen.
    fn write_redacted_images(&self, document: &mut Document) -> Result<()> {
        // One image stream can be drawn on several pages, each painting its own
        // copy. Paint is black, so the per-pixel minimum keeps every page's
        // paint (F3) instead of letting the last page's copy win.
        let mut merged: BTreeMap<ObjectId, image::RgbImage> = BTreeMap::new();
        for ((_, object_id), entry) in &self.scanned_images {
            if !entry.dirty {
                continue;
            }
            let pixels = entry.image.to_rgb8();
            match merged.get_mut(object_id) {
                Some(kept) if kept.dimensions() == pixels.dimensions() => {
                    for (a, b) in kept.pixels_mut().zip(pixels.pixels()) {
                        for channel in 0..3 {
                            a[channel] = a[channel].min(b[channel]);
                        }
                    }
                }
                Some(_) => return Err(RedactifyError::CorruptedDocument),
                None => {
                    merged.insert(*object_id, pixels);
                }
            }
        }
        for (object_id, pixels) in merged {
            let Ok(Object::Stream(stream)) = document.get_object_mut(object_id) else {
                return Err(RedactifyError::CorruptedDocument);
            };
            stream
                .dict
                .set(b"ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
            stream.dict.set(b"BitsPerComponent", Object::Integer(8));
            stream
                .dict
                .set(b"Filter", Object::Name(b"FlateDecode".to_vec()));
            stream.dict.remove(b"DecodeParms");
            stream.dict.remove(b"Decode");
            stream.dict.remove(b"SMask");
            stream.dict.remove(b"Mask");
            stream.set_content(deflate_bytes(&pixels.into_raw()));
        }
        Ok(())
    }
}

/// Map a word's pixel box through a placed image's page-space rectangle.
///
/// `rect` is `[left, bottom, right, top]` in the page's user space; pixel
/// coordinates run y-down from the image's top-left corner. A placement the
/// stream never revealed, or a degenerate one, leaves the box in pixel space.
fn map_word_to_page(bounds: &BoundingBox, rect: [f32; 4], width: u32, height: u32) -> BoundingBox {
    if width == 0
        || height == 0
        || rect[2] <= rect[0]
        || rect[3] <= rect[1]
        || rect[2] == f32::INFINITY
        || rect[3] == f32::INFINITY
    {
        return *bounds;
    }
    let scale_x = (rect[2] - rect[0]) / width as f32;
    let scale_y = (rect[3] - rect[1]) / height as f32;
    let x = rect[0] + bounds.x * scale_x;
    let bottom = rect[3] - (bounds.y + bounds.height) * scale_y;
    BoundingBox {
        x,
        y: bottom,
        width: bounds.width * scale_x,
        height: bounds.height * scale_y,
    }
}

/// Parse an `ocrpage<p>l<n>` segment id into its page number and line index.
fn parse_ocr_segment(segment_id: &str) -> Option<(u32, usize)> {
    let rest = segment_id.strip_prefix("ocrpage")?;
    let separator = rest.find('l')?;
    let page = rest[..separator].parse().ok()?;
    let index = rest[separator + 1..].parse().ok()?;
    Some((page, index))
}

/// The words of one scanned page and their lines (TRD section 34). Words from
/// different pictures never share a line.
fn page_lines(words: &[ScannedWord]) -> (Vec<OcrWord>, Vec<crate::formats::image::OcrLine>) {
    let plain: Vec<OcrWord> = words.iter().map(|scanned| scanned.word.clone()).collect();
    let lines = crate::formats::image::ocr_lines(&plain, |a, b| {
        words[a].image_object == words[b].image_object
    });
    (plain, lines)
}

/// The integer value of a dictionary entry, if it is one.
fn dict_integer(dict: &lopdf::Dictionary, key: &[u8]) -> Option<i64> {
    match dict.get(key) {
        Ok(Object::Integer(value)) => Some(*value),
        Ok(Object::Real(value)) => Some(*value as i64),
        _ => None,
    }
}

/// The name(s) of a dictionary entry, which may be one name or an array.
fn dict_names(dict: &lopdf::Dictionary, key: &[u8]) -> Vec<String> {
    match dict.get(key) {
        Ok(Object::Name(name)) => vec![String::from_utf8_lossy(name).to_string()],
        Ok(Object::Array(array)) => array
            .iter()
            .filter_map(|object| match object {
                Object::Name(name) => Some(String::from_utf8_lossy(name).to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Build an RGB image from raw 8-bit samples.
///
/// `None` for an unsupported component count: guessing the layout of a
/// colourspace this function does not know would produce garbage pixels that
/// look like a redaction.
fn rgb_from_samples(
    samples: &[u8],
    width: u32,
    height: u32,
    components: usize,
) -> Option<DynamicImage> {
    match components {
        3 => {
            let expected = width as usize * height as usize * 3;
            if samples.len() < expected {
                return None;
            }
            let buffer = ImageBuffer::from_raw(width, height, samples[..expected].to_vec())?;
            Some(DynamicImage::ImageRgb8(buffer))
        }
        1 => {
            let expected = width as usize * height as usize;
            if samples.len() < expected {
                return None;
            }
            let gray = ImageBuffer::from_raw(width, height, samples[..expected].to_vec())?;
            Some(DynamicImage::ImageRgb8(
                image::DynamicImage::ImageLuma8(gray).to_rgb8(),
            ))
        }
        _ => None,
    }
}

/// True when `content` draws more than the `read` images OCR decoded: an
/// inline image, or more `Do` operators than images (a form XObject).
///
/// shortcut: counts operator tokens without parsing strings, so a `Do` or `BI`
/// inside a string reads as drawn; that only marks a page unread, never read.
fn draws_unread_images(content: &[u8], read: usize) -> bool {
    let delimiter = |b: &u8| b.is_ascii_whitespace() || b"()<>[]{}/%".contains(b);
    let mut draws = 0usize;
    for token in content.split(delimiter) {
        match token {
            b"BI" => return true,
            b"Do" => draws += 1,
            _ => {}
        }
    }
    draws > read
}

/// Deflate bytes into a zlib stream.
fn deflate_bytes(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = encoder.write_all(data);
    encoder.finish().unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Content-stream tokenising
// ---------------------------------------------------------------------------

/// PDF string escapes.
fn unescape(byte: u8) -> Option<u8> {
    match byte {
        b'n' => Some(b'\n'),
        b'r' => Some(b'\r'),
        b't' => Some(b'\t'),
        b'b' => Some(0x08),
        b'f' => Some(0x0C),
        b'(' => Some(b'('),
        b')' => Some(b')'),
        b'\\' => Some(b'\\'),
        _ => None,
    }
}

/// Decode a metadata byte string into text.
///
/// A metadata value is a bare byte string, not an operand with the surrounding
/// parentheses, so [`decode_pdf_string`] does not apply. A UTF-16BE byte-order
/// mark is honoured, as the specification requires; otherwise the bytes are
/// read one byte per character, which agrees with PDFDocEncoding for every
/// byte a document author is likely to write.
fn decode_metadata_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    bytes.iter().map(|byte| char::from(*byte)).collect()
}

/// Encode a metadata string for the information dictionary.
///
/// ASCII is written as literal bytes, which agrees with PDFDocEncoding. A
/// value holding any other character is written as UTF-16BE with the byte
/// order mark, which [`decode_metadata_bytes`] reads back unchanged. Writing a
/// non-ASCII character as a bare byte would be interpreted as PDFDocEncoding
/// and change it.
fn encode_metadata_string(text: &str) -> Object {
    if text.is_ascii() {
        return Object::String(text.as_bytes().to_vec(), lopdf::StringFormat::Literal);
    }
    let mut bytes = vec![0xFE, 0xFF];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    Object::String(bytes, lopdf::StringFormat::Literal)
}

/// The order the document information dictionary is searched in.
///
/// TRD section 38.1.1.1 fixes this order: metadata is numbered after all body
/// content, and within metadata in the order title, subject, author, keywords.
/// Iterating the dictionary would instead follow whatever order the writer
/// happened to emit, which would make a number depend on the file rather than
/// on the document.
const INFO_FIELD_ORDER: [&str; 4] = ["Title", "Subject", "Author", "Keywords"];

/// The annotation entries that can carry text.
///
/// TRD section 29 names annotation `/Contents` among the metadata strings that
/// "pass through the same rules and the same numbering as body content", and
/// section 69 makes them one of the inputs verification re-runs the rules over.
/// `/Contents` is the comment body; `/T` is the author, `/Subj` the subject and
/// `/RC` the rich-text form of the same comment. Any of them can hold the value
/// the job meant to remove.
/// The strings an action carries (URI, script, file path, named
/// destination), including those of a file specification dictionary.
fn action_strings(adapter: &PdfAdapter, action: &Object, values: &mut Vec<String>) {
    let Some(Object::Dictionary(action)) = adapter.resolve(action) else {
        return;
    };
    for key in [&b"URI"[..], b"JS", b"F", b"UF", b"D"] {
        match action.get(key).ok().and_then(|v| adapter.resolve(v)) {
            Some(Object::String(bytes, _)) => {
                let text = decode_metadata_bytes(bytes);
                if !text.trim().is_empty() {
                    values.push(text);
                }
            }
            Some(spec @ Object::Dictionary(_)) if key == b"F" => {
                action_strings(adapter, spec, values);
            }
            _ => {}
        }
    }
}

const ANNOTATION_TEXT_KEYS: [&str; 4] = ["Contents", "T", "Subj", "RC"];

/// F17/F59: give the information dictionary the one shape the reader, the
/// write-back and verification handle: its own object, with every entry held
/// directly. A trailer `/Info` written inline, or an entry stored as a separate
/// object, would otherwise be skipped and reach the output unredacted.
fn normalise_info(document: &mut Document) {
    let info_id = match document.trailer.get(b"Info") {
        Ok(Object::Reference(id)) => *id,
        Ok(Object::Dictionary(dictionary)) => {
            let id = document.add_object(dictionary.clone());
            document.trailer.set("Info", id);
            id
        }
        _ => return,
    };
    let Ok(dictionary) = document.get_dictionary(info_id) else {
        return;
    };
    let resolved: Vec<(Vec<u8>, Object)> = dictionary
        .iter()
        .filter_map(|(key, value)| {
            let Object::Reference(id) = value else {
                return None;
            };
            Some((key.clone(), document.get_object(*id).ok()?.clone()))
        })
        .collect();
    if let Ok(dictionary) = document.get_dictionary_mut(info_id) {
        for (key, value) in resolved {
            dictionary.set(key, value);
        }
    }
}

/// The document information dictionary's entries as text, by key.
///
/// Only entries that hold a string or a name are returned: a number or a
/// nested dictionary is not searchable text, and pretending otherwise would
/// report a match that cannot be redacted.
fn read_info_entries(document: &Document) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    let Ok(info) = document.trailer.get(b"Info") else {
        return entries;
    };
    let Ok(info_id) = info.as_reference() else {
        return entries;
    };
    let Ok(dictionary) = document.get_dictionary(info_id) else {
        return entries;
    };

    let read = |key: &str| -> Option<(String, String)> {
        let value = dictionary.get(key.as_bytes()).ok()?;
        let bytes = match value {
            Object::String(bytes, _) => bytes.clone(),
            Object::Name(name) => name.clone(),
            _ => return None,
        };
        let text = decode_metadata_bytes(&bytes);
        (!text.trim().is_empty()).then(|| (key.to_string(), text))
    };

    // The four fields TRD section 38.1.1.1 names, in the order it names them.
    for key in INFO_FIELD_ORDER {
        if let Some(entry) = read(key) {
            entries.push(entry);
        }
    }
    // Then anything else, so a value in an unlisted field is still redacted.
    for key in dictionary
        .iter()
        .map(|(key, _)| String::from_utf8_lossy(key).to_string())
    {
        if INFO_FIELD_ORDER.contains(&key.as_str()) {
            continue;
        }
        if let Some(entry) = read(&key) {
            entries.push(entry);
        }
    }
    entries
}

/// The `/Title` of every bookmark in the document's outline tree, in reading
/// order, with the object that holds it.
///
/// TRD section 29 lists bookmarks among the metadata strings that "pass through
/// the same rules and the same numbering as body content", and section 69 makes
/// them an input verification re-runs the rules over. Text extraction never
/// reads an outline, so without this a value in a bookmark was neither redacted
/// nor reported: the job left it in the file and verification called the output
/// clean.
///
/// An outline is a tree. `/First` from the outline dictionary is the first
/// top-level item, and each item links to its next sibling with `/Next` and to
/// its own first child with `/First`. The traversal is therefore pre-order, and
/// a `seen` set stops a malformed file whose `/Next` chain loops from hanging
/// the job.
fn read_outline_titles(document: &Document) -> Vec<(ObjectId, String)> {
    let mut titles = Vec::new();
    let Ok(catalog) = document
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .and_then(|id| document.get_dictionary(id))
    else {
        return titles;
    };
    let Ok(outlines) = catalog
        .get(b"Outlines")
        .and_then(Object::as_reference)
        .and_then(|id| document.get_dictionary(id))
    else {
        return titles;
    };
    let Ok(first) = outlines.get(b"First").and_then(Object::as_reference) else {
        return titles;
    };

    let mut seen: std::collections::BTreeSet<ObjectId> = std::collections::BTreeSet::new();
    let mut stack = vec![first];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Ok(item) = document.get_dictionary(id) else {
            continue;
        };
        if let Ok(Object::String(bytes, _)) = item.get(b"Title") {
            let text = decode_metadata_bytes(bytes);
            if !text.trim().is_empty() {
                titles.push((id, text));
            }
        }
        // Pushed in reverse so the child is popped before the sibling, which is
        // the order a reader sees them in.
        if let Ok(next) = item.get(b"Next").and_then(Object::as_reference) {
            stack.push(next);
        }
        if let Ok(child) = item.get(b"First").and_then(Object::as_reference) {
            stack.push(child);
        }
    }
    titles
}

/// The font a tag is drawn in when the page's own font cannot draw it.
///
/// A system font whose family matches the page's base font comes first: the
/// tag then renders in a font metrically close to the text around it and in
/// the very font the reader has installed, rather than in a look-alike.
/// A standard-14 font is the last resort, and the substitution warning names
/// which was used so the report stays honest.
#[derive(Debug, Clone)]
pub(crate) enum FallbackResolution {
    /// An installed system font, by its PostScript name.
    System(String),
    /// One of the standard-14 fonts.
    Standard14(&'static FallbackFont),
}

impl FallbackResolution {
    /// The resource name the page's `/Font` dictionary will carry.
    ///
    /// A system font's resource name is derived from ITS OWN name, not a
    /// shared one: two tags on one page can be drawn in two different
    /// installed fonts, and a shared name would map the dictionary's single
    /// entry to whichever font was added last -- every tag on the page would
    /// then render in that one font, which a real header proved (a
    /// Calibri-Italic line's tag rendered in Times New Roman).
    fn resource(&self) -> String {
        match self {
            FallbackResolution::System(name) => system_fonts::resource_name(name),
            FallbackResolution::Standard14(font) => font.resource.to_string(),
        }
    }

    /// The `/BaseFont` name, which the reader resolves against the installed
    /// fonts.
    pub(crate) fn base_font(&self) -> &str {
        match self {
            FallbackResolution::System(name) => name,
            FallbackResolution::Standard14(font) => font.base_font,
        }
    }

    /// The width of `tag` at `size` points.
    fn text_width(&self, tag: &str, size: f32) -> Option<f32> {
        match self {
            FallbackResolution::System(name) => {
                Some(system_fonts::table().get(name)?.text_width(tag)? / 1000.0 * size)
            }
            FallbackResolution::Standard14(font) => Some(font.text_width(tag)? / 1000.0 * size),
        }
    }

    /// The vertical box the font is drawn in, as `(ascent, descent)` in
    /// 1/1000 em, with the descent positive. Used to bound a tag's height.
    fn vertical_metrics(&self) -> (f32, f32) {
        match self {
            FallbackResolution::System(name) => {
                let entry = &system_fonts::table()[name];
                (entry.ascent(), entry.descent())
            }
            FallbackResolution::Standard14(font) => {
                (f32::from(font.ascent), f32::from(font.descent))
            }
        }
    }
}

/// The installed system font matching a base-font name, if any.
pub(crate) fn system_fallback_for(base_font: &str) -> Option<FallbackResolution> {
    system_fonts::closest_system_font(base_font)
        .map(|font| FallbackResolution::System(font.base_font.clone()))
}

/// Whether the page's own font can draw `tag`, and the operand can be split.
///
/// `None` keeps the run's font: it can draw the tag, or its glyphs are unknown.
fn fallback_for(
    run: &TextRun,
    tag: &str,
    metrics: Option<&BTreeMap<String, FontMetrics>>,
) -> Option<FallbackResolution> {
    let font_metrics = metrics?.get(run.font.as_deref()?)?;
    let size = run.font_size?;
    let draws = run.codes.as_ref().is_none_or(|codes| codes.draws(tag));
    if draws && (font_metrics.covers(tag) || run.show == ShowOperator::NextLine) {
        return None;
    }

    // A system font with the same family and style renders the tag in the
    // reader's own copy of the very font the document asks for, so the tag is
    // metrically and visually consistent with the text around it. The
    // standard-14 fonts are the fallback when no installed font matches.
    if let Some(resolution) = system_fallback_for(&font_metrics.base_font) {
        if resolution.text_width(tag, size).is_some() {
            return Some(resolution);
        }
    }
    let font = FallbackFont::closest_to(&font_metrics.base_font);
    font.text_width(tag)?;
    Some(FallbackResolution::Standard14(font))
}

/// The width of each character whose code is not its own Unicode value. A code
/// that draws several characters (a ligature) shares its width between them.
fn char_widths(codes: &FontCodes, width_of: impl Fn(u32) -> f32) -> BTreeMap<char, f32> {
    let mut widths = BTreeMap::new();
    for single in [true, false] {
        for (code, text) in &codes.text {
            let count = text.chars().count();
            if (count == 1) != single {
                continue;
            }
            for ch in text.chars() {
                if !codes.is_own_code(ch) {
                    widths.entry(ch).or_insert(width_of(*code) / count as f32);
                }
            }
        }
    }
    widths
}

/// The widths of codes 32..=126 for a simple font with no `/Widths`, which a
/// reader draws in a standard font. `None` for a composite or drawn font.
fn standard_widths(font: &lopdf::Dictionary) -> Option<Vec<f32>> {
    let subtype = font.get(b"Subtype").ok().and_then(name_str)?;
    if !matches!(subtype, "Type1" | "TrueType" | "MMType1") {
        return None;
    }
    let base_font = font.get(b"BaseFont").ok().and_then(name_str)?;
    if base_font.to_ascii_lowercase().contains("courier") {
        return Some(vec![600.0; 95]);
    }
    let standard = FallbackFont::closest_to(base_font);
    Some(standard.widths.iter().map(|&w| f32::from(w)).collect())
}

/// The `/BaseFont` name of the font a run is drawn in, when known.
///
/// A write records it so the substitution warning can pair the font that
/// could not draw the tag with the one that was used instead.
fn page_base_font_of(run: &TextRun, metrics: Option<&BTreeMap<String, FontMetrics>>) -> String {
    run.font
        .as_deref()
        .and_then(|name| metrics.and_then(|metrics| metrics.get(name)))
        .map(|font_metrics| font_metrics.base_font.clone())
        .unwrap_or_default()
}

/// The `/FontDescriptor` of an installed font a tag is drawn in.
///
/// A reader that lacks the font, or is not told its height, substitutes from
/// this. Only the standard-14 fonts may go without one.
fn font_descriptor(system: &system_fonts::SystemFont) -> lopdf::Dictionary {
    const FIXED_PITCH: i64 = 1;
    const SERIF: i64 = 1 << 1;
    const NONSYMBOLIC: i64 = 1 << 5;
    const ITALIC: i64 = 1 << 6;

    let standard = FallbackFont::closest_to(&system.base_font).base_font;
    let name = system.base_font.to_ascii_lowercase();
    let italic = name.contains("italic") || name.contains("oblique");
    let mut flags = NONSYMBOLIC;
    if system.is_fixed_pitch() {
        flags |= FIXED_PITCH;
    }
    if standard.starts_with("Times") {
        flags |= SERIF;
    }
    if italic {
        flags |= ITALIC;
    }

    let mut descriptor = lopdf::Dictionary::new();
    descriptor.set("Type", "FontDescriptor");
    descriptor.set("FontName", system.base_font.as_str());
    descriptor.set("Flags", flags);
    descriptor.set(
        "FontBBox",
        Object::Array(
            system
                .bounding_box()
                .into_iter()
                .map(Object::Real)
                .collect(),
        ),
    );
    descriptor.set("Ascent", Object::Real(system.ascent()));
    descriptor.set("Descent", Object::Real(-system.descent()));
    descriptor.set("CapHeight", Object::Real(system.cap_height()));
    // `font-kit` reports neither value. Both are required and only steer a
    // substitute font, so typical figures are enough.
    descriptor.set("ItalicAngle", if italic { -12 } else { 0 });
    descriptor.set("StemV", if standard.ends_with("Bold") { 140 } else { 80 });
    descriptor
}

/// The vertical box a font is drawn in, as `(ascent, descent)` fractions of the
/// em, with `descent` positive.
///
/// The `/FontDescriptor`'s `/Ascent` and `/Descent` are authoritative and are
/// what a reader uses to lay a line out. A font with no descriptor (a
/// standard-14 base font, for instance) falls back to its `/FontBBox`, and a
/// font with neither gets a conservative serif default so a replacement is
/// never assumed to have more room than it does.
fn font_vertical_metrics(document: &Document, font: &lopdf::Dictionary) -> (f32, f32) {
    let descriptor = font
        .get(b"FontDescriptor")
        .and_then(Object::as_reference)
        .ok()
        .and_then(|id| document.get_dictionary(id).ok());

    let number = |dictionary: &lopdf::Dictionary, key: &[u8]| -> Option<f32> {
        match dictionary.get(key).ok()? {
            Object::Integer(value) => Some(*value as f32),
            Object::Real(value) => Some(*value),
            _ => None,
        }
    };

    if let Some(descriptor) = descriptor {
        let ascent = number(descriptor, b"Ascent");
        let descent = number(descriptor, b"Descent");
        if let (Some(ascent), Some(descent)) = (ascent, descent) {
            return (ascent / 1000.0, (descent / 1000.0).abs());
        }
    }

    if let Some(Object::Array(bbox)) = descriptor.and_then(|d| d.get(b"FontBBox").ok()) {
        let values: Vec<f32> = bbox
            .iter()
            .filter_map(|object| match object {
                Object::Integer(value) => Some(*value as f32),
                Object::Real(value) => Some(*value),
                _ => None,
            })
            .collect();
        if values.len() == 4 {
            return (values[3] / 1000.0, (values[1] / 1000.0).abs());
        }
    }

    // No descriptor and no box: assume a serif's proportions, which is the
    // common case for a document's body text.
    (0.90, 0.25)
}

/// Where the string that opens at `start` ends, its closing delimiter included.
/// `None` when it never closes, so a stray delimiter hides nothing after it.
pub(super) fn string_end(data: &[u8], start: usize) -> Option<usize> {
    if data[start] == b'<' {
        return data[start..]
            .iter()
            .position(|byte| *byte == b'>')
            .map(|offset| start + offset + 1);
    }
    let mut depth = 0i32;
    let mut cursor = start;
    while cursor < data.len() {
        match data[cursor] {
            b'\\' => cursor += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(cursor + 1);
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    None
}

/// Decode a PDF string into its content bytes.
///
/// Returns `(bytes, char_byte_offsets)` where `char_byte_offsets[i]` is the
/// byte offset, within the operand body, of character `i`. The two agree only
/// for unescaped strings: an escape such as `\n` consumes two stream bytes and
/// produces one character, so a character index is not always a byte offset.
/// The offsets are what maps a match back to the bytes to rewrite.
fn decode_pdf_string(raw: &[u8]) -> (Vec<u8>, Vec<usize>) {
    if raw.first() == Some(&b'<') {
        let digits: Vec<(usize, u8)> = raw[1..raw.len().saturating_sub(1)]
            .iter()
            .enumerate()
            .filter_map(|(at, byte)| Some((at, (*byte as char).to_digit(16)? as u8)))
            .collect();
        // A missing last digit is a zero (ISO 32000-1, 7.3.4.3).
        return digits
            .chunks(2)
            .map(|pair| {
                let low = pair.get(1).map_or(0, |low| low.1);
                ((pair[0].1 << 4) | low, pair[0].0)
            })
            .unzip();
    }

    let body = &raw[1..raw.len().saturating_sub(1)];
    let mut out = Vec::with_capacity(body.len());
    let mut offsets = Vec::with_capacity(body.len());
    let mut index = 0usize;

    while index < body.len() {
        let byte = body[index];
        if byte == b'\\' && index + 1 < body.len() {
            let next = body[index + 1];
            if let Some(decoded) = unescape(next) {
                offsets.push(index);
                out.push(decoded);
                index += 2;
                continue;
            }
            if (b'0'..=b'7').contains(&next) {
                let mut digits = Vec::new();
                let mut cursor = index + 1;
                while cursor < body.len()
                    && digits.len() < 3
                    && (b'0'..=b'7').contains(&body[cursor])
                {
                    digits.push(body[cursor]);
                    cursor += 1;
                }
                let value = digits
                    .iter()
                    .fold(0u16, |acc, digit| acc * 8 + u16::from(*digit - b'0'));
                offsets.push(index);
                out.push((value & 0xFF) as u8);
                index += 1 + digits.len();
                continue;
            }
            if next == b'\n' || next == b'\r' {
                index += 2;
                continue;
            }
            offsets.push(index);
            out.push(next);
            index += 2;
            continue;
        }
        offsets.push(index);
        out.push(byte);
        index += 1;
    }

    (out, offsets)
}

/// The text of the string operand `raw`, with where each character's bytes
/// start and end in the operand's body.
///
/// A code with no known character reads as U+FFFD, so it can neither match a
/// rule nor pass for text that was checked. With no font known, a literal is
/// read as Latin-1.
fn decode_operand(raw: &[u8], codes: Option<&FontCodes>) -> (String, Vec<usize>, Vec<usize>) {
    let (bytes, offsets) = decode_pdf_string(raw);
    let body = raw.len().saturating_sub(2);
    let composite = codes.is_some_and(|codes| codes.composite);
    let step = if composite { 2 } else { 1 };
    let (mut text, mut starts, mut ends) = (String::new(), Vec::new(), Vec::new());
    for (index, code) in bytes.chunks(step).enumerate() {
        let from = offsets[index * step];
        let to = offsets.get((index + 1) * step).copied().unwrap_or(body);
        let value = code
            .iter()
            .fold(0u32, |all, byte| (all << 8) | u32::from(*byte));
        let known = codes
            .and_then(|codes| codes.text.get(&value))
            .filter(|_| code.len() == step);
        let one = match known {
            Some(known) => known.clone(),
            None if composite
                || (codes.is_none() && raw[0] == b'<')
                || codes.is_some_and(|codes| codes.unread.contains(&value)) =>
            {
                '\u{FFFD}'.to_string()
            }
            None => (value as u8 as char).to_string(),
        };
        for ch in one.chars() {
            text.push(ch);
            starts.push(from);
            ends.push(to);
        }
    }
    (text, starts, ends)
}

/// True for a byte that can appear in a PDF name or operator token.
fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'*' || byte == b'\''
}

/// Parse the number at the start of `data`, returning it and the bytes used.
fn parse_number(data: &[u8]) -> Option<(f32, usize)> {
    let mut end = 0usize;
    let mut seen_digit = false;

    if matches!(data.first(), Some(b'+') | Some(b'-')) {
        end = 1;
    }

    while end < data.len() {
        let byte = data[end];
        if byte.is_ascii_digit() {
            seen_digit = true;
            end += 1;
        } else if byte == b'.' {
            end += 1;
        } else if byte == b'e' || byte == b'E' {
            end += 1;
            if matches!(data.get(end), Some(b'+') | Some(b'-')) {
                end += 1;
            }
        } else {
            break;
        }
    }

    if !seen_digit {
        return None;
    }

    let text = std::str::from_utf8(&data[..end]).ok()?;
    let value: f32 = text.parse().ok()?;
    Some((value, end))
}

/// The last `count` numbers in `data` with their byte spans, ignoring
/// anything else.
///
/// The reflow needs WHERE in the stream each number sits, not just its value,
/// because rewriting a `Tm`'s `x` operand is what moves the text that follows a
/// longer tag.
fn trailing_number_spans(data: &[u8], count: usize) -> Option<Vec<(f32, usize, usize)>> {
    let mut numbers: Vec<(f32, usize, usize)> = Vec::new();
    let mut index = 0usize;

    while index < data.len() {
        let byte = data[index];
        if byte.is_ascii_whitespace() || byte == b'%' {
            if byte == b'%' {
                // A comment runs to the end of the line.
                while index < data.len() && data[index] != b'\n' {
                    index += 1;
                }
            } else {
                index += 1;
            }
            continue;
        }

        match parse_number(&data[index..]) {
            Some((value, used)) => {
                numbers.push((value, index, index + used));
                index += used;
            }
            // Anything else is a name, string or delimiter: skip one byte so
            // the scan always advances.
            None => index += 1,
        }
    }

    if numbers.len() < count {
        return None;
    }
    Some(numbers[numbers.len() - count..].to_vec())
}

/// The name operand before the numbers in `prefix`, for `Tf`.
///
/// `Tf` takes a name then a size: `/F1 12 Tf`. Walking back from the end of the
/// prefix reaches the size, not the name, so the trailing numbers are skipped
/// first.
fn preceding_name(prefix: &[u8]) -> Option<String> {
    let mut end = prefix.len();
    while end > 0 && prefix[end - 1].is_ascii_whitespace() {
        end -= 1;
    }

    // `Tf` is `/F1 12 Tf`, so the last token is the size. Walk back over it to
    // reach the name. Digits are name bytes, so this cannot be done by
    // character class alone: the number must be consumed as a number.
    let mut cursor = end;
    while cursor > 0 && !prefix[cursor - 1].is_ascii_whitespace() {
        cursor -= 1;
    }
    if cursor < end && parse_number(&prefix[cursor..end]).is_some() {
        end = cursor;
        while end > 0 && prefix[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
    }

    let mut start = end;
    while start > 0 && (is_font_name_byte(prefix[start - 1]) || prefix[start - 1] == b'/') {
        start -= 1;
    }

    if start == end {
        return None;
    }

    // A name is written `/F1`; the slash is not part of it.
    let name = &prefix[start..end];
    let name = name.strip_prefix(b"/").unwrap_or(name);
    std::str::from_utf8(name).ok().map(str::to_string)
}

/// Escape the characters that delimit a PDF literal string.
///
/// `(` and `)` open and close the operand, and `\` is the escape character
/// itself. An unescaped delimiter would end the string early and corrupt the
/// stream, so all three are escaped.
fn escape_pdf_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(character);
            }
            _ => out.push(character),
        }
    }
    out
}

/// The body of a hex string holding `bytes`.
fn hex_digits(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

/// The body of a literal string holding `bytes`, which are a font's codes and
/// not text.
fn escape_pdf_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        match byte {
            b'(' | b')' | b'\\' => out.extend_from_slice(&[b'\\', byte]),
            // A bare carriage return is read back as a line feed.
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(byte),
        }
    }
    out
}

/// The property-list keys whose string is alternate text no rule reads.
const ALTERNATE_TEXT_KEYS: [&[u8]; 3] = [b"ActualText", b"Alt", b"E"];

/// F53 (owner decision 2027-01-01): remove `/ActualText`, `/Alt` and `/E`
/// strings, which are never redacted, from every object and from the property
/// lists written inline in page and form content streams.
fn strip_alternate_text(document: &mut Document) {
    fn strip(object: &mut Object) {
        match object {
            Object::Dictionary(dictionary) => strip_dictionary(dictionary),
            Object::Stream(stream) => strip_dictionary(&mut stream.dict),
            Object::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    fn strip_dictionary(dictionary: &mut lopdf::Dictionary) {
        for key in ALTERNATE_TEXT_KEYS {
            if matches!(dictionary.get(key), Ok(Object::String(..))) {
                dictionary.remove(key);
            }
        }
        dictionary.iter_mut().for_each(|(_, value)| strip(value));
    }

    let mut content_ids: Vec<ObjectId> = document
        .get_pages()
        .values()
        .flat_map(|page| document.get_page_contents(*page))
        .collect();
    for object in document.objects.values_mut() {
        strip(object);
    }
    content_ids.extend(document.objects.iter().filter_map(|(id, object)| {
        let Object::Stream(stream) = object else {
            return None;
        };
        matches!(
            stream.dict.get(b"Subtype").and_then(Object::as_name),
            Ok(b"Form")
        )
        .then_some(*id)
    }));
    for id in content_ids {
        let Ok(Object::Stream(stream)) = document.get_object_mut(id) else {
            continue;
        };
        let Ok(decoded) = crate::formats::pdf_filters::decode(stream, super::MAX_MEMBER_BYTES)
        else {
            continue;
        };
        if !decoded.complete {
            continue;
        }
        let stripped = strip_inline_alternate_text(&decoded.bytes);
        if stripped != decoded.bytes {
            stream.set_content(stripped);
            stream.dict.remove(b"Filter");
            stream.dict.remove(b"DecodeParms");
        }
    }
}

/// `stream` without the alternate-text strings of its inline property lists
/// (`/Span <</ActualText (x)>> BDC`). Strings, comments and inline image
/// data are copied whole, so their bytes are never read as syntax.
fn strip_inline_alternate_text(stream: &[u8]) -> Vec<u8> {
    let is_delimiter = |byte: u8| byte.is_ascii_whitespace() || b"()<>[]{}/%".contains(&byte);
    let mut out = Vec::with_capacity(stream.len());
    let (mut index, mut depth, mut inline_image) = (0usize, 0usize, false);
    while index < stream.len() {
        let rest = &stream[index..];
        let copy_to = match rest[0] {
            b'%' => rest
                .iter()
                .position(|&b| b == b'\n' || b == b'\r')
                .map_or(stream.len(), |offset| index + offset),
            b'<' if rest.get(1) == Some(&b'<') => {
                depth += 1;
                index + 2
            }
            b'>' if rest.get(1) == Some(&b'>') => {
                depth = depth.saturating_sub(1);
                index + 2
            }
            b'(' | b'<' => string_end(stream, index).unwrap_or(index + 1),
            b'/' if depth > 0 => {
                let end = index
                    + 1
                    + rest[1..]
                        .iter()
                        .position(|&b| is_delimiter(b))
                        .unwrap_or(rest.len() - 1);
                let value = end
                    + stream[end..]
                        .iter()
                        .take_while(|b| b.is_ascii_whitespace())
                        .count();
                let is_string = matches!(stream.get(value), Some(b'('))
                    || (stream.get(value) == Some(&b'<') && stream.get(value + 1) != Some(&b'<'));
                if ALTERNATE_TEXT_KEYS.contains(&&stream[index + 1..end]) && is_string {
                    if let Some(after) = string_end(stream, value) {
                        index = after;
                        continue;
                    }
                }
                end
            }
            b'B' if rest.starts_with(b"BI")
                && (index == 0 || stream[index - 1].is_ascii_whitespace())
                && rest.get(2).is_some_and(u8::is_ascii_whitespace) =>
            {
                inline_image = true;
                index + 2
            }
            b'I' if inline_image
                && depth == 0
                && rest.starts_with(b"ID")
                && stream[index - 1].is_ascii_whitespace() =>
            {
                inline_image = false;
                rest.windows(4)
                    .position(|w| {
                        w[0].is_ascii_whitespace()
                            && &w[1..3] == b"EI"
                            && w[3].is_ascii_whitespace()
                    })
                    .map_or(stream.len(), |offset| index + offset + 3)
            }
            _ => index + 1,
        };
        out.extend_from_slice(&stream[index..copy_to]);
        index = copy_to;
    }
    out
}

/// Every string operand that contributes visible page text, plus every image
/// XObject the stream places.
///
/// `image_xobjects` names which `Do` operands place an image (`true`) as
/// opposed to a form (`false`): only images count toward the OCR assessment.
/// `fonts` is what the operands' codes are read through.
/// The wrapper [`collect_text_runs`] passes an empty map, which records no
/// images ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â the paths that only need text keep their old cost.
fn collect_content(
    stream: &[u8],
    image_xobjects: &BTreeMap<String, bool>,
    fonts: &PageFonts,
) -> (Vec<TextRun>, Vec<PlacedImage>) {
    let (runs, images, _) = scan_content(stream, image_xobjects, fonts);
    (runs, images)
}

/// Every operator that positions a line of text, in stream order.
fn line_positions(stream: &[u8]) -> Vec<LinePosition> {
    scan_content(stream, &BTreeMap::new(), &PageFonts::new()).2
}

fn scan_content(
    stream: &[u8],
    image_xobjects: &BTreeMap<String, bool>,
    fonts: &PageFonts,
) -> (Vec<TextRun>, Vec<PlacedImage>, Vec<LinePosition>) {
    let mut positions: Vec<LinePosition> = Vec::new();
    let mut runs = Vec::new();
    let mut images: Vec<PlacedImage> = Vec::new();
    let mut index = 0usize;

    // Text state carried across the scan. `BT` resets the line matrix (a
    // position before any positioning operator is unknown, per the test
    // contract), while the font and size persist per the PDF text-state
    // rules and are re-set by a real stream's own `Tf`.
    let mut matrix: Option<[f32; 6]> = None;
    let mut font: Option<String> = None;
    let mut font_size: Option<f32> = None;
    let mut leading: f32 = 0.0;
    let mut positioned_since_show = false;
    let mut block = 0usize;

    // The graphics CTM (`cm`/`q`/`Q`) and the text render mode (`Tr`), for
    // image placement and invisible-text detection respectively.
    let identity: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut ctm = identity;
    let mut ctm_stack: Vec<([f32; 6], Option<String>, Option<f32>)> = Vec::new();
    let mut render_mode: u8 = 0;

    // The clip the content draws inside and its `q`/`Q` stack.
    let mut clip: Option<[f32; 4]> = None;
    let mut clip_stack: Vec<Option<[f32; 4]>> = Vec::new();

    // The rectangle a following `W n` will clip to, and whether a `W` is
    // waiting for its painting operator.
    let mut pending_clip: Option<[f32; 4]> = None;
    let mut clip_w_pending = false;

    // The string operands since the last operator that showed text, the first
    // of them inside the open array, and how many `<<` are open: a string in a
    // dictionary (`/Lang`, `/ActualText`) is not drawn.
    let mut strings: Vec<(usize, usize)> = Vec::new();
    let mut array_from = 0usize;
    let mut dictionaries = 0usize;
    let mut last_string_end = 0usize;
    // C50: an operator's operands follow the previous operator.
    let mut last_operator_end = 0usize;
    let mut inline_image = false;

    while index < stream.len() {
        // A string is skipped whole: its bytes can spell an operator.
        match stream[index] {
            b'<' if stream.get(index + 1) == Some(&b'<') => {
                dictionaries += 1;
                index += 2;
                continue;
            }
            b'>' if stream.get(index + 1) == Some(&b'>') => {
                dictionaries = dictionaries.saturating_sub(1);
                index += 2;
                continue;
            }
            b'(' | b'<' => {
                let Some(end) = string_end(stream, index) else {
                    index += 1;
                    continue;
                };
                if dictionaries == 0 {
                    strings.push((index, end));
                }
                last_string_end = end;
                index = end;
                continue;
            }
            // F16: a comment runs to the end of its line (ISO 32000-1 §7.2.3).
            b'%' if !inline_image => {
                index = stream[index..]
                    .iter()
                    .position(|&byte| byte == b'\n' || byte == b'\r')
                    .map_or(stream.len(), |offset| index + offset);
                continue;
            }
            b'[' => array_from = strings.len(),
            // The pixels of an inline image (`BI ... ID <bytes> EI`) are not
            // operators or strings.
            b'B' if stream[index..].starts_with(b"BI")
                && (index == 0 || stream[index - 1].is_ascii_whitespace())
                && stream.get(index + 2).is_some_and(u8::is_ascii_whitespace) =>
            {
                inline_image = true;
            }
            b'I' if inline_image
                && stream[index..].starts_with(b"ID")
                && stream[index - 1].is_ascii_whitespace() =>
            {
                inline_image = false;
                let end = stream[index..].windows(4).position(|window| {
                    window[0].is_ascii_whitespace()
                        && &window[1..3] == b"EI"
                        && window[3].is_ascii_whitespace()
                });
                // C52: with no `EI`, the rest of the stream is image data;
                // searching again from every later byte was quadratic.
                index = end.map_or(stream.len(), |offset| index + offset + 3);
                continue;
            }
            _ => {}
        }

        let operator_len = match &stream[index..] {
            rest if rest.starts_with(b"Tj") => Some(2),
            rest if rest.starts_with(b"TJ") => Some(2),
            rest if rest.starts_with(b"'") => Some(1),
            rest if rest.starts_with(b"\"") => Some(1),
            rest if rest.starts_with(b"Tm") => Some(2),
            rest if rest.starts_with(b"Td") => Some(2),
            rest if rest.starts_with(b"TD") => Some(2),
            rest if rest.starts_with(b"Tf") => Some(2),
            rest if rest.starts_with(b"TL") => Some(2),
            rest if rest.starts_with(b"T*") => Some(2),
            rest if rest.starts_with(b"BT") => Some(2),
            rest if rest.starts_with(b"cm") => Some(2),
            rest if rest.starts_with(b"Do") => Some(2),
            rest if rest.starts_with(b"Tr") => Some(2),
            rest if rest.starts_with(b"W*") => Some(2),
            rest if rest.starts_with(b"W") => Some(1),
            rest if rest.starts_with(b"re") => Some(2),
            rest if rest.starts_with(b"n") => Some(1),
            rest if rest.starts_with(b"q") => Some(1),
            rest if rest.starts_with(b"Q") => Some(1),
            _ => None,
        };

        let Some(operator_len) = operator_len else {
            index += 1;
            continue;
        };

        let before_ok = index == 0 || !is_name_byte(stream[index - 1]);
        let after = index + operator_len;
        let after_ok = after >= stream.len() || !is_name_byte(stream[after]);
        if !before_ok || !after_ok {
            index += 1;
            continue;
        }

        let operator = &stream[index..after];
        // The operands sit after the last string, never before it.
        let prefix_start = index
            .saturating_sub(8192)
            .max(last_string_end)
            .max(last_operator_end);
        let prefix = &stream[prefix_start..index];
        last_operator_end = after;

        // Only the text-showing operators carry page text. The positioning
        // operators (`Tm`, `Td`, `TD`, `T*`, `TL`, `Tf`, `BT`) carry no text
        // themselves, but their operands define where a run sits and at what
        // size: `Tm` sets the line matrix absolutely, `Td`/`TD`/`T*` compose
        // it relatively, and `Tf` names the font and size. A replacement tag
        // renders where the operand's own matrix puts it, and a reflow that
        // moves the text following a longer tag writes into the `Tm`
        // operands, so they must all be tracked.
        match operator {
            b"Tm" => {
                // `a b c d e f Tm` sets the matrix absolutely.
                positioned_since_show = true;
                if let Some(values) = trailing_number_spans(prefix, 6) {
                    let new_matrix = [
                        values[0].0,
                        values[1].0,
                        values[2].0,
                        values[3].0,
                        values[4].0,
                        values[5].0,
                    ];
                    matrix = Some(new_matrix);
                    // The `x` operand is the fifth number; its byte span is
                    // what a reflow rewrite locates.
                    positions.push(LinePosition {
                        kind: PositionKind::Absolute,
                        values: new_matrix,
                        font_size,
                        x_span: (prefix_start + values[4].1, prefix_start + values[4].2),
                        block,
                        ctm,
                    });
                }
            }
            b"Td" | b"TD" => {
                // `tx ty Td` moves the line start relatively; `TD` also sets
                // the leading. The line matrix is translated by (tx, ty).
                positioned_since_show = true;
                if let Some(values) = trailing_number_spans(prefix, 2) {
                    let (tx, ty) = (values[0].0, values[1].0);
                    if operator == b"TD" {
                        leading = -ty;
                    }
                    // `BT` starts from the identity matrix, so a `Td` with no
                    // `Tm` before it (what LaTeX writes) is a known position.
                    let [a, b, c, d, e, f] = matrix.unwrap_or(identity);
                    let moved = [a, b, c, d, tx * a + ty * c + e, tx * b + ty * d + f];
                    matrix = Some(moved);
                    positions.push(LinePosition {
                        kind: PositionKind::Relative,
                        values: moved,
                        font_size,
                        x_span: (prefix_start + values[0].1, prefix_start + values[0].2),
                        block,
                        ctm,
                    });
                }
            }
            b"T*" => {
                // `T*` moves to the next line using the leading.
                if let Some([a, b, c, d, e, f]) = matrix {
                    let moved = [a, b, c, d, e - leading * c, f - leading * d];
                    matrix = Some(moved);
                    positions.push(LinePosition {
                        kind: PositionKind::NextLine,
                        values: moved,
                        font_size,
                        x_span: (index, index),
                        block,
                        ctm,
                    });
                }
            }
            b"TL" => {
                if let Some(values) = trailing_number_spans(prefix, 1) {
                    leading = values[0].0;
                }
            }
            b"Tf" => {
                // `/F1 12 Tf` names the font and the size.
                font = preceding_name(prefix);
                if let Some(values) = trailing_number_spans(prefix, 1) {
                    font_size = Some(values[0].0);
                }
            }
            b"BT" => {
                // Each line's `BT` resets the line matrix, so a matrix before
                // any positioning operator stays unknown rather than guessed.
                // `BT` does not itself position the pen, so the runs that
                // follow without a positioning operator stay unpositioned --
                // that is the distinction between a flowing line and separate
                // text objects.
                matrix = None;
                leading = 0.0;
                positioned_since_show = false;
                block += 1;
                strings.clear();
                array_from = 0;
            }
            b"q" => {
                // A bounded stack: a stray byte that happens to read as `q`
                // (the scanner is heuristic and does not track string bodies)
                // must not grow it without limit.
                if ctm_stack.len() < 128 {
                    ctm_stack.push((ctm, font.clone(), font_size));
                }
                if clip_stack.len() < 128 {
                    clip_stack.push(clip);
                }
            }
            b"Q" => {
                // The font is part of the state `Q` puts back.
                match ctm_stack.pop() {
                    Some(saved) => (ctm, font, font_size) = saved,
                    None => ctm = identity,
                }
                clip = clip_stack.pop().flatten();
            }
            b"re" => {
                // `x y w h re` sets the path a following clip operator uses.
                // Held until `W n` confirms it, so a rectangle that is only
                // filled (the common use) never becomes a clip.
                if let Some(values) = trailing_number_spans(prefix, 4) {
                    let (x, y, w, h) = (values[0].0, values[1].0, values[2].0, values[3].0);
                    pending_clip = Some([x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h)]);
                }
            }
            b"W" | b"W*" => {
                // The clip operator; the painting operator (`n`) follows and
                // completes it.
                clip_w_pending = true;
            }
            b"n" => {
                // `W n` / `W* n` ends the path as a clip, intersected with the
                // outer clip: a nested clip can only ever shrink the visible
                // region.
                if clip_w_pending {
                    if let Some(rect) = pending_clip {
                        clip = Some(match clip {
                            Some(outer) => [
                                rect[0].max(outer[0]),
                                rect[1].max(outer[1]),
                                rect[2].min(outer[2]),
                                rect[3].min(outer[3]),
                            ],
                            None => rect,
                        });
                    }
                    clip_w_pending = false;
                }
                pending_clip = None;
            }
            b"cm" => {
                // `cm a b c d e f` premultiplies the CTM.
                if let Some(values) = trailing_number_spans(prefix, 6) {
                    let [a, b, c, d, e, f] = [
                        values[0].0,
                        values[1].0,
                        values[2].0,
                        values[3].0,
                        values[4].0,
                        values[5].0,
                    ];
                    clip = clip.map(|rect| rect_before([a, b, c, d, e, f], rect));
                    let [ca, cb, cc, cd, ce, cf] = ctm;
                    ctm = [
                        a * ca + b * cc,
                        a * cb + b * cd,
                        c * ca + d * cc,
                        c * cb + d * cd,
                        e * ca + f * cc + ce,
                        e * cb + f * cd + cf,
                    ];
                }
            }
            b"Do" => {
                // Only names the page's resources declare as images count: a
                // form XObject carries no pixels of its own.
                if let Some(name) = preceding_name(prefix) {
                    if image_xobjects.get(&name).copied().unwrap_or(false) {
                        images.push(PlacedImage {
                            rect: placed_rect(ctm),
                            ctm,
                            name,
                        });
                    }
                }
            }
            b"Tr" => {
                if let Some(values) = trailing_number_spans(prefix, 1) {
                    render_mode = values[0].0 as u8;
                }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                // An array shows each of its strings; the others show the one
                // before the operator (`"` takes two numbers before it).
                let from = match operator {
                    b"TJ" => array_from.min(strings.len()),
                    _ => strings.len().saturating_sub(1),
                };
                let chosen = strings.split_off(from);
                strings.clear();
                array_from = 0;
                let codes = font.as_ref().and_then(|name| fonts.get(name)).cloned();

                for (position, (start, end)) in chosen.iter().copied().enumerate() {
                    // The number after this operand, before the next one, is a
                    // kerning adjustment in 1/1000 em applied to the pen. It is
                    // part of the run's advance, so the run's position cannot be
                    // computed from glyph widths alone.
                    let next_start = chosen
                        .get(position + 1)
                        .map(|(start, _)| *start)
                        .unwrap_or(index);
                    let between = &stream[end..next_start];
                    let first = between
                        .iter()
                        .position(|byte| !byte.is_ascii_whitespace())
                        .unwrap_or(between.len());
                    let kerning_after = parse_number(&between[first..])
                        .map(|(value, _)| -value / 1000.0 * font_size.unwrap_or(0.0))
                        .unwrap_or(0.0);
                    let (text, char_bytes, char_ends) =
                        decode_operand(&stream[start..end], codes.as_deref());
                    runs.push(TextRun {
                        // +1 skips the opening quote, so operand_start is the
                        // first byte of the operand body, and `char_bytes` ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â
                        // offsets within the body ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â are already relative to it.
                        operand_start: start + 1,
                        // The whole token, delimiters included, so a covered
                        // operand can be removed without leaving `()` behind.
                        operand_span: (start, end),
                        text,
                        char_bytes,
                        char_ends,
                        codes: codes.clone(),
                        hex: stream[start] == b'<',
                        array_id: index,
                        show: match operator {
                            b"Tj" => ShowOperator::Single,
                            b"TJ" => ShowOperator::Array,
                            _ => ShowOperator::NextLine,
                        },
                        // The state in effect when the run was shown: the
                        // positioning operators before it have been applied.
                        // Only the FIRST run after a positioning operator is
                        // "positioned before": a second operand under the same
                        // operator was shown at the pen the first left it at,
                        // not at an explicitly positioned site, so it must not
                        // fuse with an operand in a later operator.
                        matrix,
                        ctm,
                        font: font.clone(),
                        font_size,
                        positioned_before: positioned_since_show,
                        block,
                        kerning_after,
                        render_mode,
                        clip,
                    });
                    positioned_since_show = false;
                }
            }
            _ => {}
        }

        index = after;
    }

    (runs, images, positions)
}

/// Text runs only, for a stream whose fonts are not known.
#[cfg(test)]
fn collect_text_runs(stream: &[u8]) -> Vec<TextRun> {
    collect_content(stream, &BTreeMap::new(), &PageFonts::new()).0
}

/// The words on each page of `path`, with the x their first glyph starts at.
/// Used by the reversible round-trip test to check that a restore puts the
/// line geometry back. The extracted text can come back exactly while every
/// word after a tag stays at the REDACTED line's position, which is a visible
/// defect -- a gap, or an overlap -- that a text comparison cannot see.
#[cfg(test)]
pub(crate) fn page_word_positions(path: &Path) -> Result<Vec<Vec<(String, f32)>>> {
    let mut adapter = PdfAdapter::new(path)?;
    adapter.open()?;
    let pages = PdfAdapter::page_ids(&adapter.document);
    let mut out = Vec::with_capacity(pages.len());
    for index in 0..pages.len() {
        let page_number = index as u32 + 1;
        let metrics = adapter.font_metrics_of(page_number);
        let Some(raw) = adapter.page_streams.get(&page_number).cloned() else {
            out.push(Vec::new());
            continue;
        };
        let runs = adapter.text_runs(page_number, &raw);
        out.push(words_with_x(&runs, &metrics));
    }
    Ok(out)
}

/// The words in `runs` with the x their first glyph starts at.
///
/// A word's x is the pen position where its first non-space character is
/// drawn: the pen starts at a run's own matrix when the run was positioned,
/// otherwise it continues from the previous run in the same text object, and it
/// advances by the glyph widths. The kerning numbers BETWEEN operands are not
/// applied: the redaction drops the ones inside a value it replaces (a <=0.15pt
/// artifact of the WRITE, not of the restore), so including them would measure
/// the write's kerning handling rather than the line geometry this test is
/// about.
///
/// A word ends at a space or at the end of the line, NOT at a run boundary: a
/// generator splits a word across fragments (and a redaction splits the operand
/// it lands in), so `proposal` and `:` are two runs of one word and must be
/// measured as one.
#[cfg(test)]
fn words_with_x(runs: &[TextRun], metrics: &BTreeMap<String, FontMetrics>) -> Vec<(String, f32)> {
    let mut words: Vec<(String, f32)> = Vec::new();
    let mut word = String::new();
    let mut word_x = 0.0f32;
    let mut in_word = false;
    // The pen the previous run left: its x, text object and line.
    let mut pen: Option<(f32, usize, f32)> = None;
    for run in runs {
        let Some(matrix) = run.matrix else {
            continue;
        };
        let line_y = matrix[5];
        let continues = match pen {
            Some((_, block, y)) => {
                !run.positioned_before && block == run.block && (y - line_y).abs() <= 0.5
            }
            None => false,
        };
        let mut x = match pen {
            Some((x, _, _)) if continues => x,
            _ => matrix[4],
        };
        // A run on a different line ends the word the previous line left open,
        // so two lines are never joined.
        let same_line = match pen {
            Some((_, _, y)) => (y - line_y).abs() <= 0.5,
            None => true,
        };
        if !same_line && in_word {
            words.push((std::mem::take(&mut word), word_x));
            in_word = false;
        }
        for ch in run.text.chars() {
            if ch.is_whitespace() {
                if in_word {
                    words.push((std::mem::take(&mut word), word_x));
                    in_word = false;
                }
            } else {
                if !in_word {
                    in_word = true;
                    word_x = x;
                }
                word.push(ch);
            }
            x += text_width_resolved(
                &ch.to_string(),
                run.font.as_deref(),
                run.font_size,
                Some(metrics),
            )
            .unwrap_or(0.0);
        }
        pen = Some((x, run.block, line_y));
    }
    if in_word {
        words.push((word, word_x));
    }
    words
}

/// True when two runs are fragments of the same visual word.
///
/// A `TJ` array splits a line into fragments for kerning, separated only by a
/// spacing number: `[(G) 3 (u) -3 (ide)]`. That is one word, and inserting a
/// separator would hide it from every rule.
///
/// A generator also splits words across SEPARATELY positioned fragments, each
/// its own `BT` block with an absolute `Tm`:
///
/// ```text
/// BT 1 0 0 1 149.66 432.05 Tm [(proje)5(c)4(t )-381(p)] TJ
/// BT 1 0 0 1 196.49 432.05 Tm [(ropo)-6(sa)3(l )] TJ
/// ```
///
/// Both fragments sit on the same visual line (`432.05`) and both were
/// explicitly positioned, so together they draw one flowing line and the word
/// `proposal` spans their boundary. Joining them reconstructs it; leaving a
/// separator between them hid the word from every rule and it survived
/// redaction -- a real 19-page document leaked exactly this way.
///
/// Two runs shown back to back under one `BT` with no positioning operator
/// between them are different text objects the pen never moved between:
/// joining `(123-45-6789) Tj (Email: ...) Tj` produced `123-45-6789Email`,
/// where `\b` no longer matches after the `9` and the SSN escaped detection.
/// Those keep their separator.
fn runs_are_contiguous(previous: &TextRun, current: &TextRun) -> bool {
    if previous.array_id == current.array_id {
        return true;
    }

    let same_line = match (previous.matrix, current.matrix) {
        (Some(a), Some(b)) if previous.ctm == current.ctm => (a[5] - b[5]).abs() <= 0.5,
        // Under different CTMs the heights compare on the page.
        (Some(a), Some(b)) => {
            let height = |m: [f32; 6], ctm: [f32; 6]| m[4] * ctm[1] + m[5] * ctm[3] + ctm[5];
            (height(a, previous.ctm) - height(b, current.ctm)).abs() <= 0.5
        }
        _ => false,
    };
    same_line && current.positioned_before
}

/// The runs drawn in the same coordinate space as `ctm`. A form is drawn under
/// a CTM of its own, so its text shares no line with the text around it.
fn runs_in_space(runs: &[TextRun], ctm: [f32; 6]) -> Cow<'_, [TextRun]> {
    if runs.iter().all(|run| run.ctm == ctm) {
        return Cow::Borrowed(runs);
    }
    Cow::Owned(runs.iter().filter(|run| run.ctm == ctm).cloned().collect())
}

/// Join runs into one searchable string.
///
/// A separator is inserted between runs that are not contiguous, so a match
/// cannot span two separate text objects.
fn concat_runs(runs: &[TextRun]) -> String {
    let mut text = String::new();

    for (run_index, run) in runs.iter().enumerate() {
        if run_index > 0 && !runs_are_contiguous(&runs[run_index - 1], run) {
            text.push('\n');
        }
        text.push_str(&run.text);
    }

    text
}

/// The values that redaction removed from a page.
///
/// Recovered by comparing the page text before and after. Redaction only ever
/// substitutes text, so the values that disappeared are exactly the ones that
/// need blanking in the content stream.
///
/// A positional comparison is used where the two strings are the same length,
/// which is the common case. When they differ ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â a fixed tag such as
/// `[REDACTED]` has a constant length regardless of what it replaced ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â the
/// comparison falls back to a longest-common-subsequence diff, so the removed
/// values are still identified.
fn removed_values(page_text: &str, new_content: &str) -> Vec<String> {
    let old: Vec<char> = page_text.chars().collect();
    let new: Vec<char> = new_content.chars().collect();

    let mut values: Vec<String> = Vec::new();

    if old.len() == new.len() {
        let mut current = String::new();
        for (before, after) in old.iter().zip(new.iter()) {
            if before != after {
                current.push(*before);
            } else if !current.is_empty() {
                push_unique(&mut values, &current);
                current.clear();
            }
        }
        if !current.is_empty() {
            push_unique(&mut values, &current);
        }
        return values;
    }

    // Different lengths: walk both strings and collect the runs of `old` that
    // have no counterpart in `new`.
    let mut common = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = if old[i] == new[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }

    let mut current = String::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            if !current.is_empty() {
                push_unique(&mut values, &current);
                current.clear();
            }
            i += 1;
            j += 1;
        } else if common[i + 1][j] >= common[i][j + 1] {
            current.push(old[i]);
            i += 1;
        } else {
            j += 1;
        }
    }
    while i < old.len() {
        current.push(old[i]);
        i += 1;
    }
    if !current.is_empty() {
        push_unique(&mut values, &current);
    }

    values
}

/// Add `value` if it is not already present and is worth searching for.
fn push_unique(values: &mut Vec<String>, value: &str) {
    // A single character is too common to search for safely: blanking every
    // "a" in a document would destroy it. Two or more is specific enough to be
    // the value a rule matched.
    if value.chars().count() < 2 {
        return;
    }
    if !values.iter().any(|existing| existing == value) {
        values.push(value.to_string());
    }
}

/// Blank every occurrence of `value` across a page's text runs.
///
/// Returns the number of occurrences blanked.
///
/// The runs are concatenated exactly as the segment was, so a value split for
/// kerning across several operands is still found. The match is then mapped
/// back to operand offsets so only the covered bytes change, leaving every
/// operator, font reference and text matrix untouched.
fn blank_value(stream: &mut Vec<u8>, runs: &[TextRun], value: &str) -> usize {
    if value.is_empty() || runs.is_empty() {
        return 0;
    }

    let joined = concat_runs(runs);
    if joined.is_empty() {
        return 0;
    }

    // The character offset of each run's first character in the joined text.
    let run_offsets = run_char_offsets(runs);

    let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    let mut blanked = 0usize;
    let mut search_from = 0usize;

    while let Some(found) = joined[search_from..].find(value) {
        let byte_start = search_from + found;
        let byte_end = byte_start + value.len();

        // `find` returns a BYTE offset, but the run offsets are accumulated in
        // characters. The two disagree once the joined text holds a multi-byte
        // character, which a decoded byte >= 0x80 produces: a real document
        // carried such a byte a few characters before `Total`, and comparing a
        // byte offset with a character offset shifted the blanked range by
        // exactly that character, leaving the leading `T` in the output. The
        // character offset is what both sides must use.
        let start = joined[..byte_start].chars().count();
        let end = start + value.chars().count();

        for (run_index, run) in runs.iter().enumerate() {
            let run_from = run_offsets[run_index];
            let run_to = run_from + run.text.chars().count();

            let from = start.max(run_from);
            let to = end.min(run_to);
            if from >= to {
                continue;
            }

            // Offsets inside this run, in characters.
            let local_from = from - run_from;
            let local_to = to - run_from;

            // The byte offset of each character is recorded at decode time, so
            // an escaped character (two stream bytes, one character) does not
            // shift the rewrite.
            let Some(&first_byte) = run.char_bytes.get(local_from) else {
                continue;
            };
            let Some(&last_byte) = run.char_ends.get(local_to - 1) else {
                continue;
            };
            let byte_from = run.operand_start + first_byte;
            let byte_to = run.operand_start + last_byte;
            if byte_to > stream.len() || byte_from >= byte_to {
                continue;
            }

            // A space carries no information, so the character is genuinely
            // gone.
            edits.push((byte_from, byte_to, run.blanked(first_byte, last_byte)));
        }

        blanked += 1;
        search_from = byte_end;
    }

    // From the back, so the offsets still to come stay valid.
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.0));
    for (from, to, blanks) in edits {
        stream.splice(from..to, blanks);
    }

    blanked
}

/// Write `tag` at the one occurrence of the value spanning segment-text
/// offsets `[start, end)`, inside the operand the value was drawn with.
///
/// Returns the write the tag made: the splice and the reflow it causes.
/// `None` when the tag was not written.
///
/// The runs are concatenated exactly as the segment was, so the segment text
/// and the joined text are the same string. `start`/`end` arrive as BYTE
/// offsets into it -- the matcher reports byte offsets -- while the run
/// offsets are accumulated in characters. The two disagree once the text holds
/// a multi-byte character, which a decoded byte >= 0x80 produces, so the byte
/// offsets are converted to character indices before they are mapped into the
/// runs. The covered bytes are then located per operand: the first covered
/// operand carries the tag, and any further covered operands are blanked, so
/// the extracted text reads `ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦[REDACTED-NOUN-0001] requested fundingÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦` -- the
/// tag exactly where the value was, rendered with the operand's own font and
/// text matrix.
///
/// This is not an overlay: the original glyph codes are REPLACED in the
/// stream, so there is nothing left to extract, copy or search. Drawing the
/// tag on top of blanked bytes would be a visual overlay (the original text
/// remains in the stream under the tag), which the requirements forbid.
///
/// The caller applies one entry at a time, right to left: a tag is longer than
/// the value it replaced, so writing it shifts every later byte offset, and an
/// occurrence still to come must not be shifted by one already written.
/// Where a tag may be drawn.
///
/// `page_box` is `[left, bottom, right, top]`; `None` means no border or margin
/// check, which is what the unit tests and a stream with no page use.
/// `line_share` is how many tags share the occurrence's line: the room is
/// divided between them, so the total width the tags add on one line cannot
/// push the text after them into the page's margin. `line_gap` is the distance
/// to the nearest other baseline on the page, which bounds the tag's height.
/// `clip_right` is the right edge of the clip the line draws inside: a reflow
/// that moves the following `Tm`s past it makes them INVISIBLE, so it caps the
/// room whatever the page box and the justified edge allow.
#[derive(Debug, Clone, Copy)]
struct TagBounds {
    page_box: Option<[f32; 4]>,
    line_share: u32,
    line_gap: Option<f32>,
    clip_right: Option<f32>,
}

impl TagBounds {
    /// No page box, one tag on the line: the unit tests' case.
    #[cfg(test)]
    fn unbounded() -> Self {
        Self {
            page_box: None,
            line_share: 1,
            line_gap: None,
            clip_right: None,
        }
    }
}

/// [`write_tag_at`] with no page box: the convenience the unit tests use.
#[cfg(test)]
fn write_tag_at(
    stream: &mut Vec<u8>,
    runs: &[TextRun],
    start: usize,
    end: usize,
    tag: &str,
    metrics: Option<&BTreeMap<String, FontMetrics>>,
) -> Option<TagWrite> {
    write_tag_at_in(
        stream,
        runs,
        start,
        end,
        tag,
        metrics,
        TagBounds::unbounded(),
    )
}

/// [`write_tag_at`] with the bounds the label must stay inside.
fn write_tag_at_in(
    stream: &mut Vec<u8>,
    runs: &[TextRun],
    start: usize,
    end: usize,
    tag: &str,
    metrics: Option<&BTreeMap<String, FontMetrics>>,
    bounds: TagBounds,
) -> Option<TagWrite> {
    let TagBounds {
        page_box,
        line_share,
        line_gap,
        ..
    } = bounds;
    if start >= end || tag.is_empty() || runs.is_empty() {
        return None;
    }

    let joined = concat_runs(runs);
    if end > joined.len() || start > joined.len() {
        return None;
    }

    // Byte offset -> character index. The run offsets below are accumulated in
    // characters, so this is the conversion that keeps a multi-byte character
    // in the text from shifting the write.
    let start_char = joined[..start].chars().count();
    let end_char = joined[..end].chars().count();

    // The character offset of each run's first character in the joined text.
    let run_offsets = run_char_offsets(runs);

    // The covered byte range of every run the occurrence touches, with the run
    // index so a removal can reach that run's whole operand token. Runs are in
    // stream order, so the first is where the tag is written.
    let mut covered: Vec<(usize, usize, usize)> = Vec::new();
    for (run_index, run) in runs.iter().enumerate() {
        let run_from = run_offsets[run_index];
        let run_to = run_from + run.text.chars().count();

        let from = start_char.max(run_from);
        let to = end_char.min(run_to);
        if from >= to {
            continue;
        }

        let local_from = from - run_from;
        let local_to = to - run_from;

        // The byte offset of each character is recorded at decode time, so an
        // escaped character (two stream bytes, one character) does not shift
        // the rewrite.
        let Some(&first_byte) = run.char_bytes.get(local_from) else {
            continue;
        };
        let Some(&last_byte) = run.char_ends.get(local_to - 1) else {
            continue;
        };
        let byte_from = run.operand_start + first_byte;
        let byte_to = run.operand_start + last_byte;
        if byte_to > stream.len() || byte_from >= byte_to {
            continue;
        }
        covered.push((run_index, byte_from, byte_to));
    }

    let (first_index, byte_from, byte_to) = *covered.first()?;
    let last_index = covered.last().map(|entry| entry.0).unwrap_or(first_index);
    let first_run = runs.get(first_index)?;
    let peers = runs_in_space(runs, first_run.ctm);

    // Where the value began on its line: the label's left edge.
    let value_left = value_left_x(runs, &run_offsets, first_index, start_char, metrics);

    let value_text: String = joined
        .chars()
        .skip(start_char)
        .take(end_char - start_char)
        .collect();
    let fallback = fallback_for(first_run, tag, metrics);
    let tag_width = match &fallback {
        Some(resolution) => resolution.text_width(tag, first_run.font_size?),
        None => text_width_pt(tag, first_run.font.as_deref(), first_run.font_size, metrics),
    };
    let (value_width, tag_width) = match (
        text_width_pt(
            &value_text,
            first_run.font.as_deref(),
            first_run.font_size,
            metrics,
        ),
        tag_width,
    ) {
        (Some(value), Some(tag)) => (value, tag),
        _ => {
            // No widths are known, so the tag is written into the value's own
            // operand and its structure is left alone: only the value's bytes
            // change.
            let tag_bytes = match &first_run.codes {
                // The font cannot draw the tag and no other can be measured.
                Some(codes) if !codes.draws(tag) => Vec::new(),
                _ if first_run.hex => hex_digits(tag.as_bytes()).into_bytes(),
                _ => escape_pdf_string(tag).into_bytes(),
            };
            // The value's other pieces go too, from the back so the offsets
            // still to come stay valid.
            let mut splices = Vec::new();
            for &(run_index, from, to) in covered.iter().skip(1).rev() {
                let rest = rest_of_value(&runs[run_index], from, to);
                splices.push((from, to, rest.len() as isize - (to - from) as isize));
                stream.splice(from..to, rest);
            }
            let splice_delta = tag_bytes.len() as isize - (byte_to - byte_from) as isize;
            splices.push((byte_from, byte_to, splice_delta));
            stream.splice(byte_from..byte_to, tag_bytes);
            return Some(TagWrite {
                fallback: None,
                page_base_font: page_base_font_of(first_run, metrics),
                edits: splices,
                pieces: Vec::new(),
                line_y: 0.0,
                line_x: 0.0,
                ctm: first_run.ctm,
                line_font_size: None,
                operator_offset: first_run.array_id,
                delta: 0.0,
                refitted: false,
            });
        }
    };

    // A tag is always wider than the value it replaces, so it cannot be drawn
    // at full size without widening the line. Drawing it at the value's width
    // instead made it unreadable (a `total` label was drawn at 15% of the
    // line's size). It is therefore sized to the room the line can actually
    // give: it grows towards full size while the text that follows it still
    // fits inside the page, and is scaled down only when the line has nothing
    // to spare.
    //
    // The scaling is a FONT SIZE, not a horizontal `Tz` scale: a non-100 `Tz`
    // is itself a layout change the requirements forbid. The text that follows
    // a wider tag is moved right by exactly the width the tag added, bounded
    // by the room measured here, so nothing is pushed past the page border.
    let baseline = first_run.matrix.map(|matrix| matrix[5]);
    let (box_left, box_bottom, box_right, box_top) = match page_box {
        Some([left, bottom, right, top]) => (left, bottom, right, top),
        None => (
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::INFINITY,
        ),
    };

    // How much the line can give: the distance from the rightmost text on the
    // line to the limit, divided between the tags that share the line. An
    // unknown width means no room is assumed, so the tag fits the value and
    // nothing moves -- the previous, safe behaviour.
    //
    // The limit is the page's JUSTIFIED TEXT EDGE, not the page border and not
    // the widest a margin would allow (TRD section 29.1 item 4: "Keep a
    // justified line at its original width by redistributing word gaps").
    // Growing a tag past the text block's right edge -- the previous rule,
    // which allowed a line as far as 5% short of the page border -- widened a
    // justified running header by ~28 pt and left an uneven gap where the
    // text that followed the tag had been shifted: exactly the "unnecessary
    // spaces" a reader then sees. With the text edge as the limit, a line
    // that already reaches it gets no room at all -- its tag fits the value's
    // width and nothing on the line moves -- and a shorter line (a paragraph's
    // last line, a heading) may grow up to that same edge, so no line ever
    // leaves the text block.
    //
    // With no measurable text edge (a font with no /Widths), the fallback is
    // the page-box margin limit, and with no page box there is no limit. The
    // scale is clamped below, so an unbounded room cannot overflow.
    let justified_limit = match page_justified_right_edge(&peers, metrics) {
        Some(justified) => justified - TAG_RIGHT_MARGIN,
        None => match page_box {
            Some([left, _, right, _]) => right - (right - left) * TAG_MARGIN_FRACTION,
            None => f32::MAX,
        },
    };

    // A display-size line is exempt from the justified-edge rule (TRD section
    // 29.1 item 4 is about justified PARAGRAPHS). A heading's or a title's line
    // is not part of a justified block: growing its tag does not disturb any
    // alignment the reader perceives, while shrinking the tag to the value's
    // width on a 36 pt line produced a 5 pt unreadable label on a real title
    // page. A line whose font is at least TAG_DISPLAY_SIZE_FACTOR times the
    // page's modal body size is treated as display text and falls back to the
    // page-box margin limit.
    let is_display_size = display_size_line(&peers, first_run.font_size);
    let mut right_limit = if is_display_size {
        match page_box {
            Some([left, _, right, _]) => right - (right - left) * TAG_MARGIN_FRACTION,
            None => f32::MAX,
        }
    } else {
        justified_limit
    };

    // The clip the line draws inside caps the room absolutely: a reflow that
    // moves the following `Tm`s past the clip's right edge makes them
    // INVISIBLE, which is worse than a smaller tag. The real title page's
    // subtitle was clipped exactly this way -- the clip ended at 499.2 while
    // the tag pushed the line's tail to 505.
    if let Some(clip_right) = bounds.clip_right {
        right_limit = right_limit.min(clip_right - TAG_RIGHT_MARGIN);
    }
    // The room a line gives a tag: from the rightmost text on it to `limit`,
    // divided between the tags that share the line. Extracted so the
    // legibility floor below re-measures against a different limit instead of
    // repeating this arithmetic.
    let room_for = |limit: f32| -> f32 {
        match baseline {
            Some(line_y) => line_right_extent(&peers, line_y, metrics)
                .map(|right| (limit - right - TAG_RIGHT_MARGIN).max(0.0) / line_share.max(1) as f32)
                .unwrap_or(0.0),
            None => 0.0,
        }
    };
    let room = room_for(right_limit);

    let mut scale = if value_width > 0.0 && tag_width > 0.0 {
        (value_width + room) / tag_width
    } else {
        1.0
    };

    // Legibility floor (TRD section 29.1). A tag fitted to the justified edge can land far
    // below legibility: a 12 pt line whose value is a seventh of its tag's
    // width fits at 0.15, which is 1.85 pt. Measured on the reference
    // document, 53 of the 60 tags rendered below 6 pt for exactly this reason.
    //
    // When -- and only when -- the line is not display-size and the tag would
    // be drawn below TAG_MIN_LEGIBLE_PT, TRD section 29.1 item 4's second clause
    // is used instead of its first: the tag may grow into the right margin, up
    // to the page-box margin limit, so it reaches the floor. The limit is
    // still capped by the line's clip, and the absolute page borders applied
    // below still win, so a tag the border blocks stays below the floor. A tag
    // already at or above the floor is left exactly as it was, which keeps
    // every legible line byte-identical.
    if !is_display_size {
        if let (Some(size), Some([left, _, right, _])) = (first_run.font_size, page_box) {
            if size > 0.0 && scale * size < TAG_MIN_LEGIBLE_PT {
                let mut margin_limit = right - (right - left) * TAG_MARGIN_FRACTION;
                if let Some(clip_right) = bounds.clip_right {
                    margin_limit = margin_limit.min(clip_right - TAG_RIGHT_MARGIN);
                }
                if value_width > 0.0 && tag_width > 0.0 {
                    let raised = (value_width + room_for(margin_limit)) / tag_width;
                    // Toward 6 pt, never past what the margin room allows, and
                    // never smaller than the justified-edge fit.
                    let target = (TAG_MIN_LEGIBLE_PT / size).min(raised);
                    if target > scale {
                        scale = target;
                    }
                }
            }
        }
    }

    // The label must also fit inside the vertical box the value's OWN font
    // would have occupied.
    //
    // A fallback font draws taller than the font it replaces: readers apply an
    // ascent of 1053 and a descent of 281 (per 1000 em) to Times-Roman, where
    // Times New Roman's own descriptor says 891 and 216. Drawn at the same
    // size, a tag is therefore ~20% taller than the text it replaced and spills
    // onto the line above -- a real page had a tag overlapping the line above
    // it by 1.4pt.
    //
    // The source line did not overlap its neighbours, so anything that fits
    // inside the source line's box cannot either. The scale is a pure ratio of
    // the two fonts' metrics, so the font size cancels out.
    if let Some(resolution) = &fallback {
        let source = metrics
            .and_then(|metrics| first_run.font.as_deref().and_then(|name| metrics.get(name)));
        if let Some(source) = source {
            let (tag_ascent, tag_descent) = resolution.vertical_metrics();
            let tag_ascent = tag_ascent / 1000.0;
            let tag_descent = tag_descent / 1000.0;
            if tag_ascent > 0.0 && source.ascent > 0.0 {
                scale = scale.min(source.ascent / tag_ascent);
            }
            if tag_descent > 0.0 && source.descent > 0.0 {
                scale = scale.min(source.descent / tag_descent);
            }
        }
    }

    // The label must also fit between the baselines around it. A drawn run's
    // box is about one em tall (the fallback font's own ascent plus descent
    // when one is used), so a tag taller than the gap between its line and the
    // next spills onto the neighbouring line. This is the fallback for a page
    // whose font metrics could not be read, where the exact test above cannot
    // run (TRD section 29.1).
    if let (Some(gap), Some(size)) = (line_gap, first_run.font_size) {
        let box_factor = match &fallback {
            Some(resolution) => {
                let (ascent, descent) = resolution.vertical_metrics();
                (ascent + descent) / 1000.0
            }
            None => TAG_BOX_FACTOR,
        };
        if box_factor > 0.0 && size > 0.0 {
            scale = scale.min(gap * TAG_BOX_MARGIN / (box_factor * size));
        }
    }

    // The readability floor, then the absolute page borders below: a border
    // always wins over a legibility preference.
    //
    // This floor is a RATIO, not a size, and that is a known limitation: a
    // 12 pt line whose value is a seventh of its tag's width fits at 0.15,
    // which is 1.85 pt. Measured on the reference document, 53 of the 60 tags
    // rendered below 6 pt for exactly this reason (see the session report).
    // Raising it to an absolute minimum was tried and reverted: it widens the
    // tag past the room the line has, which re-flows justified lines and
    // breaks the width guarantee in TRD section 29.1 item 4. Resolving the two
    // requirements against each other is a decision, not a patch.
    scale = scale.clamp(0.05, 1.0);

    // The label must not cross any of the page's borders (TRD section 29.1).
    // These limits are ABSOLUTE, so they are applied after the readability
    // floor above: a border always wins over a legibility preference. Applying
    // the floor last (as an earlier version did) could re-widen a tag past the
    // border the clamp had just enforced.
    if let (Some(left_x), Some(baseline), Some(size)) = (value_left, baseline, first_run.font_size)
    {
        if tag_width > 0.0 && left_x + tag_width * scale > box_right {
            scale = ((box_right - left_x).max(0.0) / tag_width).min(scale);
        }
        if let Some(resolution) = &fallback {
            let (ascent, descent) = resolution.vertical_metrics();
            let ascent = ascent / 1000.0 * size;
            let descent = descent / 1000.0 * size;
            if ascent > 0.0 && baseline + ascent * scale > box_top {
                scale = ((box_top - baseline).max(0.0) / ascent).min(scale);
            }
            if descent > 0.0 && baseline - descent * scale < box_bottom {
                scale = ((baseline - box_bottom).max(0.0) / descent).min(scale);
            }
        }
    }

    // A value that began left of the page would put the label outside it; the
    // label is shifted to the border so the label itself stays inside.
    let shift_x = match value_left {
        Some(left_x) if left_x < box_left => box_left - left_x,
        _ => 0.0,
    };
    let scaled = scale < 1.0;
    // Every tag changes the line's spacing or font size relative to the value
    // it replaced, so every line that receives a tag is reported as adjusted,
    // once, however many tags it carries (TRD section 70).
    let refitted = true;

    // The operators that draw the tag, ending with the page's own font and
    // size restored so whatever follows is drawn exactly as before.
    let original = first_run.font.as_deref().unwrap_or_default();
    let tag_ops = match &fallback {
        Some(resolution) => {
            let tag_size = format_point(first_run.font_size.unwrap_or(0.0) * scale);
            let original_size = first_run.font_size.map(format_point).unwrap_or_default();
            format!(
                "/{} {tag_size} Tf ({}) Tj /{original} {original_size} Tf",
                resolution.resource(),
                escape_pdf_string(tag)
            )
        }
        None => {
            let tag_size = format_point(first_run.font_size.unwrap_or(0.0) * scale);
            let original_size = first_run.font_size.map(format_point).unwrap_or_default();
            if scaled && first_run.font_size.is_some() {
                format!(
                    "/{original} {tag_size} Tf ({}) Tj /{original} {original_size} Tf",
                    escape_pdf_string(tag)
                )
            } else {
                format!("({}) Tj", escape_pdf_string(tag))
            }
        }
    };
    // A left-border shift moves the pen for the tag and puts it back, so the
    // text that follows is unaffected.
    let tag_draw = if shift_x.abs() > 0.01 {
        format!(
            "{} 0 Td {tag_ops} {} 0 Td",
            format_point(shift_x),
            format_point(-shift_x)
        )
    } else {
        tag_ops
    };

    // Each edit replaces the value's own bytes and nothing else: it closes the
    // operand, draws the tag, and opens the operand again. The text around the
    // value is never rewritten, so its codes keep their font's encoding, and a
    // second value in the same operand, whose tag may already be written, is
    // left as it is. An operand the value fills from its first byte or to its
    // last is dropped on that side, so no empty `()` remains.
    let last_run = &runs[last_index];
    let last_to = covered.last().map_or(byte_to, |entry| entry.2);
    let open = |run: &TextRun| if run.hex { "<" } else { "(" };
    let close = |run: &TextRun| if run.hex { ">" } else { ")" };
    let starts_operand = byte_from == first_run.operand_start;
    let ends_at = |run: &TextRun, to: usize| to + 1 == run.operand_span.1;
    let edit_from = if starts_operand {
        first_run.operand_span.0
    } else {
        byte_from
    };
    let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    let mut pieces: Vec<(usize, f32)> = Vec::new();
    if first_run.show == ShowOperator::Array {
        // The edit covers everything from the value's first operand to its
        // last, INCLUDING the kerning numbers between them. Removing the
        // operands alone left those numbers in the array, where adjacent ones
        // merged into different values and the text after the tag was drawn
        // tens of points out of place.
        //
        // The reopened `[` is always closed by the original array's own `]`.
        let mut head = String::new();
        if !starts_operand {
            head.push_str(close(first_run));
        }
        head.push_str(&format!("] TJ {tag_draw} ["));
        let edit_to = if ends_at(last_run, last_to) {
            last_run.operand_span.1
        } else {
            head.push_str(open(last_run));
            last_to
        };
        edits.push((edit_from, edit_to, head.into_bytes()));
    } else {
        // A standalone operator has no array to close. A blank keeps each
        // literal operand non-empty; an empty hex string is as good.
        let empty = |run: &TextRun| {
            let blank = if run.hex { Vec::new() } else { run.blanks(1) };
            [open(run).as_bytes(), &blank, close(run).as_bytes()].concat()
        };
        let mut head = if starts_operand {
            empty(first_run)
        } else {
            close(first_run).as_bytes().to_vec()
        };
        head.extend_from_slice(format!(" Tj {tag_draw} ").as_bytes());
        let edit_to = if ends_at(first_run, byte_to) {
            head.extend_from_slice(&empty(first_run));
            first_run.operand_span.1
        } else {
            head.extend_from_slice(open(first_run).as_bytes());
            byte_to
        };
        edits.push((edit_from, edit_to, head));
        // The rest of a value that runs on into later operators is removed
        // where it stands, and the text after it there takes its place.
        for &(run_index, from, to) in covered.iter().skip(1) {
            let run = &runs[run_index];
            edits.push((from, to, rest_of_value(run, from, to)));
        }
        // Each piece took up the distance to the next one, not the width of
        // its characters: Chrome places kerned pairs such as `11` itself.
        let line_scale = first_run.matrix.map_or(0.0, |matrix| matrix[0]);
        let line_of = |run: &TextRun| run.matrix.map(|matrix| matrix[5]);
        let left = |k: usize| match k {
            0 => value_left,
            _ => run_left_x(runs, covered[k].0, metrics),
        };
        for (k, &(run_index, _, _)) in covered.iter().enumerate() {
            let run = &runs[run_index];
            let next = covered.get(k + 1).and_then(|&(next_index, _, _)| {
                let same_line = line_of(&runs[next_index]) == line_of(run);
                let step = left(k + 1)? - left(k)?;
                (same_line && step >= 0.0).then_some(step)
            });
            let from = start_char.max(run_offsets[run_index]);
            let to = end_char.min(run_offsets[run_index] + run.text.chars().count());
            let piece: String = joined.chars().skip(from).take(to - from).collect();
            let width = next.unwrap_or_else(|| {
                text_width_pt(&piece, run.font.as_deref(), run.font_size, metrics).unwrap_or(0.0)
                    * line_scale
            });
            pieces.push((run.array_id, width));
        }
    }

    edits.sort_by_key(|(from, _, _)| std::cmp::Reverse(*from));
    let mut splices: Vec<(usize, usize, isize)> = Vec::new();
    for (from, to, replacement) in edits {
        if to > stream.len() || from >= to {
            continue;
        }
        splices.push((from, to, replacement.len() as isize - (to - from) as isize));
        stream.splice(from..to, replacement);
    }

    Some(TagWrite {
        page_base_font: page_base_font_of(first_run, metrics),
        fallback: fallback
            .map(|resolution| (resolution.resource(), resolution.base_font().to_string())),
        edits: splices,
        // The line the value was on, from the operand's own matrix. An
        // unknown matrix leaves the following text where it was.
        line_y: first_run.matrix.map(|m| m[5]).unwrap_or(0.0),
        line_x: first_run.matrix.map(|m| m[4]).unwrap_or(0.0),
        ctm: first_run.ctm,
        line_font_size: first_run.font_size,
        operator_offset: first_run.array_id,
        // The width the tag adds on the line. The text that follows it in the
        // same operand moves by this automatically, and the later `Tm`s on the
        // line are moved to match, so no glyph sits on top of another. Bounded
        // by the room measured above, so the move stays inside the page.
        // Widths are in text space; the matrix scales them to the line's.
        delta: first_run.matrix.map_or(0.0, |matrix| {
            let replaced = pieces
                .first()
                .map_or(value_width * matrix[0], |(_, width)| *width);
            tag_width * scale * matrix[0] - replaced
        }),
        pieces: pieces
            .iter()
            .skip(1)
            .map(|&(offset, width)| (offset, -width))
            .collect(),
        refitted,
    })
}

/// What is left of the piece of a value at `from..to` of the stream, in an
/// operand after the one its tag was written into: nothing, or one blank where
/// a literal operand would otherwise be empty.
fn rest_of_value(run: &TextRun, from: usize, to: usize) -> Vec<u8> {
    if !run.hex && from == run.operand_start && to + 1 == run.operand_span.1 {
        run.blanks(1)
    } else {
        Vec::new()
    }
}

/// The character offset of each run's first character in the joined text.
///
/// The separator `concat_runs` inserts between non-contiguous runs is counted,
/// so an offset here is an offset into the same string the engine matched
/// against.
fn run_char_offsets(runs: &[TextRun]) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(runs.len());
    let mut cursor = 0usize;
    for (index, run) in runs.iter().enumerate() {
        if index > 0 && !runs_are_contiguous(&runs[index - 1], run) {
            cursor += 1; // the separator
        }
        offsets.push(cursor);
        cursor += run.text.chars().count();
    }
    offsets
}

/// The x, in the page's coordinate space, where the value began.
///
/// The label is drawn exactly where the value was, so this is the label's left
/// edge. It is the containing run's own x plus the advance of everything
/// before the value on the line.
///
/// A run that was explicitly positioned (`Tm`/`Td` right before it) starts at
/// its own matrix x, so nothing before it accumulates. A run shown at the pen
/// the previous run left it at shares one text matrix with the runs before it
/// on the line, so their advances must be added: that is the common case for a
/// generator that emits one `TJ` per line, where the value sits after several
/// kerning fragments of the same array.
///
/// `None` when a width is unknown, so no border check is attempted rather than
/// one made on a guessed position.
fn run_left_x(
    runs: &[TextRun],
    index: usize,
    metrics: Option<&BTreeMap<String, FontMetrics>>,
) -> Option<f32> {
    let run = runs.get(index)?;
    let base = run.matrix?[4];

    // A run that was explicitly positioned starts at its own matrix. A run
    // shown at the pen the previous run left it at shares one text matrix with
    // the runs before it in the same text object, so their advances add.
    let mut advance = 0.0f32;
    if !run.positioned_before {
        for (other_index, other) in runs.iter().enumerate() {
            if other_index >= index {
                break;
            }
            if other.block != run.block {
                continue;
            }
            let same_line = match (other.matrix, run.matrix) {
                (Some(a), Some(b)) => (a[5] - b[5]).abs() <= 0.5,
                _ => false,
            };
            if !same_line {
                continue;
            }
            advance +=
                text_width_resolved(&other.text, other.font.as_deref(), other.font_size, metrics)?
                    + other.kerning_after;
        }
    }

    Some(base + advance)
}

/// The x, in the page's coordinate space, where the value began.
///
/// The label is drawn exactly where the value was, so this is the label's left
/// edge: the containing run's own x plus the advance of everything before the
/// value on the line.
///
/// `None` when a width is unknown, so no border check is attempted rather than
/// one made on a guessed position.
fn value_left_x(
    runs: &[TextRun],
    run_offsets: &[usize],
    first_index: usize,
    start_char: usize,
    metrics: Option<&BTreeMap<String, FontMetrics>>,
) -> Option<f32> {
    let first = runs.get(first_index)?;
    let base = run_left_x(runs, first_index, metrics)?;

    let local = start_char.saturating_sub(run_offsets[first_index]);
    let prefix: String = first.text.chars().take(local).collect();
    let advance = text_width_resolved(&prefix, first.font.as_deref(), first.font_size, metrics)?;

    Some(base + advance)
}

/// A drawn run's box is about this many em tall when the font metrics are
/// unknown, so a tag's height can still be bounded. It is the larger of the two
/// standard fonts' reader-applied figures (Helvetica: 1.075 + 0.299).
const TAG_BOX_FACTOR: f32 = 1.38;
/// How much of the gap between two baselines a tag may occupy.
const TAG_BOX_MARGIN: f32 = 0.9;
/// The clearance kept between the page's own text and the widest a replacement
/// may make a line, in points.
const TAG_RIGHT_MARGIN: f32 = 0.5;
/// The fraction of the page width a replacement must leave as a right margin.
///
/// TRD section 29.1 names a "margin limit": a replacement may not push text
/// into the page's margin. Five per cent of an A4 page is about 30 pt, which is
/// the margin the expected output keeps, and it is proportional so the rule
/// holds on any page size.
const TAG_MARGIN_FRACTION: f32 = 0.05;

/// A line drawn at this multiple of the page's modal body size is display
/// text -- a title or a heading -- and is exempt from the justified-edge rule.
///
/// The real title page draws its title at 36 pt against an 11.04 pt body, a
/// factor of 3.3; a document's largest sub-heading is usually 1.5x. Three
/// keeps both sides apart with room.
const TAG_DISPLAY_SIZE_FACTOR: f32 = 3.0;

/// Minimum legible tag size in points. Tags drawn below this size are
/// considered unreadable; the legibility floor raises them to at least this
/// size unless the page border or clip prevents it.
const TAG_MIN_LEGIBLE_PT: f32 = 6.0;

/// Whether a run's line is display-size text (TRD section 29.1 item 4 applies
/// to justified paragraphs, not to titles).
///
/// The page's modal (most common) font size is the body size: every rule is
/// compared against what the page mostly draws, so a one-off superscript or a
/// one-off large line cannot shift the baseline. `None` when no size is known,
/// which makes nothing display-size -- the conservative reading.
fn display_size_line(runs: &[TextRun], run_size: Option<f32>) -> bool {
    let Some(run_size) = run_size else {
        return false;
    };
    let mut sizes: BTreeMap<u32, usize> = BTreeMap::new();
    for run in runs {
        if let Some(size) = run.font_size {
            // Bucketed at 0.1pt so float noise cannot split one size.
            *sizes.entry((size * 10.0).round() as u32).or_insert(0) += 1;
        }
    }
    let Some((modal_bucket, _)) = sizes.iter().max_by_key(|(_, count)| **count) else {
        return false;
    };
    let modal = *modal_bucket as f32 / 10.0;
    modal > 0.0 && run_size >= modal * TAG_DISPLAY_SIZE_FACTOR
}

/// The x of the page's justified right edge: the rightmost point any text on
/// the page reaches.
///
/// TRD section 29.1 item 4: a justified line keeps its original width. A tag on
/// a line that already reaches this edge therefore gets no room to grow --
/// growing it pushes the line past the justified margin and shifts the text
/// that follows it, which is what an even paragraph stops being. A shorter
/// line may grow up to this same edge, which keeps every line inside the text
/// block instead of letting it run into the page margin.
///
/// `None` when no run's position and width are both known, in which case the
/// caller falls back to the page-box margin limit. Runs whose position or
/// width cannot be measured are skipped rather than failing the whole page:
/// an understated edge only means less room, never a line pushed past where
/// text actually ends.
fn page_justified_right_edge(
    runs: &[TextRun],
    metrics: Option<&BTreeMap<String, FontMetrics>>,
) -> Option<f32> {
    let mut right: Option<f32> = None;
    for (index, run) in runs.iter().enumerate() {
        if run.matrix.is_none() {
            continue;
        }
        let Some(left) = run_left_x(runs, index, metrics) else {
            continue;
        };
        let Some(width) =
            text_width_resolved(&run.text, run.font.as_deref(), run.font_size, metrics)
        else {
            continue;
        };
        let end = left + width;
        right = Some(right.map_or(end, |current: f32| current.max(end)));
    }
    right
}

/// The baseline an occurrence starts on and the CTM it is under, so tags that
/// share a line can be grouped and a tag's height can be bounded. `None` when
/// the occurrence's position is unknown.
fn line_of(
    runs: &[TextRun],
    run_offsets: &[usize],
    joined: &str,
    start: usize,
) -> Option<(f32, [f32; 6])> {
    if start > joined.len() {
        return None;
    }
    let start_char = joined[..start].chars().count();
    for (index, run) in runs.iter().enumerate() {
        let from = run_offsets[index];
        let to = from + run.text.chars().count();
        if start_char >= from && start_char < to {
            return run.matrix.map(|matrix| (matrix[5], run.ctm));
        }
    }
    None
}

/// The distance from `line_y` to the nearest other baseline on the page.
///
/// A tag is drawn inline, so it cannot be taller than the space its line has:
/// a tag taller than the gap spills onto the line above or below, which is what
/// a reader sees as characters running off the line. `None` when the page has
/// only one baseline, in which case nothing constrains the height.
fn nearest_line_gap(runs: &[TextRun], line_y: f32) -> Option<f32> {
    let mut nearest: Option<f32> = None;
    for run in runs {
        // A run that draws no glyphs defines no line a tag could spill onto.
        // Converter output scatters invisible space runs down a page; one
        // ~9.5 pt from a 36 pt title's baseline capped the title's tag at
        // 6 pt although nothing visible sits there.
        if run.text.trim().is_empty() {
            continue;
        }
        let Some(matrix) = run.matrix else {
            continue;
        };
        let distance = (matrix[5] - line_y).abs();
        if distance <= 0.5 {
            continue;
        }
        nearest = Some(nearest.map_or(distance, |current: f32| current.min(distance)));
    }
    nearest
}

/// The x of the rightmost point of the text drawn on one baseline.
///
/// Used to size a tag: a tag may grow into the room between the line's own
/// right edge and the page border, because the text that follows it is moved
/// right by exactly the width the tag added. If that move would pass the
/// border the tag is scaled down instead, so measuring the room first is what
/// keeps the re-flow inside the page.
///
/// `None` when a width is unknown, which makes the caller assume no room.
fn line_right_extent(
    runs: &[TextRun],
    line_y: f32,
    metrics: Option<&BTreeMap<String, FontMetrics>>,
) -> Option<f32> {
    let mut right: Option<f32> = None;
    for (index, run) in runs.iter().enumerate() {
        let Some(matrix) = run.matrix else {
            continue;
        };
        // The same tolerant line test the re-flow uses. A superscript is drawn
        // a little above the baseline but belongs to the line, so excluding it
        // would under-state the line's right edge and let a tag grow past the
        // border.
        let tolerance = run.font_size.map(|size| size * 0.5 + 0.5).unwrap_or(0.5);
        if (matrix[5] - line_y).abs() > tolerance {
            continue;
        }
        let left = run_left_x(runs, index, metrics)?;
        let width = text_width_resolved(&run.text, run.font.as_deref(), run.font_size, metrics)?;
        let end = left + width;
        right = Some(right.map_or(end, |current: f32| current.max(end)));
    }
    right
}

/// The width of `text` in points, drawn with `font` at `font_size`.
///
/// `None` when any of the three is unknown: a font with no `/Widths`, a run
/// shown before any `Tf`, or a page whose resources name no such font.
fn text_width_pt(
    text: &str,
    font: Option<&str>,
    font_size: Option<f32>,
    metrics: Option<&BTreeMap<String, FontMetrics>>,
) -> Option<f32> {
    let metrics = metrics?;
    let name = font?;
    let size = font_size?;
    let font_metrics = metrics.get(name)?;
    Some(font_metrics.text_width(text) / 1000.0 * size)
}

/// The width of `text` in points, resolving a fallback resource too.
///
/// A tag is drawn in a fallback font when the page's own font cannot draw it,
/// and a second tag on the same line must measure the first to know where it
/// starts, so the fallback fonts' widths are needed as well as the page's.
/// Both kinds of fallback are resolved: a system font by its PostScript name,
/// a standard-14 font by its resource name.
fn text_width_resolved(
    text: &str,
    font: Option<&str>,
    font_size: Option<f32>,
    metrics: Option<&BTreeMap<String, FontMetrics>>,
) -> Option<f32> {
    // An empty operand is zero-width in every font: a tag run measured at its
    // own start (a zero-length prefix) must not require the tag's font to
    // resolve, or a tag written in a fallback resource could never be located
    // on its line.
    if text.is_empty() {
        return Some(0.0);
    }
    if let Some(width) = text_width_pt(text, font, font_size, metrics) {
        return Some(width);
    }
    let resource = font?;
    // A standard-14 fallback font's dictionary entry carries no `/Widths`,
    // so its width comes from the built-in table. A system font's entry does
    // carry `/Widths` (written by `add_fallback_fonts`), so it resolves
    // through the ordinary metrics path above.
    if FALLBACK_FONTS.iter().all(|font| font.resource != resource) {
        return None;
    }
    let fallback = FALLBACK_FONTS
        .iter()
        .find(|font| font.resource == resource)?;
    Some(fallback.text_width(text)? / 1000.0 * font_size?)
}

/// The byte offset where the `Tf` operator immediately before `operand_start`
/// begins, when nothing but whitespace separates them.
///
/// A tag is written with the page's font switched to a standard font around it
/// (`/RdxTimes 5.7 Tf (TAG) Tj /F2 36 Tf`). Restoring the value must remove
/// that switch, or the value would be drawn in the standard font at the tag's
/// size instead of the page's own. `None` when the operand is not preceded
/// directly by a font switch, which is the case for a tag drawn in the page's
/// own font.
fn preceding_font_switch(stream: &[u8], operand_start: usize) -> Option<usize> {
    if operand_start == 0 || operand_start > stream.len() {
        return None;
    }
    // Skip whitespace, then the operand's opening quote when the caller passed
    // the token start rather than the body start, then whitespace again.
    let mut end = operand_start;
    while end > 0 && stream[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if end > 0 && stream[end - 1] == b'(' {
        end -= 1;
        while end > 0 && stream[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
    }
    if end < 2 || &stream[end - 2..end] != b"Tf" {
        return None;
    }
    // Walk back over `<size> <name>`, in that order.
    let mut cursor = end - 2;
    while cursor > 0 && stream[cursor - 1].is_ascii_whitespace() {
        cursor -= 1;
    }
    while cursor > 0
        && (stream[cursor - 1].is_ascii_digit()
            || stream[cursor - 1] == b'.'
            || stream[cursor - 1] == b'-')
    {
        cursor -= 1;
    }
    while cursor > 0 && stream[cursor - 1].is_ascii_whitespace() {
        cursor -= 1;
    }
    while cursor > 0 && is_font_name_byte(stream[cursor - 1]) {
        cursor -= 1;
    }
    if cursor > 0 && stream[cursor - 1] == b'/' {
        Some(cursor - 1)
    } else {
        None
    }
}

/// Whether `byte` may appear in a font resource name.
///
/// The resources here are alphanumeric (`F2`, `RdxCambria2ACC3456`), but a
/// subset name carries `+` (`ABCDEE+Cambria`), a family may carry `-` or `.`,
/// and Adobe writes `C2_0`, so those are allowed too.
fn is_font_name_byte(byte: u8) -> bool {
    is_name_byte(byte) || matches!(byte, b'+' | b'-' | b'.' | b'_' | b'#')
}

/// The font resource and size named by the `Tf` operator starting at `offset`,
/// which must point at the `/` of the resource name.
fn font_at_offset(stream: &[u8], offset: usize) -> Option<(String, f32)> {
    if stream.get(offset) != Some(&b'/') {
        return None;
    }
    let mut cursor = offset + 1;
    let name_start = cursor;
    while cursor < stream.len() && is_font_name_byte(stream[cursor]) {
        cursor += 1;
    }
    if cursor == name_start {
        return None;
    }
    let name = String::from_utf8(stream[name_start..cursor].to_vec()).ok()?;
    while cursor < stream.len() && stream[cursor].is_ascii_whitespace() {
        cursor += 1;
    }
    let size_start = cursor;
    while cursor < stream.len()
        && (stream[cursor].is_ascii_digit() || stream[cursor] == b'.' || stream[cursor] == b'-')
    {
        cursor += 1;
    }
    if cursor == size_start {
        return None;
    }
    let size: f32 = std::str::from_utf8(&stream[size_start..cursor])
        .ok()?
        .parse()
        .ok()?;
    while cursor < stream.len() && stream[cursor].is_ascii_whitespace() {
        cursor += 1;
    }
    if stream.get(cursor..cursor + 2) != Some(&b"Tf"[..]) {
        return None;
    }
    Some((name, size))
}

/// The font resource and size in effect at `offset`: the nearest `Tf` before
/// it, parsed from its own operands.
fn nearest_font_before(stream: &[u8], offset: usize) -> Option<(String, f32)> {
    let limit = offset.min(stream.len());
    let mut end = limit;
    while end >= 2 {
        if &stream[end - 2..end] == b"Tf"
            && (end < 3 || !is_name_byte(stream[end - 3]))
            && (end >= stream.len() || !is_name_byte(stream[end]))
        {
            if let Some(font) = font_operand_before(stream, end) {
                return Some(font);
            }
        }
        end -= 1;
    }
    None
}

/// The `<resource> <size>` operands of the `Tf` operator that ends at
/// `tf_end`, in that order.
fn font_operand_before(stream: &[u8], tf_end: usize) -> Option<(String, f32)> {
    if tf_end < 2 || &stream[tf_end - 2..tf_end] != b"Tf" {
        return None;
    }
    let mut cursor = tf_end - 2;
    while cursor > 0 && stream[cursor - 1].is_ascii_whitespace() {
        cursor -= 1;
    }
    let size_end = cursor;
    while cursor > 0
        && (stream[cursor - 1].is_ascii_digit()
            || stream[cursor - 1] == b'.'
            || stream[cursor - 1] == b'-')
    {
        cursor -= 1;
    }
    if cursor == size_end {
        return None;
    }
    let size: f32 = std::str::from_utf8(&stream[cursor..size_end])
        .ok()?
        .parse()
        .ok()?;
    while cursor > 0 && stream[cursor - 1].is_ascii_whitespace() {
        cursor -= 1;
    }
    let name_end = cursor;
    while cursor > 0 && is_font_name_byte(stream[cursor - 1]) {
        cursor -= 1;
    }
    if cursor == name_end || cursor == 0 || stream[cursor - 1] != b'/' {
        return None;
    }
    let name = String::from_utf8(stream[cursor..name_end].to_vec()).ok()?;
    Some((name, size))
}

/// Format a coordinate the way PDF numbers are written: page precision, no
/// trailing zeros.
fn format_point(value: f32) -> String {
    let rounded = (value * 10000.0).round() / 10000.0;
    format!("{rounded}")
}

/// Move the text that follows each written tag.
///
/// A tag is written inline, so text after it in the SAME operand follows it
/// automatically. Text after it on the same line but in a LATER operator is
/// drawn at its own position: left there, the tag would overlap it or leave a
/// gap exactly as wide as the removed value, which tells a reader how long the
/// value was.
///
/// The positions were read before the stream was rewritten, so each one is
/// relocated by the splices that happened before it.
fn reflow_line_starts(
    stream: &mut Vec<u8>,
    positions: &[LinePosition],
    writes: &[TagWrite],
) -> usize {
    let shifts: Vec<LineShift> = writes
        .iter()
        .flat_map(|write| {
            std::iter::once((write.operator_offset, write.delta))
                .chain(write.pieces.iter().copied())
                .filter(|(_, delta)| *delta != 0.0)
                .map(|(operator_offset, delta)| LineShift {
                    operator_offset,
                    line_y: write.line_y,
                    line_x: write.line_x,
                    ctm: write.ctm,
                    line_font_size: write.line_font_size,
                    delta,
                })
        })
        .collect();
    // An operator the write CONSUMED is skipped: a value that spans two text
    // objects covers the operators between them, and their bytes no longer
    // exist. Relocating one wrote the line's new x into whatever the rewritten
    // operators put at that byte position -- `173.162TJ` on a real page.
    let consumed: Vec<(usize, usize)> = writes
        .iter()
        .flat_map(|write| write.edits.iter().map(|&(from, to, _)| (from, to)))
        .collect();

    let mut moved = 0usize;
    for (start, end, text) in reposition(positions, &shifts, &consumed).into_iter().rev() {
        // Every splice at or before the position shifted it.
        let shift: isize = writes
            .iter()
            .flat_map(|write| write.edits.iter())
            .filter(|(from, _, _)| *from <= start)
            .map(|&(_, _, delta)| delta)
            .sum();
        let current_start = start as isize + shift;
        let current_end = end as isize + shift;
        if current_start < 0 || current_end > stream.len() as isize {
            continue;
        }
        stream.splice(
            current_start as usize..current_end as usize,
            text.into_bytes(),
        );
        moved += 1;
    }
    moved
}

/// The operand edits, in stream order, that move the text after each shift.
///
/// Only text on the shift's own line and after it moves. A `Td` is relative to
/// the line before it, so the `Td` that leaves a moved line is corrected too:
/// otherwise every following line would inherit the move.
///
/// shortcut: a `'` or `"` straight after a moved line keeps the move, because
/// the scanner does not track the line it starts; track it there if a real
/// file mixes them.
fn reposition(
    positions: &[LinePosition],
    shifts: &[LineShift],
    consumed: &[(usize, usize)],
) -> Vec<(usize, usize, String)> {
    let mut edits = Vec::new();
    if shifts.is_empty() {
        return edits;
    }
    let mut block = 0usize;
    // The line start in the source, and where it is once the edits are made.
    let (mut source_x, mut placed_x) = (0.0f32, 0.0f32);
    for position in positions {
        if position.block != block {
            block = position.block;
            (source_x, placed_x) = (0.0, 0.0);
        }
        let [a, b, _, _, x, y] = position.values;
        let step = x - source_x;
        source_x = x;
        let (start, end) = position.x_span;
        if consumed.iter().any(|(from, to)| *from < end && start < *to) {
            continue;
        }

        let move_by: f32 = shifts
            .iter()
            .filter(|shift| {
                // A superscript such as the `th` of `5th` is drawn smaller and
                // raised (3.96pt on a real document) but belongs to the line.
                // Half the larger font size covers that and still excludes the
                // next line, a full gap away. An unknown size is never guessed.
                let tolerance = match (shift.line_font_size, position.font_size) {
                    (Some(a), Some(b)) => a.max(b) * 0.5 + 0.5,
                    _ => 0.5,
                };
                start > shift.operator_offset
                    && shift.ctm == position.ctm
                    && (shift.line_y - y).abs() <= tolerance
                    && x >= shift.line_x
            })
            .map(|shift| shift.delta)
            .sum();

        if position.kind == PositionKind::Absolute {
            if move_by != 0.0 {
                edits.push((start, end, format_point(x + move_by)));
            }
            placed_x = x + move_by;
            continue;
        }
        let needed = x + move_by - placed_x;
        // A turned line's `tx` does not run along x, so it is left alone.
        if (needed - step).abs() < 0.01 || a == 0.0 || b != 0.0 {
            placed_x += step;
            continue;
        }
        let tx = format_point(needed / a);
        edits.push((
            start,
            end,
            match position.kind {
                PositionKind::NextLine => format!("{tx} 0 Td "),
                _ => tx,
            },
        ));
        placed_x = x + move_by;
    }
    edits
}

/// The rectangle that `ctm` places at `rect`: the page's box in the space its
/// text is positioned in, which Chrome scales and turns upside down.
fn rect_before(ctm: [f32; 6], rect: [f32; 4]) -> [f32; 4] {
    let [a, b, c, d, e, f] = ctm;
    // shortcut: a page turned by its content keeps the page's own box; invert
    // the whole matrix if a tag on such a page is ever drawn past an edge.
    if a == 0.0 || d == 0.0 || b != 0.0 || c != 0.0 {
        return rect;
    }
    let (x0, x1) = ((rect[0] - e) / a, (rect[2] - e) / a);
    let (y0, y1) = ((rect[1] - f) / d, (rect[3] - f) / d);
    [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
}

/// Delete the data the rules cannot reach (TRD 1.4 section 29).
///
/// Unlinking is not removal: the writer saves every object in the document,
/// referenced or not, so an unlinked attachment stayed in the file. This drops
/// every link to attached files, XMP and private app data (`/EF`, `/AF`,
/// `/Metadata`, `/PieceInfo`), page thumbnails (`/Thumb`) and alternate images
/// (`/Alternates`), copies of the original pixels (F18, F36), wherever it
/// appears, deletes those objects, and then deletes everything the trailer no
/// longer reaches, which includes removed annotations, form fields and the
/// source's old object streams.
fn remove_unreachable_content(document: &mut Document) {
    fn unlink(object: &mut Object) {
        match object {
            Object::Dictionary(dictionary) => unlink_dictionary(dictionary),
            Object::Stream(stream) => unlink_dictionary(&mut stream.dict),
            Object::Array(items) => items.iter_mut().for_each(unlink),
            _ => {}
        }
    }
    fn unlink_dictionary(dictionary: &mut lopdf::Dictionary) {
        for key in [
            b"EF".as_slice(),
            b"AF",
            b"Metadata",
            b"PieceInfo",
            b"Thumb",
            b"Alternates",
        ] {
            dictionary.remove(key);
        }
        dictionary.iter_mut().for_each(|(_, value)| unlink(value));
    }
    document.objects.values_mut().for_each(unlink);
    document.objects.retain(|_, object| {
        let Object::Stream(stream) = object else {
            return true;
        };
        !matches!(
            stream.dict.get(b"Type").ok().and_then(name_str),
            Some("EmbeddedFile" | "Metadata")
        )
    });
    document.prune_objects();
}

// ---- Manual region removal (TRD 80) -------------------------------------

/// Whether two `[left, bottom, right, top]` rectangles overlap.
fn rects_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Replace with spaces every character of `runs` whose box meets one of
/// `rects` (`[left, bottom, right, top]`, page space). Returns how many
/// characters were blanked.
///
/// A character's box is its advance wide and from 0.2 em below the baseline to
/// 0.8 em above it (larger where the font says so), carried through the text
/// matrix and the CTM. Positions come from widths this code estimates, and the
/// estimate drifts along a line made of many separately kerned fragments (a
/// real document was off by about 10 points after 14 fragments), so the box is
/// widened by 0.3 em plus 15% of the distance from the line's last explicit
/// position. Text near a box edge may therefore be removed too, by up to about
/// a word; that is the safe side. Text this still misses is caught by the
/// check of the written output, not assumed gone.
fn blank_runs_in_rects(
    stream: &mut Vec<u8>,
    runs: &[TextRun],
    metrics: &BTreeMap<String, FontMetrics>,
    rects: &[[f32; 4]],
    exact: Option<&[(char, [f32; 4])]>,
) -> usize {
    // PDFium's own box for each character, when its non-space characters are
    // the stream's (same count, same ASCII letters, same order): then no
    // position is estimated. Spaces are left out of the comparison because the
    // two disagree about them, and a space holds nothing to remove. `aligned`
    // has one entry per character of `runs`; `None` for a space.
    let aligned: Option<Vec<Option<[f32; 4]>>> = exact.and_then(|boxes| {
        let theirs: Vec<&(char, [f32; 4])> =
            boxes.iter().filter(|(c, _)| !c.is_whitespace()).collect();
        let ours: Vec<char> = runs.iter().flat_map(|run| run.text.chars()).collect();
        if ours.iter().filter(|c| !c.is_whitespace()).count() != theirs.len() {
            return None;
        }
        let mut next = 0usize;
        let mut mapped = Vec::with_capacity(ours.len());
        for ch in &ours {
            if ch.is_whitespace() {
                mapped.push(None);
                continue;
            }
            let (other, bounds) = theirs[next];
            next += 1;
            if ch.is_ascii() && other.is_ascii() && ch != other {
                return None;
            }
            mapped.push(Some(*bounds));
        }
        Some(mapped)
    });
    let mut sequence = 0usize;
    let mut blanked = 0usize;
    // Each rewritten operand body, applied last and from the back so the byte
    // offsets of the runs still to come stay valid.
    let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    for (index, run) in runs.iter().enumerate() {
        if run.text.is_empty() {
            continue;
        }
        let mut removed: BTreeMap<usize, usize> = BTreeMap::new();
        let size = run.font_size.unwrap_or(12.0).abs().max(0.1);
        let font = run.font.as_ref().and_then(|name| metrics.get(name));
        let (ascent, descent) = font
            .map(|m| (m.ascent.clamp(0.8, 1.2), m.descent.clamp(-0.5, -0.2)))
            .unwrap_or((0.8, -0.2));
        let tm = run.matrix.unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let origin_x = run_left_x(runs, index, Some(metrics)).unwrap_or(tm[4]);
        let [ca, cb, cc, cd, ce, cf] = run.ctm;
        let to_page = |gx: f32, gy: f32| -> (f32, f32) {
            let x = tm[0] * gx + tm[2] * gy + origin_x;
            let y = tm[1] * gx + tm[3] * gy + tm[5];
            (ca * x + cc * y + ce, cb * x + cd * y + cf)
        };
        let body_end = run.operand_span.1.saturating_sub(1);
        let mut advance = 0.0f32;
        for (char_index, ch) in run.text.chars().enumerate() {
            let width = font.map(|m| m.char_width(ch)).unwrap_or(500.0) / 1000.0 * size;
            let corners = [
                to_page(advance, descent * size),
                to_page(advance + width, descent * size),
                to_page(advance, ascent * size),
                to_page(advance + width, ascent * size),
            ];
            advance += width;
            let drift = 0.15 * ((origin_x - tm[4]).abs() + advance);
            let pad = 0.3 * size + drift;
            let k = sequence;
            sequence += 1;
            let glyph = [
                corners.iter().map(|c| c.0).fold(f32::INFINITY, f32::min) - pad,
                corners.iter().map(|c| c.1).fold(f32::INFINITY, f32::min),
                corners
                    .iter()
                    .map(|c| c.0)
                    .fold(f32::NEG_INFINITY, f32::max)
                    + pad,
                corners
                    .iter()
                    .map(|c| c.1)
                    .fold(f32::NEG_INFINITY, f32::max),
            ];
            let hit = match &aligned {
                // Half a point of slack for rounding in the box PDFium reports;
                // more than that reaches the glyphs that touch the box.
                Some(boxes) => boxes[k].is_some_and(|b| {
                    let grown = [b[0] - 0.5, b[1] - 0.5, b[2] + 0.5, b[3] + 0.5];
                    rects.iter().any(|rect| rects_overlap(grown, *rect))
                }),
                None => rects.iter().any(|rect| rects_overlap(glyph, *rect)),
            };
            if !hit {
                continue;
            }
            // The character becomes as many spaces as it takes to fill its own
            // width. One space is narrower than most letters, and everything
            // after it on the line would slide left into the box.
            let scale = tm[0].hypot(tm[1]) * ca.hypot(cb);
            let original = aligned
                .as_ref()
                .and_then(|boxes| boxes[k])
                .map(|b| b[2] - b[0])
                .unwrap_or(width * scale);
            let space =
                font.map(|m| m.char_width(' ')).unwrap_or(250.0).max(100.0) / 1000.0 * size * scale;
            removed.insert(
                char_index,
                ((original / space.max(0.01)).round() as usize).clamp(1, 8),
            );
            blanked += 1;
        }
        if removed.is_empty() || run.char_bytes.len() < run.text.chars().count() {
            continue;
        }
        let count = run.text.chars().count();
        let mut body: Vec<u8> = Vec::new();
        for i in 0..count {
            // The characters of a ligature share one code: it goes when any of
            // them does, and is copied once when none does.
            let same = |j: &usize| run.char_bytes[*j] == run.char_bytes[i];
            if i > 0 && same(&(i - 1)) {
                continue;
            }
            // The whole code or escape (`\(`, `\ddd`), so the string stays well
            // formed.
            let from = run.operand_start + run.char_bytes[i];
            let to = run.operand_start + run.char_ends[i];
            let spaces = (i..count)
                .take_while(same)
                .filter_map(|j| removed.get(&j))
                .max();
            match spaces {
                Some(spaces) => body.extend(run.blanks(*spaces)),
                None if from <= to && to <= stream.len() => {
                    body.extend_from_slice(&stream[from..to])
                }
                None => {}
            }
        }
        edits.push((run.operand_start, body_end, body));
    }
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.0));
    for (from, to, body) in edits {
        if from <= to && to <= stream.len() {
            stream.splice(from..to, body);
        }
    }
    blanked
}

/// Paint black the pixels of `image` that the page-space `rects` cover, for an
/// image drawn with `ctm` (the unit square mapped to the page). An image whose
/// placement cannot be inverted is painted black whole.
fn paint_image_regions(image: &mut image::RgbImage, ctm: [f32; 6], rects: &[[f32; 4]]) {
    let (width, height) = image.dimensions();
    let [a, b, c, d, e, f] = ctm;
    let det = a * d - b * c;
    if det.abs() < 1e-9 {
        image.pixels_mut().for_each(|p| *p = Rgb([0, 0, 0]));
        return;
    }
    for rect in rects {
        let (mut u_min, mut u_max, mut v_min, mut v_max) = (
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        );
        for (x, y) in [
            (rect[0], rect[1]),
            (rect[2], rect[1]),
            (rect[0], rect[3]),
            (rect[2], rect[3]),
        ] {
            let (dx, dy) = (x - e, y - f);
            let u = (dx * d - dy * c) / det;
            let v = (-dx * b + dy * a) / det;
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }
        if u_max <= 0.0 || u_min >= 1.0 || v_max <= 0.0 || v_min >= 1.0 {
            continue;
        }
        // One pixel more on each side: the mapping is rounded, the box is not.
        let x0 = ((u_min.max(0.0) * width as f32).floor() as i64 - 1).max(0) as u32;
        let x1 = (((u_max.min(1.0) * width as f32).ceil() as i64) + 1).min(width as i64) as u32;
        let y0 = (((1.0 - v_max.min(1.0)) * height as f32).floor() as i64 - 1).max(0) as u32;
        let y1 = ((((1.0 - v_min.max(0.0)) * height as f32).ceil() as i64) + 1).min(height as i64)
            as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                image.put_pixel(x, y, Rgb([0, 0, 0]));
            }
        }
    }
}

/// Every non-generated character of a page with the box PDFium gives it, in
/// content order. `None` when PDFium is not available or cannot read the page.
fn pdfium_char_boxes(bytes: &[u8], page_index: i32) -> Option<Vec<(char, [f32; 4])>> {
    let pdfium = super::pdf_rehydrate::library().ok()?;
    let document = pdfium.load_pdf_from_byte_slice(bytes, None).ok()?;
    let page = document.pages().get(page_index).ok()?;
    let text = page.text().ok()?;
    let mut boxes = Vec::new();
    for ch in text.chars().iter() {
        if ch.is_generated().unwrap_or(false) {
            continue;
        }
        let bounds = ch.loose_bounds().ok()?;
        boxes.push((
            ch.unicode_char()?,
            [
                bounds.left().value,
                bounds.bottom().value,
                bounds.right().value,
                bounds.top().value,
            ],
        ));
    }
    Some(boxes)
}

impl PdfAdapter {
    /// The page's `/Rotate`, inherited, as degrees.
    fn page_rotation(&self, page_id: ObjectId) -> i32 {
        let mut current = page_id;
        // C40: a /Parent loop in a malformed file must not hang.
        let mut hops = 0usize;
        while let Ok(Object::Dictionary(node)) = self.document.get_object(current) {
            if let Ok(Object::Integer(value)) = node.get(b"Rotate") {
                return *value as i32;
            }
            match node.get(b"Parent").and_then(Object::as_reference) {
                Ok(parent) if hops < 64 => {
                    hops += 1;
                    current = parent;
                }
                _ => break,
            }
        }
        0
    }

    /// Write a page's whole content into its first content stream and empty the
    /// rest, so no earlier stream still holds what was removed.
    fn write_page_content(&mut self, page_id: ObjectId, content: Vec<u8>) {
        let ids = self.document.get_page_contents(page_id);
        if ids.is_empty() {
            let id = self
                .document
                .add_object(lopdf::Stream::new(lopdf::Dictionary::new(), content));
            if let Ok(Object::Dictionary(page)) = self.document.get_object_mut(page_id) {
                page.set("Contents", Object::Reference(id));
            }
            return;
        }
        for (position, id) in ids.iter().enumerate() {
            if let Ok(Object::Stream(stream)) = self.document.get_object_mut(*id) {
                stream.set_content(if position == 0 {
                    content.clone()
                } else {
                    Vec::new()
                });
                stream.dict.remove(b"Filter");
                stream.dict.remove(b"DecodeParms");
            }
        }
    }

    /// Remove what is under `rects` on one page, then draw an opaque black
    /// rectangle over each (TRD 80).
    fn remove_in_rects(
        &mut self,
        page_number: u32,
        page_id: ObjectId,
        rects: &[[f32; 4]],
    ) -> Result<()> {
        let mut content = self
            .document
            .get_page_content_with_limit(page_id, crate::formats::MAX_MEMBER_BYTES as usize)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        let image_names = self.page_image_names(page_id);
        let metrics = self.font_metrics_of(page_number);
        let none = PageFonts::new();
        let fonts = self.page_fonts.get(&page_number).unwrap_or(&none);
        let (runs, images) = collect_content(&content, &image_names, fonts);
        let exact = {
            let mut bytes = Vec::new();
            match self.document.clone().save_to(&mut bytes) {
                Ok(()) => pdfium_char_boxes(&bytes, page_number as i32 - 1),
                Err(_) => None,
            }
        };
        blank_runs_in_rects(&mut content, &runs, &metrics, rects, exact.as_deref());

        for placed in &images {
            let hits: Vec<[f32; 4]> = rects
                .iter()
                .copied()
                .filter(|rect| rects_overlap(placed.rect, *rect))
                .collect();
            if hits.is_empty() {
                continue;
            }
            let Some((object_id, _)) = self.page_image_object(page_id, &placed.name) else {
                continue;
            };
            let key = (page_number, object_id);
            if !self.scanned_images.contains_key(&key) {
                let decoded = match self.decode_image_object(object_id) {
                    Some(decoded) => decoded,
                    None => {
                        // The pixels cannot be read, so the whole image is
                        // replaced by black rather than left with the box
                        // only drawn over it.
                        let Object::Stream(stream) = self
                            .document
                            .get_object(object_id)
                            .map_err(|_| RedactifyError::CorruptedDocument)?
                        else {
                            return Err(RedactifyError::CorruptedDocument);
                        };
                        let w = dict_integer(&stream.dict, b"Width").unwrap_or(0).max(0) as u32;
                        let h = dict_integer(&stream.dict, b"Height").unwrap_or(0).max(0) as u32;
                        if w == 0 || h == 0 || !super::image::within_pixel_limit(w, h) {
                            return Err(RedactifyError::ResourceLimitExceeded);
                        }
                        DynamicImage::ImageRgb8(image::RgbImage::new(w, h))
                    }
                };
                let (width, height) = (decoded.width(), decoded.height());
                self.scanned_images.insert(
                    key,
                    ScannedImage {
                        image: decoded,
                        width,
                        height,
                        dirty: false,
                    },
                );
            }
            if let Some(entry) = self.scanned_images.get_mut(&key) {
                if let Some(pixels) = entry.image.as_mut_rgb8() {
                    paint_image_regions(pixels, placed.ctm, &hits);
                }
                entry.dirty = true;
            }
        }

        let mut tail = String::from("\nQ\nq\n0 0 0 rg\n");
        for rect in rects {
            tail.push_str(&format!(
                "{:.3} {:.3} {:.3} {:.3} re\n",
                rect[0],
                rect[1],
                rect[2] - rect[0],
                rect[3] - rect[1]
            ));
        }
        tail.push_str("f\nQ\n");
        let mut rewritten = b"q\n".to_vec();
        rewritten.extend_from_slice(&content);
        rewritten.extend_from_slice(tail.as_bytes());
        self.page_streams.insert(page_number, rewritten.clone());
        self.write_page_content(page_id, rewritten);
        Ok(())
    }
}

impl DocumentAdapter for PdfAdapter {
    fn page_count(&self) -> Option<u32> {
        Some(Self::page_ids(&self.document).len() as u32)
    }

    fn format_name(&self) -> &'static str {
        "pdf"
    }

    fn set_cancel_token(&mut self, cancel: &crate::engine::pipeline::CancelToken) {
        self.cancel_token = Some(cancel.clone());
    }

    fn open(&mut self) -> Result<()> {
        let pages = Self::page_ids(&self.document);
        if pages.is_empty() {
            return Err(RedactifyError::CorruptedDocument);
        }
        self.metadata = read_info_entries(&self.document);
        self.outlines = read_outline_titles(&self.document);
        self.unread_forms = super::pdf_forms::draw_into_pages(&mut self.document, &pages);
        // Pages share their fonts, so each font object is read once.
        let mut read: BTreeMap<usize, Arc<FontCodes>> = BTreeMap::new();
        for (index, page_id) in pages.iter().enumerate() {
            let page_number = index as u32 + 1;
            let fonts: PageFonts = self
                .font_dictionaries(*page_id)
                .into_iter()
                .map(|(name, font)| {
                    let codes = read
                        .entry(std::ptr::from_ref(font) as usize)
                        .or_insert_with(|| Arc::new(FontCodes::new(&self.document, font)));
                    (name, codes.clone())
                })
                .collect();
            // Bounded: a page that inflates past the limit refuses the whole
            // document, never skips the page, which would leave it unredacted.
            let content = self
                .document
                .get_page_content_with_limit(*page_id, crate::formats::MAX_MEMBER_BYTES as usize)
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            {
                // The OCR decision needs the placed images as well as the
                // text, so the stream is collected with the page's XObject
                // map (TRD section 34).
                let image_names = self.page_image_names(*page_id);
                let (runs, images) = collect_content(&content, &image_names, &fonts);
                if runs.iter().any(|run| run.text.contains('\u{FFFD}')) {
                    self.unread_text.push(page_number);
                }
                self.page_fonts.insert(page_number, fonts);
                let assessment = assess_page(page_number, &runs, &images, self.page_box(*page_id));
                if self.wants_ocr(&assessment) {
                    self.needs_ocr.push(page_number);
                }
                self.ocr_assessments.insert(page_number, assessment);
                self.page_streams.insert(page_number, content);
            }
        }
        self.load_scanned_pages()?;
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        let mut segments = Vec::new();

        for (page_number, content) in &self.page_streams {
            let runs = self.text_runs(*page_number, content);
            if runs.is_empty() {
                continue;
            }
            let text = concat_runs(&runs);
            if text.trim().is_empty() {
                continue;
            }
            segments.push(ContentSegment {
                segment_id: format!("page{page_number}"),
                content: text,
                location: DocumentLocation::Pdf {
                    page: *page_number,
                    bounds: BoundingBox {
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                    },
                },
                segment_type: "pdf_text".to_string(),
            });
        }

        // Metadata is searched by the same rules as page text, so a value in
        // the document information dictionary is redacted rather than only
        // deleted (TRD sections 12 and 69). Page 0 is not a real page: it is
        // what marks this segment as document-level.
        let metadata = self.metadata_text();
        if !metadata.trim().is_empty() {
            segments.push(ContentSegment {
                segment_id: METADATA_SEGMENT.to_string(),
                content: metadata,
                location: DocumentLocation::Pdf {
                    page: 0,
                    bounds: BoundingBox {
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                    },
                },
                segment_type: "pdf_metadata".to_string(),
            });
        }

        // The words read out of scanned pages' images reach the rules exactly
        // as page text does (TRD section 34): a value that lives only in the
        // scan is matched and redacted like any other.
        // One segment per line, so a value with spaces is matched.
        for (page_number, words) in &self.ocr_words {
            let (_, lines) = page_lines(words);
            for (index, line) in lines.iter().enumerate() {
                let boxes: Vec<BoundingBox> = line
                    .words
                    .iter()
                    .map(|word| words[*word].page_bounds)
                    .collect();
                let left = boxes.iter().map(|b| b.x).fold(f32::MAX, f32::min);
                let top = boxes.iter().map(|b| b.y).fold(f32::MAX, f32::min);
                let right = boxes.iter().map(|b| b.x + b.width).fold(f32::MIN, f32::max);
                let bottom = boxes
                    .iter()
                    .map(|b| b.y + b.height)
                    .fold(f32::MIN, f32::max);
                segments.push(ContentSegment {
                    segment_id: format!("ocrpage{page_number}l{index}"),
                    content: line.text.clone(),
                    location: DocumentLocation::Pdf {
                        page: *page_number,
                        bounds: BoundingBox {
                            x: left,
                            y: top,
                            width: right - left,
                            height: bottom - top,
                        },
                    },
                    segment_type: "pdf_ocr_line".to_string(),
                });
            }
        }
        segments
    }

    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        // Metadata is not a page: it is rewritten in the information
        // dictionary, not in a content stream.
        if segment_id == METADATA_SEGMENT {
            let joined = self.metadata_text();
            let removed = removed_values(&joined, new_content);
            if !removed.is_empty() {
                self.blank_metadata(&removed);
            }
            return Ok(());
        }

        // A scanned word's replacement is painted into the image's pixels:
        // there is no text to rewrite.
        if segment_id.starts_with("ocrpage") {
            return self.paint_ocr_segment(segment_id, &[]);
        }

        let (page_number, page_id) = self.page_target(segment_id)?;

        let Some(raw) = self.page_streams.get(&page_number).cloned() else {
            return Ok(());
        };

        let runs = self.text_runs(page_number, &raw);
        if runs.is_empty() {
            // No text operators at all, so OCR would be required.
            self.needs_ocr.push(page_number);
            return Ok(());
        }

        // The same concatenation the segment used, so the text compared here is
        // the text the engine matched against.
        let page_text = concat_runs(&runs);

        // The values that were replaced.
        //
        // A fixed tag such as `[REDACTED]` has a constant length whatever it
        // replaced, so the two strings are not always the same length and a
        // positional comparison alone cannot recover the values.
        let removed = removed_values(&page_text, new_content);
        if removed.is_empty() {
            // Nothing to blank on this page.
            return Ok(());
        }

        let mut rewritten = raw.clone();
        let mut blanked = 0usize;
        for value in &removed {
            blanked += blank_value(&mut rewritten, &runs, value);
        }

        if blanked > 0 {
            // Write the rewritten content back as the page's content stream.
            self.write_page_content(page_id, rewritten);
        }

        Ok(())
    }

    /// Replace a page's content, writing each tag where the value it replaced
    /// used to be.
    ///
    /// This overrides the text-only path because a PDF is edited in place: the
    /// page's content stream is patched, so the replacement text never reaches
    /// the document as text to insert. Deriving the tags by diffing the old and
    /// new page text is unreliable, because a tag is a different length to the
    /// value it replaced.
    fn replace_segment_tagged(
        &mut self,
        segment_id: &str,
        new_content: &str,
        replacements: &[crate::formats::TaggedReplacement],
    ) -> Result<()> {
        // A run with no tags is the ordinary case, and the blanking path is
        // both faster and already proven. Deferring keeps its behaviour
        // byte for byte for the default mode.
        if replacements.is_empty() {
            return self.replace_segment(segment_id, new_content);
        }

        // Metadata is not a page: it is rewritten in the information
        // dictionary, not in a content stream.
        if segment_id == METADATA_SEGMENT {
            self.redact_metadata(replacements);
            return Ok(());
        }

        // A scanned word's replacement is painted into the image's pixels:
        // there is no text to rewrite, whatever the replacement mode is.
        if segment_id.starts_with("ocrpage") {
            return self.paint_ocr_segment(segment_id, replacements);
        }

        let (page_number, page_id) = self.page_target(segment_id)?;

        let Some(raw) = self.page_streams.get(&page_number).cloned() else {
            return Ok(());
        };

        let runs = self.text_runs(page_number, &raw);
        if runs.is_empty() {
            self.needs_ocr.push(page_number);
            return Ok(());
        }
        let metrics = self.font_metrics_of(page_number);
        let page_box = self.page_box(page_id);
        let mut rewritten = raw.clone();
        let mut writes: Vec<TagWrite> = Vec::new();

        // The replacements are in segment order. Each entry carries its own
        // occurrence's offsets, so each tag is written at exactly one
        // occurrence, and they are applied right to left: a tag is longer than
        // the value it replaced, so writing it shifts every later byte offset,
        // and an entry still to come must not be shifted by one already
        // written.
        let mut ordered: Vec<&crate::formats::TaggedReplacement> = replacements.iter().collect();
        ordered.sort_by_key(|entry| std::cmp::Reverse(entry.start));

        // How many tags share each line. The room to the page border is divided
        // between them, so the total width the tags add on a line cannot push
        // the text after them past the border. A line that received two tags
        // and gave each the whole room overflowed by the second tag's width,
        // which clipped a tag at the right edge of a real document.
        let joined = concat_runs(&runs);
        let run_offsets = run_char_offsets(&runs);
        let line_key =
            |(baseline, ctm): (f32, [f32; 6])| ((baseline * 100.0) as i64, ctm.map(f32::to_bits));
        let mut tags_per_line: BTreeMap<(i64, [u32; 6]), u32> = BTreeMap::new();
        for entry in &ordered {
            if let Some(line) = line_of(&runs, &run_offsets, &joined, entry.start) {
                *tags_per_line.entry(line_key(line)).or_insert(0) += 1;
            }
        }

        for entry in ordered {
            let line = line_of(&runs, &run_offsets, &joined, entry.start);
            let share = line
                .and_then(|line| tags_per_line.get(&line_key(line)).copied())
                .unwrap_or(1);
            let gap =
                line.and_then(|(value, ctm)| nearest_line_gap(&runs_in_space(&runs, ctm), value));

            let baseline_run = runs.iter().find(|run| {
                line.is_some_and(|(baseline, ctm)| {
                    run.ctm == ctm && run.matrix.is_some_and(|m| (m[5] - baseline).abs() <= 0.5)
                })
            });

            // The clip the occurrence's own run draws inside. A reflow that
            // moves the text after the tag past this edge makes it invisible,
            // so it caps the room whatever the page box allows.
            let clip_right = baseline_run.and_then(|run| run.clip).map(|rect| rect[2]);

            // The tag is written IN PLACE of the value's glyphs -- the original
            // bytes are replaced in the stream, not covered by an overlay. This
            // is the security property: nothing extractable survives, and the
            // extracted text reads the tag exactly where the value was.
            if let Some(write) = write_tag_at_in(
                &mut rewritten,
                &runs,
                entry.start,
                entry.end,
                &entry.replacement,
                Some(&metrics),
                TagBounds {
                    page_box: Some(
                        baseline_run.map_or(page_box, |run| rect_before(run.ctm, page_box)),
                    ),
                    line_share: share,
                    line_gap: gap,
                    clip_right,
                },
            ) {
                writes.push(write);
            }
        }

        // The text that follows each tag on its line moves by the width the
        // tag added, so the tag's glyphs never sit on top of it and no gap is
        // left behind it. Every other line keeps its own position.
        reflow_line_starts(&mut rewritten, &line_positions(&raw), &writes);

        if !writes.is_empty() {
            self.write_page_content(page_id, rewritten);
        }
        let mut fallbacks: Vec<(String, String)> = writes
            .iter()
            .filter_map(|write| write.fallback.clone())
            .collect();
        fallbacks.sort();
        fallbacks.dedup();
        let fallback_refs: Vec<(&str, &str)> = fallbacks
            .iter()
            .map(|(resource, base_font)| (resource.as_str(), base_font.as_str()))
            .collect();
        if !fallback_refs.is_empty() {
            self.add_fallback_fonts(page_id, &fallback_refs)?;
            // A system-font resource is measured through the page's metrics
            // map like any other font: the width table comes from the
            // installed font the resource names. Without this, a second tag
            // on the same line could not measure the first and the border
            // check could not size the tags at all.
            let page_metrics = self.font_metrics.entry(page_number).or_default();
            for (resource, base_font) in &fallbacks {
                if page_metrics.contains_key(resource) {
                    continue;
                }
                if let Some(system) = system_fonts::table().get(base_font) {
                    page_metrics.insert(
                        resource.clone(),
                        FontMetrics {
                            first_char: 32,
                            widths: system.widths_for_metrics(),
                            missing_width: 500.0,
                            base_font: base_font.clone(),
                            ascent: system.ascent() / 1000.0,
                            descent: system.descent() / 1000.0,
                            by_char: BTreeMap::new(),
                        },
                    );
                }
            }
        }

        // What the replacement changed about the page's geometry and fonts, so
        // the report can say so rather than presenting a silent change as a
        // clean one (TRD sections 29.1 and 70).
        self.record_warnings(page_number, &writes);
        self.rebuild_warnings();

        Ok(())
    }

    /// Put the original values back in place of the tags a reversible job
    /// wrote (TRD sections 39 and 43).
    ///
    /// The tag was written as its own operand, `(TAG) Tj`, with the page's font
    /// switched to a standard font around it. Restoring is the reverse: the
    /// operand's text becomes the original value and the font switch is
    /// removed, so the value draws in the font the page itself uses.
    ///
    /// A format that writes its content as text can rebuild the segment and
    /// defer to `replace_segment`. A PDF cannot: the stream holds the tag as
    /// bytes, and the value is a different length, so the caller supplies the
    /// pairs.
    fn restore_segment(
        &mut self,
        segment_id: &str,
        _restored_text: &str,
        pairs: &[RestorePair],
    ) -> Result<()> {
        if segment_id == METADATA_SEGMENT {
            for pair in pairs {
                for (_, value) in self.metadata.iter_mut() {
                    if let Some(at) = value.find(pair.tag.as_str()) {
                        value.replace_range(at..at + pair.tag.len(), &pair.original);
                    }
                }
            }
            return Ok(());
        }

        let (page_number, page_id) = self.page_target(segment_id)?;
        let Some(raw) = self.page_streams.get(&page_number).cloned() else {
            return Ok(());
        };
        let runs = self.text_runs(page_number, &raw);
        if runs.is_empty() {
            return Ok(());
        }

        // Every run whose whole text is a tag, in document order. The tag is
        // written as its own operand, so it is exactly one run.
        let mut by_tag: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, run) in runs.iter().enumerate() {
            by_tag.entry(run.text.clone()).or_default().push(index);
        }

        // Pair each entry with the FIRST unconsumed occurrence of its tag.
        //
        // Entries arrive in document order and runs are in document order, so
        // the n-th entry belongs to the n-th occurrence. Pairing from the END
        // instead -- which is what `restore_text` does, because it walks a
        // string backwards to keep earlier offsets valid -- put the wrong value
        // in the wrong place here.
        //
        // A case-insensitive rule numbers case variants alike, so page 1 holds
        // two `[RDT-NOUN-0001]` runs: one for `Proposal` in the title and one
        // for `proposal` in the deadline line. Taking the last occurrence for
        // the first entry swapped them, and the restored document read
        // `proposal` in the title and `Proposal` in the deadline line -- both
        // spellings wrong, and the title's capital lost.

        // The page's font widths, so the width the redaction added to each line
        // can be recomputed exactly and taken back off the `Tm`s it moved.
        let metrics = self.font_metrics_of(page_number);

        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let mut used: BTreeMap<String, usize> = BTreeMap::new();
        // The line geometry each tag's write moved, so the move can be undone.
        let mut shifts: Vec<LineShift> = Vec::new();
        for pair in pairs {
            if pair.tag.is_empty() {
                continue;
            }
            let Some(indices) = by_tag.get(&pair.tag) else {
                // The tag is not in this page, so the entry does not belong to
                // it. Reporting success here would claim a restore that did not
                // happen.
                return Err(RedactifyError::RecoveryHashMismatch);
            };
            let taken = used.entry(pair.tag.clone()).or_insert(0);
            if *taken >= indices.len() {
                return Err(RedactifyError::RecoveryHashMismatch);
            }
            let run_index = indices[*taken];
            *taken += 1;

            let run = &runs[run_index];
            // F38: the value of pieces redacted as one keeps the break the
            // segment put between them; the pieces come back as one.
            let original = pair.original.replace('\n', "");
            let (operand_start, operand_end) = run.operand_span;
            // Remove the font switch immediately before the operand, or the
            // value would be drawn in the standard font at the tag's size.
            //
            // The removal is only safe when nothing but the switch sits between
            // it and the operand. `preceding_font_switch` scans backwards for
            // the nearest `Tf`, which on a line whose tail was redrawn can be a
            // switch belonging to text drawn in between. Splicing from there
            // deleted that text: five characters of a running header (`g Fund`)
            // vanished from a restored page, which is the "gaps in the header"
            // a reader saw.
            let switch = preceding_font_switch(&raw, operand_start);
            let switch_start = switch.unwrap_or(operand_start);
            let between = &raw[switch_start..operand_start];
            // A literal string between the switch and the operand means text is
            // drawn there, so only the operand itself may be replaced -- and the
            // switch is that text's, not the tag's.
            let inserted =
                switch.is_some() && !(between.contains(&b'(') || between.contains(&b')'));
            let from = if inserted {
                switch_start
            } else {
                operand_start
            };

            // The fonts the tag and the value were drawn in, so the width the
            // tag added can be recomputed. A switch inserted for the tag carries
            // the tag's font, and the `Tf` before it is the value's. With no
            // switch the tag was drawn in the page's own font, so both are the
            // `Tf` in effect at the operand.
            let (tag_font, tag_size, original_font, original_size) = if inserted {
                match (
                    font_at_offset(&raw, switch_start),
                    nearest_font_before(&raw, switch_start),
                ) {
                    (Some((tag_font, tag_size)), Some((original_font, original_size))) => {
                        (tag_font, tag_size, original_font, original_size)
                    }
                    _ => (String::new(), 0.0, String::new(), 0.0),
                }
            } else {
                match nearest_font_before(&raw, operand_start) {
                    Some((font, size)) => (font.clone(), size, font, size),
                    None => (String::new(), 0.0, String::new(), 0.0),
                }
            };

            // The width the tag added on the line: its drawn width minus the
            // value's. Left alone when either width is unknown, so the geometry
            // is never guessed at.
            if tag_size > 0.0 && original_size > 0.0 {
                let tag_width = text_width_resolved(
                    &pair.tag,
                    Some(tag_font.as_str()),
                    Some(tag_size),
                    Some(&metrics),
                );
                let value_width = text_width_pt(
                    &original,
                    Some(original_font.as_str()),
                    Some(original_size),
                    Some(&metrics),
                );
                if let (Some(tag_width), Some(value_width)) = (tag_width, value_width) {
                    if let Some(matrix) = run.matrix {
                        let delta = (tag_width - value_width) * matrix[0];
                        if delta != 0.0 {
                            shifts.push(LineShift {
                                operator_offset: run.array_id,
                                line_y: matrix[5],
                                line_x: matrix[4],
                                ctm: run.ctm,
                                line_font_size: Some(original_size),
                                delta: -delta,
                            });
                        }
                    }
                }
            }

            // The value goes back as its own font's codes. A font that cannot
            // spell it leaves the tag's font in charge of it.
            let fonts = self.page_fonts.get(&page_number);
            let operand = |font: &str| match fonts.and_then(|fonts| fonts.get(font)) {
                Some(codes) => codes.encode(&original).map(|bytes| {
                    let plain = !codes.composite && codes.draws(&original);
                    if plain && pair.original.is_ascii() {
                        format!("({})", escape_pdf_string(&original))
                    } else {
                        format!("<{}>", hex_digits(&bytes))
                    }
                }),
                None => Some(format!("({})", escape_pdf_string(&original))),
            };
            let (from, restored) = match operand(&original_font) {
                Some(restored) => (from, restored),
                None => (
                    operand_start,
                    operand(&tag_font).ok_or(RedactifyError::RecoveryHashMismatch)?,
                ),
            };
            edits.push((from, operand_end, restored));
        }

        if edits.is_empty() {
            return Ok(());
        }

        // Undo the reflow, through the same rule that made it.
        let value_spans: Vec<(usize, usize)> =
            edits.iter().map(|(from, to, _)| (*from, *to)).collect();
        edits.extend(reposition(&line_positions(&raw), &shifts, &value_spans));

        edits.sort_by_key(|(from, _, _)| std::cmp::Reverse(*from));
        let mut rewritten = raw.clone();
        for (from, to, replacement) in edits {
            if to > rewritten.len() || from > to {
                return Err(RedactifyError::RecoveryHashMismatch);
            }
            rewritten.splice(from..to, replacement.into_bytes());
        }
        self.write_page_content(page_id, rewritten);
        Ok(())
    }

    fn apply_regions(&mut self, regions: &[crate::models::Region]) -> Result<()> {
        let pages = Self::page_ids(&self.document);
        super::regions::validate(regions, pages.len() as u32)?;
        let mut by_page: BTreeMap<u32, Vec<[f32; 4]>> = BTreeMap::new();
        for region in regions {
            let page_id = pages[region.page as usize - 1];
            let rect = super::regions::user_rect(
                self.page_rotation(page_id),
                self.page_box(page_id),
                region,
            );
            by_page.entry(region.page).or_default().push(rect);
        }
        for (page_number, rects) in by_page {
            self.remove_in_rects(page_number, pages[page_number as usize - 1], &rects)?;
        }
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        // The information dictionary is NOT deleted.
        //
        // TRD section 29 requires the metadata strings to pass through the same
        // rules and the same numbering as body content, and section 69 requires
        // verification to look for a value in metadata. Deleting the dictionary
        // would satisfy neither: it would skip the rules, and it would leave
        // verification nothing to inspect, so the report would claim a check it
        // never made. The values in it have already been redacted by the
        // metadata segment; whatever remains is what the rules did not match,
        // and verification reports it if a rule should have.
        //
        // The structures below are removed instead, because their content
        // cannot be reached by the rules: a value inside an embedded file or a
        // form field has no segment to be matched in, so leaving it would be a
        // leak that verification could not see.

        // Drop XMP metadata and embedded files from the catalog.
        if let Ok(catalog_id) = self
            .document
            .trailer
            .get(b"Root")
            .and_then(Object::as_reference)
        {
            if let Ok(Object::Dictionary(catalog)) = self.document.get_object_mut(catalog_id) {
                catalog.remove(b"Metadata");
                if let Ok(Object::Dictionary(names)) = catalog.get_mut(b"Names") {
                    names.remove(b"EmbeddedFiles");
                }
            }
        }

        // Clear form values, which are separate from the page content and
        // would otherwise survive, but keep `/Link` annotations: a link has a
        // target rather than page text, so dropping it would break the
        // document's navigation without redacting anything. The decision is
        // made before any page is mutated, so the borrow of a page and the
        // lookup of each annotation's subtype do not overlap.
        let mut kept_annots: Vec<(ObjectId, Vec<Object>)> = Vec::new();
        let mut dropped_annots: Vec<ObjectId> = Vec::new();
        for page_id in Self::page_ids(&self.document) {
            let Ok(Object::Dictionary(page)) = self.document.get_object(page_id) else {
                continue;
            };
            let Some(Object::Array(annots)) =
                page.get(b"Annots").ok().and_then(|a| self.resolve(a))
            else {
                continue;
            };
            let (kept, dropped): (Vec<Object>, Vec<Object>) = annots
                .iter()
                .cloned()
                .partition(|annot| self.annotation_is_link(annot));
            // A tagged PDF's structure tree (OBJR) can keep a dropped
            // annotation reachable, so it is deleted rather than unlinked.
            dropped_annots.extend(dropped.iter().filter_map(|o| o.as_reference().ok()));
            kept_annots.push((page_id, kept));
        }
        for id in dropped_annots {
            self.document.objects.remove(&id);
        }
        for (page_id, kept) in kept_annots {
            let Ok(Object::Dictionary(page)) = self.document.get_object_mut(page_id) else {
                continue;
            };
            if kept.is_empty() {
                page.remove(b"Annots");
            } else {
                page.set("Annots", Object::Array(kept));
            }
        }

        if let Ok(catalog_id) = self
            .document
            .trailer
            .get(b"Root")
            .and_then(Object::as_reference)
        {
            if let Ok(Object::Dictionary(catalog)) = self.document.get_object_mut(catalog_id) {
                catalog.remove(b"AcroForm");
                // C54 (D-178, option A): the structure tree holds alt text and
                // ActualText that is never redacted, so it goes; the output
                // loses its accessibility tagging.
                catalog.remove(b"StructTreeRoot");
                catalog.remove(b"MarkInfo");
            }
        }
        strip_alternate_text(&mut self.document);
        remove_unreachable_content(&mut self.document);
        Ok(())
    }

    fn save(&self, destination: &Path) -> Result<()> {
        super::ensure_parent_dir(destination)?;
        let mut copy = self.document.clone();
        // The painted scans must reach the output: a stream that could not be
        // rewritten aborts the save rather than shipping the original pixels.
        self.write_redacted_images(&mut copy)?;
        // The metadata the rules produced lives in `self.metadata`; it is
        // written into the copy's `/Info` object here, because this is the
        // last point before the bytes reach the disk and nothing else writes
        // the redacted values back.
        self.write_metadata(&mut copy)?;
        copy.compress();
        copy.save(destination)
            .map_err(|_| RedactifyError::IoError)?;
        Ok(())
    }

    fn low_confidence_ocr_words(&self, threshold: f32) -> Vec<LowConfidenceOcrWord> {
        self.ocr_words
            .iter()
            .flat_map(|(page, words)| words.iter().map(move |scanned| (page, scanned)))
            .filter(|(_, scanned)| scanned.word.confidence < threshold)
            .map(|(page, scanned)| LowConfidenceOcrWord {
                // The scanned page's text reached the pipeline as segment
                // page{page}, the id segments() used, so the warning
                // lands on the page the word came from.
                segment_id: format!("page{page}"),
                location: format!("page {page} OCR word"),
                confidence: scanned.word.confidence,
            })
            .collect()
    }

    fn unsupported_content(&self) -> Vec<UnsupportedContent> {
        let mut warnings = Vec::new();
        let mut no_text = Vec::new();
        let mut invisible = Vec::new();
        let mut scanned = Vec::new();
        for assessment in self.ocr_assessments.values() {
            if !assessment.requires_ocr {
                continue;
            }
            // The bundled engine read this page's images, so its content was
            // inspected and the OCR path needs no warning (TRD section 34).
            if self.ocr_read_pages.contains(&assessment.page) {
                continue;
            }
            if assessment.text_chars == 0 {
                no_text.push(assessment.page);
            } else if assessment.invisible_text {
                invisible.push(assessment.page);
            }
            if assessment.image_coverage >= OCR_IMAGE_COVER_FRACTION {
                scanned.push(assessment.page);
            }
        }
        // One sentence per condition, and the count is the number of pages
        // that condition covers, so the interface can report the exposure.
        if !no_text.is_empty() {
            warnings.push(UnsupportedContent::new(
                no_text.len(),
                format!(
                    "{} page(s) contain no extractable text and would require OCR: {:?}",
                    no_text.len(),
                    no_text
                ),
            ));
        }
        if !self.unread_text.is_empty() {
            warnings.push(UnsupportedContent::new(
                self.unread_text.len(),
                format!(
                    "{} page(s) hold characters that could not be read as text, because their \
                     font does not say which characters it draws; no rule was applied to those \
                     characters: {:?}",
                    self.unread_text.len(),
                    self.unread_text
                ),
            ));
        }
        if !self.unread_forms.is_empty() {
            warnings.push(UnsupportedContent::new(
                self.unread_forms.len(),
                format!(
                    "{} page(s) draw text through a form object that could not be read; no rule \
                     was applied to that text: {:?}",
                    self.unread_forms.len(),
                    self.unread_forms
                ),
            ));
        }
        if !invisible.is_empty() {
            warnings.push(UnsupportedContent::new(
                invisible.len(),
                format!(
                    "{} page(s) carry only an invisible text layer (render mode 3); the visible \
                     content lives in the pixels and requires the OCR path: {:?}",
                    invisible.len(),
                    invisible
                ),
            ));
        }
        if !scanned.is_empty() {
            warnings.push(UnsupportedContent::new(
                scanned.len(),
                format!(
                    "{} page(s) are drawn as scanned images covering at least {}% of the page; the \
                     pixel content cannot be redacted by text replacement and requires the OCR \
                     path: {:?}",
                    scanned.len(),
                    (OCR_IMAGE_COVER_FRACTION * 100.0) as u32,
                    scanned
                ),
            ));
        }
        warnings
    }

    /// Whether every scanned page's images were read by the bundled OCR
    /// engine (TRD section 70). A document with no scanned page has nothing
    /// for the OCR path to read, so it does not claim the scan ran.
    fn ocr_checked(&self) -> bool {
        !self.needs_ocr.is_empty()
            && self
                .needs_ocr
                .iter()
                .all(|page| self.ocr_read_pages.contains(page))
    }

    /// The information dictionary's values, as they now stand.
    ///
    /// Read after the rules have run, so a value this job redacted is not
    /// reported as a residual match (TRD section 69).
    fn metadata_fields(&self) -> Vec<String> {
        let mut values: Vec<String> = self
            .metadata
            .iter()
            .map(|(_, value)| value.clone())
            .collect();
        // TRD section 29 groups bookmarks with the other metadata strings, so
        // verification re-runs the rules over them here. Text extraction never
        // reads an outline, so this is the only input that reaches a bookmark.
        values.extend(self.outlines.iter().map(|(_, title)| title.clone()));
        values
    }

    fn metadata_inspectable(&self) -> bool {
        true
    }

    /// Whether the annotations and comments were inspected (TRD section 29).
    ///
    /// The adapter enumerates every page's `/Annots` array, so the scan always
    /// runs. Before this existed the interface hardcoded NOT INSPECTED for the
    /// row, which was the honest reading of an adapter that reported nothing --
    /// but it also meant a document with no annotations could never be shown as
    /// fully checked.
    fn annotations_inspectable(&self) -> bool {
        true
    }

    /// The text-bearing entries of every annotation still in the document.
    ///
    /// Read from the document as it now stands. A PDF job removes every
    /// non-`/Link` annotation, so what remains is a link's tooltip text; a
    /// value that reached the output through an annotation is caught here
    /// rather than in the extracted text, which never reads annotations.
    /// Each page whose text objects are kept apart, read with them joined: a
    /// value drawn as `(SEC) Tj (RET) Tj` is found only this way (F38).
    fn joined_views(
        &self,
    ) -> std::collections::HashMap<String, crate::engine::matcher::JoinedView> {
        let mut views = std::collections::HashMap::new();
        for (page_number, content) in &self.page_streams {
            let runs = self.text_runs(*page_number, content);
            // The segment's own text, built alongside so the map is exact.
            let (mut apart, mut text, mut map) = (String::new(), String::new(), Vec::new());
            for (index, run) in runs.iter().enumerate() {
                if index > 0 && !runs_are_contiguous(&runs[index - 1], run) {
                    apart.push('\n');
                    // Only where the pen never moved: a positioned run keeps
                    // its break.
                    // `T*` moves to the next line without counting as
                    // positioning, so the baseline must match as well.
                    let previous = &runs[index - 1];
                    let same_line = previous.ctm == run.ctm
                        && matches!((previous.matrix, run.matrix),
                            (Some(a), Some(b)) if (a[5] - b[5]).abs() <= 0.5);
                    if run.positioned_before || !same_line {
                        text.push('\n');
                        map.push(apart.len() - 1);
                    }
                }
                map.extend((0..run.text.len()).map(|offset| apart.len() + offset));
                apart.push_str(&run.text);
                text.push_str(&run.text);
            }
            if text != apart {
                map.push(apart.len());
                views.insert(
                    format!("page{page_number}"),
                    crate::engine::matcher::JoinedView { text, map },
                );
            }
        }
        views
    }

    fn annotations_fields(&self) -> Vec<String> {
        let mut values = Vec::new();
        for page_id in Self::page_ids(&self.document) {
            let Ok(Object::Dictionary(page)) = self.document.get_object(page_id) else {
                continue;
            };
            let Some(Object::Array(annots)) =
                page.get(b"Annots").ok().and_then(|a| self.resolve(a))
            else {
                continue;
            };
            for annot in annots {
                let Some(Object::Dictionary(dictionary)) = self.resolve(annot) else {
                    continue;
                };
                for key in ANNOTATION_TEXT_KEYS {
                    let Ok(value) = dictionary.get(key.as_bytes()) else {
                        continue;
                    };
                    let bytes = match value {
                        Object::String(bytes, _) => bytes.clone(),
                        Object::Name(name) => name.clone(),
                        _ => continue,
                    };
                    let text = decode_metadata_bytes(&bytes);
                    if !text.trim().is_empty() {
                        values.push(text);
                    }
                }
                if let Ok(action) = dictionary.get(b"A") {
                    action_strings(self, action, &mut values);
                }
            }
        }
        // C79 (owner decision, option C): bookmark targets are kept, so a
        // matched value in one must fail verification.
        for (id, _) in read_outline_titles(&self.document) {
            if let Ok(action) = self.document.get_dictionary(id).and_then(|i| i.get(b"A")) {
                action_strings(self, action, &mut values);
            }
        }
        values
    }

    /// Every decompressed stream in the file, for verification.
    ///
    /// Read from the document as it now stands rather than from the cached
    /// streams, which hold the bytes as they were read: a cached copy would
    /// make the scan report the very values this job removed. This is the third
    /// input of TRD section 69 -- a value can survive in a part of the file
    /// that no segment extraction reaches.
    fn raw_container_bytes(&self) -> Result<Vec<Vec<u8>>> {
        Ok(self.raw_container_scan()?.0)
    }

    fn raw_container_scan(&self) -> Result<(Vec<Vec<u8>>, usize)> {
        let mut objects = Vec::new();
        let mut unreadable = 0;
        for object in self.document.objects.values() {
            if let Object::Stream(stream) = object {
                if super::pdf_filters::is_image(stream) {
                    continue;
                }
                // A stream beyond the shared resource limit is refused rather
                // than handed to verification truncated (TRD 70.1 also applies
                // the limit while decoding).
                let decoded = super::pdf_filters::decode(stream, super::MAX_MEMBER_BYTES)?;
                if !decoded.complete {
                    unreadable += 1;
                }
                // What was read of an unreadable stream is still searched.
                objects.push(decoded.bytes);
            }
        }
        Ok((objects, unreadable))
    }

    fn raw_content_inspectable(&self) -> bool {
        true
    }

    fn verification_warnings(&self) -> Vec<crate::models::VerificationWarning> {
        let mut warnings = self.verification_warnings.clone();
        // F24 (D-180): a text page's own images are not OCR'd by default. This
        // warns without failing verification, as a page with a logo is common.
        let unread: Vec<u32> = self
            .ocr_assessments
            .values()
            .filter(|a| !a.requires_ocr && a.image_coverage > 0.0)
            .filter(|a| !self.ocr_read_pages.contains(&a.page))
            .map(|a| a.page)
            .collect();
        if !unread.is_empty() {
            warnings.push(crate::models::VerificationWarning::new(
                crate::models::verification_warning_code::GENERAL,
                unread.len(),
                format!(
                    "{} page(s) hold images whose text was not read, so no rule was applied to \
                     it; turn on \"PDF: run OCR on every page\" to read them: {:?}",
                    unread.len(),
                    unread
                ),
            ));
        }
        warnings
    }
}

impl PdfAdapter {
    /// Pages that contain no extractable text.
    #[cfg(test)] // housekeeping 2026-11-29: only tests call this
    pub fn pages_needing_ocr(&self) -> &[u32] {
        &self.needs_ocr
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    /// A stream that draws `fragments` as one `TJ` array, the way a generator
    /// splits a word for kerning.
    fn kerning_stream(fragments: &[&str]) -> Vec<u8> {
        let mut body = String::from("BT /F1 12 Tf 1 0 0 1 40 750 Tm [");
        for (index, fragment) in fragments.iter().enumerate() {
            if index > 0 {
                body.push_str("5 ");
            }
            body.push('(');
            body.push_str(fragment);
            body.push(')');
        }
        body.push_str("] TJ ET");
        body.into_bytes()
    }

    /// A stream that draws each piece as its own `Tj` call.
    fn separate_stream(pieces: &[&str]) -> Vec<u8> {
        let mut body = String::from("BT /F1 12 Tf 1 0 0 1 40 750 Tm ");
        for piece in pieces {
            body.push('(');
            body.push_str(piece);
            body.push_str(") Tj ");
        }
        body.push_str("ET");
        body.into_bytes()
    }

    /// Write one tag and apply the reflow it causes, the way
    /// `replace_segment_tagged` does.
    fn write_and_reflow(
        stream: &mut Vec<u8>,
        runs: &[TextRun],
        start: usize,
        end: usize,
        tag: &str,
        metrics: Option<&BTreeMap<String, FontMetrics>>,
    ) -> bool {
        let positions = line_positions(stream);
        let Some(write) = write_tag_at(stream, runs, start, end, tag, metrics) else {
            return false;
        };
        reflow_line_starts(stream, &positions, &[write]);
        true
    }

    #[test]
    fn a_word_split_for_kerning_is_recovered() {
        // The reported failure: the word was present but unfindable, because
        // every operand boundary was treated as a word boundary.
        let stream = kerning_stream(&["G", "u", "ide", "line", "s"]);
        let runs = collect_text_runs(&stream);

        assert_eq!(concat_runs(&runs), "Guidelines");
    }

    /// F16: a `%` comment runs to the end of its line, so a `<<`, `(` or `BI`
    /// written in one must not hide the text that follows.
    #[test]
    fn a_comment_does_not_hide_the_text_after_it() {
        for comment in ["% <<", "% (", "% <", "% BI x ID"] {
            let stream = format!("{comment}\nBT /F1 12 Tf 10 10 Td (SECRET) Tj ET").into_bytes();
            let runs = collect_text_runs(&stream);
            assert_eq!(concat_runs(&runs), "SECRET", "after {comment:?}");
        }
        // A `%` in a string is text, not a comment.
        let runs = collect_text_runs(b"BT (50% off) Tj ET");
        assert_eq!(concat_runs(&runs), "50% off");
    }

    /// F17/F59: an `/Info` dictionary written straight into the trailer, or an
    /// entry stored as its own object, is read like any other.
    #[test]
    fn a_direct_info_dictionary_and_indirect_entries_are_read() {
        use lopdf::dictionary;
        let mut direct = Document::with_version("1.7");
        direct.trailer.set(
            "Info",
            dictionary! { "Title" => Object::string_literal("Ana Lima report") },
        );
        normalise_info(&mut direct);
        assert_eq!(
            read_info_entries(&direct),
            vec![("Title".to_string(), "Ana Lima report".to_string())]
        );

        let mut indirect = Document::with_version("1.7");
        let author = indirect.add_object(Object::string_literal("Ana Lima"));
        let info = indirect.add_object(dictionary! { "Author" => author });
        indirect.trailer.set("Info", info);
        normalise_info(&mut indirect);
        assert_eq!(
            read_info_entries(&indirect),
            vec![("Author".to_string(), "Ana Lima".to_string())]
        );
    }

    /// F45: repeated full ranges keep one entry per code, the last one.
    #[test]
    fn a_unicode_map_holds_at_most_one_entry_per_code() {
        let mut map = String::from("100 beginbfrange\n");
        for n in 0..100u16 {
            map.push_str(&format!("<0000> <FFFF> <{n:04X}>\n"));
        }
        map.push_str("endbfrange");
        let entries = read_unicode_map(map.as_bytes(), 0xFFFF);
        assert_eq!(entries.len(), 0x1_0000);
        assert_eq!(entries[0], (0, "\u{63}".to_string()));
    }

    /// F37: a code the font renames to a glyph with no known character reads
    /// as U+FFFD, not as the Latin-1 letter it is not; a plain code still
    /// reads as Latin-1.
    #[test]
    fn a_renamed_code_with_no_known_character_is_unread() {
        use lopdf::dictionary;
        let document = Document::with_version("1.7");
        let font = dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "Encoding" => dictionary! {
                "Type" => "Encoding",
                "Differences" => vec![65.into(), Object::Name(b"g12".to_vec())],
            },
        };
        let codes = FontCodes::new(&document, &font);
        assert_eq!(decode_operand(b"(AB)", Some(&codes)).0, "\u{FFFD}B");
    }

    /// F53: alternate text in a property list is never redacted, so it is
    /// removed; the drawn text, other entries and inline image data stay.
    #[test]
    fn alternate_text_is_removed_from_property_lists() {
        use lopdf::dictionary;
        let stream = b"/Span <</Lang (en) /ActualText (SECRET) /Alt <FEFF0041> /E(X)>> BDC \
                       BT (shown) Tj ET EMC % /Alt (kept comment)\n\
                       BI /W 1 /H 1 ID /Alt (px) EI Q";
        let out = strip_inline_alternate_text(stream);
        assert_eq!(
            out,
            b"/Span <</Lang (en)   >> BDC \
              BT (shown) Tj ET EMC % /Alt (kept comment)\n\
              BI /W 1 /H 1 ID /Alt (px) EI Q"
                .to_vec()
        );

        let mut document = Document::with_version("1.7");
        let id = document.add_object(lopdf::dictionary! {
            "MC0" => lopdf::dictionary! { "ActualText" => Object::string_literal("SECRET"), "E" => 3 },
        });
        strip_alternate_text(&mut document);
        let outer = document.get_dictionary(id).unwrap();
        let inner = outer.get(b"MC0").unwrap().as_dict().unwrap();
        assert!(inner.get(b"ActualText").is_err());
        assert!(inner.get(b"E").is_ok(), "a number under /E is not text");
    }

    #[test]
    fn separate_operators_are_kept_apart() {
        // Joining these fused the text into `123-45-6789Email`, which broke
        // `\b` and let the SSN escape detection. Both runs are shown with no
        // positioning operator between them, so they must not fuse even
        // though they are adjacent.
        let stream = separate_stream(&["123-45-6789", "Email: x"]);
        let runs = collect_text_runs(&stream);

        assert_eq!(concat_runs(&runs), "123-45-6789\nEmail: x");
    }

    /// A word split across separately positioned fragments on the same line
    /// is one flowing line, and its word must be reconstructible.
    ///
    /// The real shape (from the 19-page document): two `BT` blocks, both with
    /// an absolute `Tm` on the same y, drawing `...full p` then `roposal...`.
    /// The separator the old rule inserted between them hid the word from
    /// every rule and it survived redaction.
    #[test]
    fn a_word_split_across_positioned_fragments_on_one_line_is_recovered() {
        let stream = b"BT /F6 12 Tf 1 0 0 1 149.66 432.05 Tm [(full )-381(p)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 196.49 432.05 Tm [(ropo)-6(sa)3(l )] TJ ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        assert_eq!(concat_runs(&runs), "full proposal ");
    }

    #[test]
    fn a_value_split_across_separate_operators_is_not_fused() {
        // Two runs under one `BT` with no positioning operator between them
        // are separate text objects; the pen never moved between them.
        let stream = separate_stream(&["guide", "lines"]);
        let runs = collect_text_runs(&stream);

        // The separator is present, so the word is not contiguous.
        assert_eq!(concat_runs(&runs), "guide\nlines");
    }

    #[test]
    fn a_run_carries_the_text_matrix_it_was_drawn_with() {
        // A tag has to be drawn where the value was, so the position in effect
        // when the run was shown must be recoverable from the stream.
        let stream = kerning_stream(&["guide", "lines"]);
        let runs = collect_text_runs(&stream);

        assert_eq!(runs.len(), 2);
        for run in &runs {
            assert_eq!(run.matrix, Some([1.0, 0.0, 0.0, 1.0, 40.0, 750.0]));
        }
    }

    #[test]
    fn a_run_carries_the_font_and_size_it_was_drawn_with() {
        let stream = kerning_stream(&["a"]);
        let runs = collect_text_runs(&stream);

        assert_eq!(runs[0].font.as_deref(), Some("F1"));
        assert_eq!(runs[0].font_size, Some(12.0));
    }

    #[test]
    fn a_later_tm_replaces_an_earlier_one() {
        // A page draws many lines; each run must report its own position, not
        // the first position on the page.
        let stream = b"BT /F1 12 Tf 1 0 0 1 40 750 Tm (first) Tj \
                       1 0 0 1 40 700 Tm (second) Tj ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].matrix, Some([1.0, 0.0, 0.0, 1.0, 40.0, 750.0]));
        assert_eq!(runs[1].matrix, Some([1.0, 0.0, 0.0, 1.0, 40.0, 700.0]));
    }

    #[test]
    fn td_moves_the_position_relative_to_the_line_start() {
        // `Td` is relative, so two of them compose. Treating each as absolute
        // would put the second line on top of the first.
        let stream = b"BT /F1 12 Tf 1 0 0 1 40 750 Tm 0 -50 Td (second) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);

        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].matrix, Some([1.0, 0.0, 0.0, 1.0, 40.0, 700.0]));
    }

    #[test]
    fn the_matrix_is_unknown_before_any_positioning_operator() {
        // Drawing a tag with a guessed position would place it in the wrong
        // place, so an unknown matrix must stay unknown and be reported.
        let stream = b"BT /F1 12 Tf (nowhere) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);

        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].matrix, None);
    }

    #[test]
    fn multi_block_positions_are_tracked() {
        // The reported case: a page whose header line is its own BT/ET block
        // drew every tag at the header's position. Each line's BT must reset
        // the state, and each line's own Tm must be the one reported.
        let stream = b"BT /F3 9.96 Tf 1 0 0 1 99.264 798 Tm [(header)] TJ ET\r\nQ\r\nq\r\nBT /F3 9.96 Tf 1 0 0 1 285.31 798 Tm [(Guidelines)5( for)] TJ ET\r\nQ\r\nBT /F6 12 Tf 1 0 0 1 99.264 454.01 Tm [(Total)] TJ ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        assert_eq!(runs.len(), 4, "got: {runs:?}");
        assert_eq!(runs[0].matrix, Some([1.0, 0.0, 0.0, 1.0, 99.264, 798.0]));
        assert_eq!(runs[1].matrix, Some([1.0, 0.0, 0.0, 1.0, 285.31, 798.0]));
        assert_eq!(runs[2].matrix, Some([1.0, 0.0, 0.0, 1.0, 285.31, 798.0]));
        assert_eq!(runs[3].matrix, Some([1.0, 0.0, 0.0, 1.0, 99.264, 454.01]));
    }

    /// A fixed tag is written inline, not silently turned into a blank.
    ///
    /// The reported defect: `replace_segment_tagged` blanked the value's bytes
    /// and drew the tag on top as an appended text object, so the extracted
    /// text showed a gap and the tag appeared detached from the line it
    /// replaced. The tag must be written INTO the operand the value occupied.
    #[test]
    fn a_fixed_tag_is_written_inline_rather_than_blanked() {
        let stream = kerning_stream(&["Fund: ", "guide", "lines", " for"]);
        let runs = collect_text_runs(&stream);

        // The occurrence's offsets in the segment text, as the pipeline's
        // `TaggedReplacement` carries them: "guidelines" starts at the length
        // of "Fund: ".
        let start = "Fund: ".chars().count();
        let end = start + "guidelines".chars().count();

        let mut rewritten = stream.clone();
        assert!(write_tag_at(&mut rewritten, &runs, start, end, "[REDACTED]", None).is_some());

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(!after.contains("guidelines"), "the value must be gone");
        assert!(
            after.contains("([REDACTED])"),
            "the tag must be written where the value was: {after}"
        );
        // The rest of the line survives, so the tag reads inline.
        assert!(after.contains("Fund: "), "the prefix must survive: {after}");
    }

    #[test]
    fn a_tag_longer_than_the_value_is_written_in_full() {
        // The reason the operand must grow: truncating the tag would lose the
        // information it carries.
        let stream = kerning_stream(&["total"]);
        let runs = collect_text_runs(&stream);

        let mut rewritten = stream.clone();
        assert!(write_tag_at(&mut rewritten, &runs, 0, 5, "[REDACTED-NOUN-0001]", None).is_some());

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(
            after.contains("([REDACTED-NOUN-0001])"),
            "the full tag must be written: {after}"
        );
        assert!(!after.contains("total"), "the value must be gone");
    }

    #[test]
    fn blanking_removes_only_the_matched_bytes() {
        let mut stream = kerning_stream(&["Fund: ", "guide", "lines", " for"]);
        let runs = collect_text_runs(&stream);
        assert!(concat_runs(&runs).contains("guidelines"));

        assert_eq!(blank_value(&mut stream, &runs, "guidelines"), 1);

        let after = concat_runs(&collect_text_runs(&stream));
        assert!(after.contains("Fund: "));
        assert!(after.contains(" for"));
        assert!(!after.contains("guidelines"));
    }

    #[test]
    fn blanking_leaves_every_operator_in_place() {
        // The fonts and layout survive only because nothing but the matched
        // bytes changes. Replacing the stream destroyed Identity-H fonts.
        let original = kerning_stream(&["keep ", "secret", " keep"]);
        let mut stream = original.clone();
        let runs = collect_text_runs(&stream);
        blank_value(&mut stream, &runs, "secret");

        assert_eq!(
            stream.len(),
            original.len(),
            "the stream length must not change"
        );
        assert!(stream.starts_with(b"BT /F1 12 Tf"));
        assert!(stream.ends_with(b"] TJ ET"));
        assert!(stream.windows(3).any(|w| w == b"/F1"));
    }

    /// The reported case: `total` survived while `guidelines` was removed.
    ///
    /// The real text is `Total requested funding:` where the capitalised word
    /// follows a newline. This reproduces the exact stream shape a generator
    /// emits for that line, then checks the blanking step handles it.
    #[test]
    fn a_capitalised_value_at_the_start_of_a_line_is_blanked() {
        let stream = separate_stream(&["Total requested funding:  500,000 $"]);
        let runs = collect_text_runs(&stream);

        let joined = concat_runs(&runs);
        assert!(
            joined.contains("Total"),
            "the value must be present: {joined:?}"
        );

        // The matcher reports the exact case it matched.
        let blanked = blank_value(&mut stream.clone(), &runs, "Total");
        assert_eq!(blanked, 1, "a capitalised occurrence must be blanked");
    }

    /// The user's expected result: the tag appears inline, in place of the
    /// value, on a line drawn across several operands.
    ///
    /// `Total requested funding` is split for kerning across one `TJ` array,
    /// so the tag is written into the first covered operand and the rest of
    /// the line survives untouched.
    #[test]
    fn a_labelled_tag_is_written_where_the_value_was() {
        let stream = kerning_stream(&["Tota", "l re", "que", "sted ", "funding"]);
        let runs = collect_text_runs(&stream);

        let mut rewritten = stream.clone();
        assert!(write_tag_at(&mut rewritten, &runs, 0, 5, "[REDACTED-NOUN-0001]", None).is_some());

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(!after.contains("Total"), "the value must be gone: {after}");
        assert!(
            after.contains("[REDACTED-NOUN-0001]"),
            "the tag must be written: {after}"
        );
        // The rest of the line survives, so the tag reads inline.
        assert!(
            after.contains("funding"),
            "the suffix must survive: {after}"
        );
    }

    #[test]
    fn two_occurrences_each_get_the_tag_at_their_own_position() {
        // Two entries, one per occurrence, applied right to left: the second
        // occurrence's write must not land inside the first's tag, and neither
        // occurrence may shift the other's remaining text.
        let stream = kerning_stream(&["Total re", "quested ", "funding ", "Total co"]);
        let runs = collect_text_runs(&stream);
        let joined = concat_runs(&runs);

        // The occurrences' offsets in the segment text.
        let first_start = joined.find("Total").expect("first");
        let second_start =
            joined[first_start + 5..].find("Total").expect("second") + first_start + 5;

        let mut rewritten = stream.clone();
        // Right to left: the later occurrence first.
        assert!(write_tag_at(
            &mut rewritten,
            &runs,
            second_start,
            second_start + 5,
            "[REDACTED-NOUN-0001]",
            None
        )
        .is_some());
        assert!(write_tag_at(
            &mut rewritten,
            &runs,
            first_start,
            first_start + 5,
            "[REDACTED-NOUN-0001]",
            None
        )
        .is_some());

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert_eq!(
            after.matches("[REDACTED-NOUN-0001]").count(),
            2,
            "both occurrences must carry the tag: {after}"
        );
        assert_eq!(after.matches("Total").count(), 0, "got: {after}");
        // Neither occurrence shifted the other's remaining text.
        assert!(after.contains("funding"), "got: {after}");
        assert!(after.contains("co"), "got: {after}");
    }

    #[test]
    fn a_tag_with_parentheses_is_escaped_when_written_inline() {
        let stream = kerning_stream(&["total"]);
        let runs = collect_text_runs(&stream);

        let mut rewritten = stream.clone();
        assert!(write_tag_at(&mut rewritten, &runs, 0, 5, "a(b)c", None).is_some());

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(after.contains(r"a\(b\)c"), "got: {after}");
        // The stream must stay balanced: the written escape keeps the counts
        // of `(` and `)` equal.
        assert_eq!(
            after.matches('(').count(),
            after.matches(')').count(),
            "the operand must stay balanced: {after}"
        );
    }

    #[test]
    fn a_lower_case_value_mid_sentence_is_blanked() {
        let stream = separate_stream(&["divided by total population)"]);
        let runs = collect_text_runs(&stream);

        assert_eq!(blank_value(&mut stream.clone(), &runs, "total"), 1);
    }

    /// A multi-byte character before the value must not shift the blanking.
    ///
    /// The reported defect: `Total` in a real 19-page document lost only
    /// `otal`, and the leading `T` stayed in the output. The page held a
    /// decoded byte >= 0x80 a few characters before the value, which becomes a
    /// multi-byte character in the joined text. `find` then returned a **byte**
    /// offset while the run offsets were accumulated in **characters**, the two
    /// disagreed by exactly one, and the blanked range was shifted by that
    /// character.
    #[test]
    fn a_multibyte_character_before_the_value_does_not_shift_the_blanking() {
        // `ÃƒÆ’Ã‚Â©` is one stream byte (0xE9) and two bytes once it is a char, so the
        // joined text's byte offsets diverge from its character offsets.
        let mut stream = kerning_stream(&["caf\u{e9} ", "Tota", "l re", "que"]);
        let runs = collect_text_runs(&stream);
        let joined = concat_runs(&runs);
        assert!(
            joined.contains("Total"),
            "the value must be present: {joined:?}"
        );

        assert_eq!(blank_value(&mut stream, &runs, "Total"), 1);

        let after = concat_runs(&collect_text_runs(&stream));
        assert!(!after.contains("otal"), "got: {after:?}");
        // The leading `T` must be gone too: `T   ` (a surviving T over blanked
        // bytes) is exactly the defect, and `!contains("Total")` passes
        // vacuously while it is there.
        assert!(!after.contains('T'), "the leading T survived: {after:?}");
    }

    /// A value inside a `TJ` array split for kerning must still be blanked.
    #[test]
    fn a_value_split_for_kerning_is_blanked() {
        let stream = kerning_stream(&["Tot", "al", " requested"]);
        let runs = collect_text_runs(&stream);

        let joined = concat_runs(&runs);
        assert_eq!(joined, "Total requested");

        let mut stream = stream;
        assert_eq!(blank_value(&mut stream, &runs, "Total"), 1);
        assert!(!concat_runs(&collect_text_runs(&stream)).contains("Total"));
    }

    #[test]
    fn a_replacement_of_a_different_length_is_handled() {
        // A tag can differ in length from what it replaced, so a positional
        // comparison alone cannot recover the removed value.
        let page_text = "card 4111 1111 1111 1111 here";
        let new_content = "card [REDACTED] here";
        assert_ne!(page_text.len(), new_content.len());

        let values = removed_values(page_text, new_content);
        assert!(
            values.iter().any(|value| value == "4111 1111 1111 1111"),
            "the removed value must be recovered, got {values:?}"
        );
    }

    #[test]
    fn removed_values_finds_every_distinct_value() {
        let page_text = "SSN 123-45-6789 and card 4111 1111 1111 1111 here";
        let new_content = "SSN [REDACTED] and card [REDACTED] here";

        let values = removed_values(page_text, new_content);

        assert!(values.iter().any(|v| v == "123-45-6789"));
        assert!(values.iter().any(|v| v == "4111 1111 1111 1111"));
    }

    #[test]
    fn removed_values_ignores_a_single_character() {
        // Blanking every "a" in a document would destroy it, so a one-character
        // difference is not treated as a value worth searching for.
        assert!(removed_values("a b c", "a X c").is_empty());
    }

    #[test]
    fn escapes_are_decoded() {
        let stream = b"BT (a\\(b\\)c) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);

        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "a(b)c");
    }

    #[test]
    fn a_hex_string_is_not_treated_as_text() {
        // A hex string holds glyph indices, so a rule must never match in it.
        let stream = b"BT <48656C6C6F> Tj ET".to_vec();
        let runs = collect_text_runs(&stream);

        assert!(runs.is_empty() || !runs[0].text.contains("Hello"));
    }

    /// The absolute `Tm` span a reflow rewrite locates is recorded.
    #[test]
    fn a_run_carries_the_absolute_tm_span_the_reflow_rewrites() {
        let stream = b"BT /F3 9.96 Tf 1 0 0 1 99.264 798 Tm [(header)] TJ ET".to_vec();
        let tm = line_positions(&stream)[0];
        assert_eq!(tm.values, [1.0, 0.0, 0.0, 1.0, 99.264, 798.0]);
        // The span points at the `99.264` operand itself.
        let x_text = std::str::from_utf8(&stream[tm.x_span.0..tm.x_span.1]).expect("utf-8");
        assert_eq!(x_text, "99.264");
    }

    /// A tag wider than the value moves the text that follows it on its line
    /// right by the width the tag adds.
    ///
    /// The real Word shape: every fragment is its own `BT` block with an
    /// absolute `Tm`. Without the move the tag's glyphs sit on top of the
    /// text in the later block, because that block's `Tm` does not follow the
    /// tag.
    fn subset_metrics(base_font: &str, widths: Vec<f32>) -> BTreeMap<String, FontMetrics> {
        let mut metrics = BTreeMap::new();
        metrics.insert(
            "F1".to_string(),
            FontMetrics {
                first_char: 32,
                widths,
                missing_width: 500.0,
                base_font: base_font.to_string(),
                // A typical body font's box, as its descriptor would report it.
                ascent: 0.891,
                descent: 0.216,
                by_char: BTreeMap::new(),
            },
        );
        metrics
    }

    #[test]
    fn a_subset_without_the_tag_glyphs_does_not_cover_it() {
        // Space and 'a'..'z' only; `[`, digits and capitals are zero-width.
        let mut widths = vec![0.0; 95];
        widths[0] = 220.0;
        for code in b'a'..=b'z' {
            widths[(code - 32) as usize] = 500.0;
        }
        let metrics = subset_metrics("ABCDEE+Cambria", widths);
        let font = &metrics["F1"];
        assert!(font.covers("proposal"));
        assert!(!font.covers("[REDACTED]"));
        // Out of range counts as missing only for an embedded subset.
        let short = subset_metrics("ABCDEE+Calibri", vec![226.0]);
        assert!(!short["F1"].covers("A"));
        let unembedded = subset_metrics("TimesNewRomanPSMT", vec![250.0]);
        assert!(unembedded["F1"].covers("A"));
    }

    #[test]
    fn a_tag_the_font_cannot_draw_is_written_in_a_standard_font() {
        // A base-font name NO installed font matches, but which the
        // standard-14 picker reads as serif+bold: the system-font path
        // returns nothing and the Times-Bold fallback runs. (On a machine
        // with real fonts installed, a plausible name like `ABCDEE+Cambria`
        // would resolve to the real Cambria -- the point of this test is the
        // LAST-RESORT path, so the family is deliberately unmatchable.)
        let stream = b"BT /F1 36 Tf 1 0 0 1 72 700 Tm [(Full Project Proposal)] TJ ET".to_vec();
        let runs = collect_text_runs(&stream);
        let mut widths = vec![500.0; 95];
        for code in *b"[]01REDANOU" {
            widths[(code - 32) as usize] = 0.0;
        }
        let metrics = subset_metrics("ZzQxwv+UnmatchableSerif-Bold", widths);

        let mut rewritten = stream.clone();
        let write = write_tag_at(&mut rewritten, &runs, 13, 21, "[NOUN-0001]", Some(&metrics))
            .expect("tag written");

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert_eq!(
            write.fallback.map(|(_, base_font)| base_font),
            Some("Times-Bold".to_string())
        );
        assert!(
            after.contains("/RdxTimesB "),
            "the tag is drawn in the fallback font: {after}"
        );
        assert!(after.contains("([NOUN-0001]) Tj"), "got: {after}");
        assert!(
            !after.contains("Proposal"),
            "the value must be gone: {after}"
        );
        // The tag is scaled so its box fits inside the value's own line box:
        // Times-Bold's reader metrics (ascent 1044, descent 341) are taller than
        // Cambria-Bold's (891/216), so the tag is drawn smaller than the value
        // and can end up narrower than it. Nothing may be left behind either
        // way: no `Tz` scale, no empty operand.
        assert!(write.refitted);
        assert!(
            !after.contains(" Tz"),
            "no horizontal scale may be introduced: {after}"
        );
        assert!(
            !after.contains("()"),
            "no empty operand may be left: {after}"
        );
        // The rewritten stream still reads as the same line with the tag in it.
        let text = concat_runs(&collect_text_runs(after.as_bytes()));
        assert!(
            text.contains("Full Project") && text.contains("[NOUN-0001]"),
            "got: {text}"
        );
    }

    /// Without a descriptor a reader guesses the font's height and style: it
    /// drew Calibri tags in a Times look-alike and put each tag's box over the
    /// line above.
    #[test]
    fn a_system_tag_font_carries_a_descriptor_and_a_standard_one_does_not() {
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let page_id = *adapter.document.get_pages().get(&1).expect("page 1");
        let number = |dictionary: &lopdf::Dictionary, key: &[u8]| -> f32 {
            dictionary
                .get(key)
                .and_then(Object::as_float)
                .expect("a number")
        };

        for system in system_fonts::table().values() {
            let name = system.base_font.as_str();
            adapter
                .add_fallback_fonts(page_id, &[("RdxUnderTest", name)])
                .expect("font added");
            let fonts = adapter.document.get_page_fonts(page_id).expect("fonts");
            let font = fonts[b"RdxUnderTest".as_slice()];
            let id = font
                .get(b"FontDescriptor")
                .and_then(Object::as_reference)
                .unwrap_or_else(|_| panic!("{name} has no indirect /FontDescriptor"));
            let descriptor = adapter.document.get_dictionary(id).expect("descriptor");

            assert_eq!(
                descriptor.get(b"FontName").and_then(Object::as_name).ok(),
                Some(name.as_bytes()),
                "the descriptor must name its font"
            );
            assert!((number(descriptor, b"Ascent") - system.ascent()).abs() < 0.01);
            assert!((number(descriptor, b"Descent") + system.descent()).abs() < 0.01);
            for key in [&b"StemV"[..], b"CapHeight", b"ItalicAngle"] {
                number(descriptor, key);
            }
            let bbox = descriptor
                .get(b"FontBBox")
                .and_then(Object::as_array)
                .expect("a box");
            assert_eq!(bbox.len(), 4);

            let flags = descriptor
                .get(b"Flags")
                .and_then(Object::as_i64)
                .expect("flags");
            // Some families, such as DejaVu on Linux, call the slanted face oblique.
            let lower = name.to_ascii_lowercase();
            let italic = lower.contains("italic") || lower.contains("oblique");
            assert_eq!(flags & 64 != 0, italic, "{name} italic flag");
            assert!(flags & 32 != 0, "{name} uses a Latin encoding");
        }

        adapter
            .add_fallback_fonts(page_id, &[("RdxTimes", "Times-Roman")])
            .expect("font added");
        if !system_fonts::table().contains_key("Times-Roman") {
            let fonts = adapter.document.get_page_fonts(page_id).expect("fonts");
            assert!(!fonts[b"RdxTimes".as_slice()].has(b"FontDescriptor"));
        }
    }

    #[test]
    fn a_fallback_tag_mid_line_keeps_the_surrounding_font() {
        // A second, wider line gives the tagged line room to grow; without it
        // the tagged line would BE the page's justified edge and the tag would
        // fit the value's width exactly (delta 0), which would say nothing
        // about the move under test.
        let stream = b"BT /F1 12 Tf 1 0 0 1 72 700 Tm (a Proposal and more) Tj ET\r\n\
                       BT /F1 12 Tf 1 0 0 1 72 660 Tm (a considerably longer line defines the text edge) Tj ET"
            .to_vec();
        let runs = collect_text_runs(&stream);
        let mut widths = vec![500.0; 95];
        widths[(b'[' - 32) as usize] = 0.0;
        let metrics = subset_metrics("ABCDEE+Calibri", widths);
        let mut rewritten = stream.clone();
        let write = write_tag_at(&mut rewritten, &runs, 2, 10, "[NOUN-0001]", Some(&metrics))
            .expect("tag written");
        let after = String::from_utf8(rewritten).expect("utf-8");
        // The surrounding text keeps its own font and size; the tag is drawn
        // in the fallback font. On a machine with fonts installed, Calibri
        // resolves to the REAL Calibri under a per-font resource name derived
        // from the font's own name; on a bare machine it falls back to
        // Helvetica (`RdxHelv`). Either way the font is switched only around
        // the tag, and the switch-back restores `/F1`.
        let per_font = system_fonts::closest_system_font("ABCDEE+Calibri")
            .map(|font| system_fonts::resource_name(&font.base_font));
        let switched = match per_font {
            Some(name) => after.contains(&format!("(a ) Tj /{name} ")),
            None => after.contains("(a ) Tj /RdxHelv "),
        };
        assert!(switched, "got: {after}");
        assert!(
            after.contains("([NOUN-0001]) Tj /F1 12 Tf ( and more) Tj"),
            "got: {after}"
        );
        assert!(write.refitted);
        assert!(
            write.delta > 0.0,
            "the following text moves by the width added"
        );
        assert!(
            !after.contains(" Tz"),
            "no horizontal scale may be introduced: {after}"
        );
        // The fallback names a real font, whichever path ran.
        if let Some((_, base_font)) = &write.fallback {
            assert!(
                base_font.contains("Calibri") || base_font.contains("Helvetica"),
                "the fallback should be Calibri (system) or Helvetica (standard-14): {base_font}"
            );
        } else {
            panic!("a font that cannot draw the tag must produce a fallback");
        }
    }

    #[test]
    fn a_tag_the_font_can_draw_keeps_the_font() {
        // A wider second line gives the tagged line room, so the tag is drawn
        // at full size and no font switch is needed. Without it the tagged
        // line would be the page's justified edge and the tag would be scaled
        // to the value's width.
        let stream = b"BT /F1 12 Tf 1 0 0 1 72 700 Tm (a proposal here) Tj ET\r\n\
                       BT /F1 12 Tf 1 0 0 1 72 660 Tm (a considerably longer line defines the text edge) Tj ET"
            .to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();
        let write = write_tag_at(&mut rewritten, &runs, 2, 10, "[REDACTED]", Some(&metrics))
            .expect("tag written");
        assert!(write.fallback.is_none());
        let after = String::from_utf8(rewritten).expect("utf-8");
        // Drawn at full size in the page's own font, so no `Tf` change is
        // introduced at all.
        assert!(
            after.contains("(a ) Tj ([REDACTED]) Tj ( here) Tj"),
            "got: {after}"
        );
        assert!(
            !after.contains("proposal"),
            "the value must be gone: {after}"
        );
    }

    #[test]
    fn a_wider_tag_moves_the_following_block() {
        // A wider line on another baseline defines the page's justified edge,
        // so the tagged line has room to grow and the text that follows the
        // tag moves. Without it the tagged line -- whose own ':' is the
        // page's widest text -- would be the justified edge, the tag would fit
        // the value's width, and nothing would move.
        let stream = b"BT /F6 12 Tf 1 0 0 1 99.264 454.01 Tm 0 g 0 G [(Tota)3(l)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 213.77 454.01 Tm 0 g 0 G [(:)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 99 400 Tm 0 g 0 G [(a much longer body line that defines the justified text edge)] TJ ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        // Widths in 1/1000 em, indexed from `FirstChar` 32: index 0 is the
        // space, and every other character falls back to `missing_width`.
        let mut metrics = BTreeMap::new();
        metrics.insert(
            "F6".to_string(),
            FontMetrics {
                first_char: 32,
                widths: vec![250.0],
                missing_width: 500.0,
                base_font: String::new(),
                ascent: 0.891,
                descent: 0.216,
                by_char: BTreeMap::new(),
            },
        );

        let mut rewritten = stream.clone();
        assert!(write_and_reflow(
            &mut rewritten,
            &runs,
            0,
            5,
            "[REDACTED]",
            Some(&metrics)
        ));

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(after.contains("([REDACTED]) Tj"), "got: {after}");
        // The value is 5 characters (2.5em = 30pt) and the tag 10 (5em = 60pt),
        // so the text that follows moves right by 30pt, 213.77 -> 243.77.
        assert!(
            after.contains("1 0 0 1 243.77 454.01 Tm"),
            "the line must move: {after}"
        );
        assert!(!after.contains(" Tz"), "no horizontal scale: {after}");
        assert!(!after.contains("()"), "no empty operand: {after}");
    }

    /// A tag narrower than the value moves the text that follows it back, so
    /// the shorter tag leaves no gap.
    #[test]
    fn a_narrower_tag_moves_the_following_text_back() {
        let stream = b"BT /F6 12 Tf 1 0 0 1 40 750 Tm [(verylongvalue)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 300 750 Tm [(next)] TJ ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        let mut metrics = BTreeMap::new();
        metrics.insert(
            "F6".to_string(),
            FontMetrics {
                first_char: 32,
                widths: vec![250.0],
                missing_width: 500.0,
                base_font: String::new(),
                ascent: 0.891,
                descent: 0.216,
                by_char: BTreeMap::new(),
            },
        );

        let mut rewritten = stream.clone();
        assert!(write_and_reflow(
            &mut rewritten,
            &runs,
            0,
            13,
            "[R]",
            Some(&metrics)
        ));

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(after.contains("([R])"), "got: {after}");
        // The value is 13 characters (6.5em = 78pt) and the tag 3 (1.5em =
        // 18pt), so the text that follows moves back by 60pt, 300 -> 240.
        assert!(
            after.contains("1 0 0 1 240 750 Tm"),
            "the following block must move back: {after}"
        );
    }

    /// An adapter whose page 1 content is `stream`, with `metrics` as the
    /// page's font widths, so `restore_segment` can be driven without a file.
    fn adapter_with_page(stream: &[u8], metrics: BTreeMap<String, FontMetrics>) -> PdfAdapter {
        let mut document = Document::with_version("1.7");
        let content_id = document.add_object(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            stream.to_vec(),
        ));
        let mut page = lopdf::Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("MediaBox", box_object(0, 0, 612, 792));
        page.set("Contents", Object::Reference(content_id));
        let page_id = document.add_object(page);

        let mut pages = lopdf::Dictionary::new();
        pages.set("Type", Object::Name(b"Pages".to_vec()));
        pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages.set("Count", Object::Integer(1));
        let pages_id = document.add_object(pages);
        if let Ok(Object::Dictionary(page)) = document.get_object_mut(page_id) {
            page.set("Parent", Object::Reference(pages_id));
        }

        let mut catalog = lopdf::Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        let catalog_id = document.add_object(catalog);
        document.trailer.set("Root", Object::Reference(catalog_id));

        let mut adapter = adapter_for(document);
        adapter.page_streams.insert(1, stream.to_vec());
        adapter.font_metrics.insert(1, metrics);
        adapter
    }

    /// The first content stream of an adapter's page 1, as text.
    fn page_content(adapter: &PdfAdapter) -> String {
        let pages = PdfAdapter::page_ids(&adapter.document);
        let mut out = Vec::new();
        for id in adapter.document.get_page_contents(pages[0]) {
            if let Ok(Object::Stream(stream)) = adapter.document.get_object(id) {
                out.extend_from_slice(&stream.content);
            }
        }
        String::from_utf8(out).expect("utf-8")
    }

    /// A page's font widths for the restore tests: one font, every glyph half
    /// an em.
    fn restore_metrics() -> BTreeMap<String, FontMetrics> {
        let mut metrics = BTreeMap::new();
        metrics.insert(
            "F6".to_string(),
            FontMetrics {
                first_char: 32,
                widths: vec![250.0],
                missing_width: 500.0,
                base_font: String::new(),
                ascent: 0.891,
                descent: 0.216,
                by_char: BTreeMap::new(),
            },
        );
        metrics
    }

    /// Restoring puts a line's geometry back: the fragment that followed the
    /// tag -- its own `BT` and absolute `Tm`, so it does not re-flow when the
    /// tag is written -- returns to the x it started at.
    ///
    /// Without this the restored document carries the REDACTED line's geometry:
    /// the text comes back exactly while every word after the tag stays where
    /// the tag pushed it, which reads as a gap in the line.
    #[test]
    fn restoring_a_wider_tag_pulls_the_following_fragment_back() {
        let stream = b"BT /F6 12 Tf 1 0 0 1 99.264 454.01 Tm 0 g 0 G [(Tota)3(l)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 213.77 454.01 Tm 0 g 0 G [(:)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 99 400 Tm 0 g 0 G [(a much longer body line that defines the justified text edge)] TJ ET"
            .to_vec();
        let metrics = restore_metrics();

        // The tag is written the way the redaction writes it, and the tail
        // fragment moves right by the width the tag adds (30pt).
        let runs = collect_text_runs(&stream);
        let mut redacted = stream.clone();
        assert!(write_and_reflow(
            &mut redacted,
            &runs,
            0,
            5,
            "[REDACTED]",
            Some(&metrics)
        ));
        let redacted_text = String::from_utf8(redacted.clone()).expect("utf-8");
        assert!(
            redacted_text.contains("1 0 0 1 243.77 454.01 Tm"),
            "the tail must move first: {redacted_text}"
        );

        let mut adapter = adapter_with_page(&redacted, metrics.clone());
        adapter
            .restore_segment(
                "page1",
                "",
                &[RestorePair {
                    tag: "[REDACTED]".to_string(),
                    original: "Total".to_string(),
                }],
            )
            .expect("restore");
        let restored = page_content(&adapter);
        assert!(
            restored.contains("(Total)"),
            "the value must be back: {restored}"
        );
        assert!(
            restored.contains("1 0 0 1 213.77 454.01 Tm"),
            "the tail must move back to 213.77: {restored}"
        );
    }

    /// A tag NARROWER than the value pulls the tail LEFT, so restoring must
    /// push it back right, or the value overlaps the text that follows it.
    #[test]
    fn restoring_a_narrower_tag_pushes_the_following_fragment_back() {
        let stream = b"BT /F6 12 Tf 1 0 0 1 40 750 Tm [(verylongvalue)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 300 750 Tm [(next)] TJ ET"
            .to_vec();
        let metrics = restore_metrics();

        let runs = collect_text_runs(&stream);
        let mut redacted = stream.clone();
        assert!(write_and_reflow(
            &mut redacted,
            &runs,
            0,
            13,
            "[R]",
            Some(&metrics)
        ));
        let redacted_text = String::from_utf8(redacted.clone()).expect("utf-8");
        assert!(
            redacted_text.contains("1 0 0 1 240 750 Tm"),
            "the tail must move back first: {redacted_text}"
        );

        let mut adapter = adapter_with_page(&redacted, metrics.clone());
        adapter
            .restore_segment(
                "page1",
                "",
                &[RestorePair {
                    tag: "[R]".to_string(),
                    original: "verylongvalue".to_string(),
                }],
            )
            .expect("restore");
        let restored = page_content(&adapter);
        assert!(
            restored.contains("(verylongvalue)"),
            "the value must be back: {restored}"
        );
        assert!(
            restored.contains("1 0 0 1 300 750 Tm"),
            "the tail must move back to 300: {restored}"
        );
    }

    /// A tag only moves the line it was on: a later line keeps its position.
    #[test]
    fn a_tag_only_moves_the_line_it_was_on() {
        let stream = b"BT /F6 12 Tf 1 0 0 1 40 750 Tm [(Total)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 200 700 Tm [(next line)] TJ ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        let mut metrics = BTreeMap::new();
        metrics.insert(
            "F6".to_string(),
            FontMetrics {
                first_char: 32,
                widths: vec![250.0],
                missing_width: 500.0,
                base_font: String::new(),
                ascent: 0.891,
                descent: 0.216,
                by_char: BTreeMap::new(),
            },
        );

        let mut rewritten = stream.clone();
        assert!(write_and_reflow(
            &mut rewritten,
            &runs,
            0,
            5,
            "[REDACTED]",
            Some(&metrics)
        ));

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(
            after.contains("1 0 0 1 200 700 Tm"),
            "a later line must keep its position: {after}"
        );
    }

    /// Unknown widths write the tag without a reflow: nothing is guessed at.
    #[test]
    fn unknown_widths_write_the_tag_without_a_reflow() {
        let stream = b"BT /F6 12 Tf 1 0 0 1 40 750 Tm [(Total)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 200 750 Tm [(next)] TJ ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        let mut rewritten = stream.clone();
        assert!(write_and_reflow(
            &mut rewritten,
            &runs,
            0,
            5,
            "[REDACTED]",
            None
        ));

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(
            after.contains("1 0 0 1 200 750 Tm"),
            "no widths, no move: {after}"
        );
        assert!(!after.contains("Total"), "the value must be gone: {after}");
    }

    /// A superscript on the tag's line moves with it.
    ///
    /// The `th` of `5th` is drawn at a smaller size and raised above the
    /// baseline, so a strict baseline comparison would leave it in place while
    /// the rest of the line moved and it ended up on top of the text that
    /// follows the tag.
    #[test]
    fn a_superscript_on_the_line_moves_with_it() {
        // The last line gives the tagged line room to grow (the tagged line's
        // own 'of' fragment would otherwise be the page's justified edge and
        // nothing would move). It must extend far enough that the room exceeds
        // the full move of 16.56pt.
        let stream = b"BT /F3 11.04 Tf 1 0 0 1 294.19 56.76 Tm [(proje)5(c)4(t)] TJ ET\r\n\
                       BT /F3 11.04 Tf 1 0 0 1 372.19 56.76 Tm [(5)] TJ ET\r\n\
                       BT /F3 6.96 Tf 1 0 0 1 377.83 60.72 Tm -0.05 Tc[(th)] TJ ET\r\n\
                       BT /F3 11.04 Tf 1 0 0 1 386.26 56.76 Tm [(of)] TJ ET\r\n\
                       BT /F3 11.04 Tf 1 0 0 1 99 30 Tm [(a much longer body line that defines the justified text edges here)] TJ ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        let mut metrics = BTreeMap::new();
        metrics.insert(
            "F3".to_string(),
            FontMetrics {
                first_char: 32,
                widths: vec![250.0],
                missing_width: 500.0,
                base_font: String::new(),
                ascent: 0.891,
                descent: 0.216,
                by_char: BTreeMap::new(),
            },
        );

        let mut rewritten = stream.clone();
        assert!(write_and_reflow(
            &mut rewritten,
            &runs,
            0,
            7,
            "[REDACTED]",
            Some(&metrics)
        ));

        let after = String::from_utf8(rewritten).expect("utf-8");
        // "project" is 7 characters (7 x 500/1000 x 11.04 = 38.64pt) and the
        // tag 10 (55.2pt), so the line moves right by 16.56pt.
        assert!(
            after.contains("1 0 0 1 388.75 56.76 Tm"),
            "the 5 block must move: {after}"
        );
        assert!(
            after.contains("1 0 0 1 394.39 60.72 Tm"),
            "the superscript must move: {after}"
        );
        assert!(
            after.contains("1 0 0 1 402.82 56.76 Tm"),
            "the of block must move: {after}"
        );
    }

    /// The font switch a tag was drawn with is found, so restoring can remove
    /// it and draw the value in the page's own font.
    #[test]
    fn the_font_switch_before_a_tag_is_located() {
        let stream =
            b"BT /F2 36 Tf [(Full Pr)] TJ /RdxTimes 11.8 Tf (TAG) Tj /F2 36 Tf [( )] TJ ET";
        let at = stream
            .windows(5)
            .position(|window| window == b"(TAG)")
            .expect("the tag operand");
        // Both the token start and the body start must find it.
        for offset in [at, at + 1] {
            let found = preceding_font_switch(stream, offset).expect("a font switch");
            assert_eq!(&stream[found..found + 9], b"/RdxTimes");
        }
    }

    /// A tag drawn in the page's own font has no switch to remove, so a plain
    /// operand reports none.
    #[test]
    fn no_font_switch_is_reported_for_a_plain_operand() {
        let stream = b"BT /F2 36 Tf [(Full )(TAG)( here)] TJ ET";
        let at = stream
            .windows(5)
            .position(|window| window == b"(TAG)")
            .expect("the tag operand");
        assert!(preceding_font_switch(stream, at).is_none());
    }

    /// Every fallback font a base font can map to has the same family.
    #[test]
    fn a_fallback_matches_the_family_of_the_base_font() {
        let serif = |name: &str| FallbackFont::closest_to(name).base_font;
        assert_eq!(serif("ABCDEE+Cambria"), "Times-Roman");
        assert_eq!(serif("ABCDEE+Cambria-Bold"), "Times-Bold");
        assert_eq!(serif("ABCDEE+Calibri"), "Helvetica");
        assert_eq!(serif("ABCDEE+Calibri-Bold"), "Helvetica-Bold");
        assert_eq!(serif("ABCDEE+Carlito"), "Helvetica");
        assert_eq!(serif("TimesNewRomanPSMT"), "Times-Roman");
    }

    /// The font size the tag was drawn at, read back from the stream.
    fn drawn_tag_size(stream: &[u8]) -> Option<f32> {
        let text = String::from_utf8_lossy(stream);
        let at = text.find("([REDACTED")?;
        let head = &text[..at];
        let tf = head.rfind(" Tf")?;
        let mut tokens = head[..tf].split_whitespace().rev();
        tokens.next()?.parse().ok()
    }

    /// The label must not cross the page's right border: a tag that would is
    /// scaled down until it fits in the space from the value's left edge to
    /// the border.
    #[test]
    fn a_tag_that_would_cross_the_right_border_is_scaled_to_fit() {
        let stream = b"BT /F1 12 Tf 1 0 0 1 500 700 Tm (proposal here) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        // Every character is 0.5 em, so `proposal` is 48 pt and the tag 60 pt.
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();
        let write = write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 520.0, 792.0]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        assert!(write.refitted);
        let size = drawn_tag_size(&rewritten).expect("a tag size");
        let right = 500.0 + 10.0 * 0.5 * size;
        assert!(
            right <= 520.0 + 0.05,
            "the tag must end at or before 520, got {right} (size {size})"
        );
    }

    /// The label must not cross the page's top border.
    #[test]
    fn a_tag_that_would_cross_the_top_border_is_scaled_to_fit() {
        let stream = b"BT /F1 12 Tf 1 0 0 1 100 780 Tm (proposal here) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        // A zero width for `[` forces the fallback font, whose ascent is what
        // the top border is checked against.
        let mut widths = vec![500.0; 95];
        widths[(b'[' - 32) as usize] = 0.0;
        let metrics = subset_metrics("ABCDEE+Cambria", widths);
        let mut rewritten = stream.clone();
        write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 612.0, 785.0]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        // Times ascent 683/1000 em.
        let top = 780.0 + 0.683 * size;
        assert!(
            top <= 785.0 + 0.05,
            "the tag must end at or below 785, got {top} (size {size})"
        );
    }

    /// A replacement may grow a line into the page's margin only up to the
    /// margin limit (TRD section 29.1), never to the page edge.
    ///
    /// The reported defect: a full-width running header whose two tags consumed
    /// the whole margin ended 1 pt from the edge of the page, which reads as
    /// text running off the page.
    ///
    /// The legibility floor changed what this page's single line does. Under the justified-edge
    /// rule (TRD section 29.1 item 4) the limit was the page's widest text, so the
    /// line WAS the justified edge and the tag got no room: it fitted the value's
    /// width and the line did not move. This tag is 4.8 pt, so the OLD
    /// assertions were:
    ///
    ///     assert_eq!(write.delta, 0.0, "a justified line does not move");
    ///     assert!((right - 508.0).abs() <= 0.05, "the line must keep its
    ///         original right edge 508");
    ///     assert!(size < 12.0, "the tag must be scaled rather than push the
    ///         line");
    ///
    /// The floor keeps that fit for a tag already at or above 6 pt, but a tag below
    /// it may use TRD section 29.1 item 4's second clause and grow into the right
    /// margin, up to the margin limit, so it reaches the floor. 4.8 pt is below
    /// the floor, so the tag is raised to 6 pt and the line moves by the width
    /// the raised tag added.
    #[test]
    fn a_justified_line_raises_a_sub_floor_tag_into_the_margin() {
        let stream = b"BT /F1 12 Tf 1 0 0 1 460 700 Tm (proposal) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();
        let page = [0.0, 0.0, 595.32, 841.92];

        let write = write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some(page),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        // The value is 8 characters (4em = 48pt) and the tag 20 (10em = 120pt),
        // so fitting the value's width would draw the tag at 4.8 pt -- below the
        // 6 pt floor. The floor raises it to 6 pt, so the tag is 60 pt wide and
        // the line moves by the 12 pt the tag added.
        let size = drawn_tag_size(&rewritten).expect("a tag size");
        assert!(
            (size - 6.0).abs() <= 0.05,
            "a sub-floor tag must be raised to 6 pt, got {size}"
        );
        assert!(
            (write.delta - 12.0).abs() <= 0.05,
            "the line moves by the width the raised tag added, got {}",
            write.delta
        );
        let right = 460.0 + 20.0 * 0.5 * size;
        let margin_limit = 595.32 * (1.0 - 0.05);
        assert!(
            right <= margin_limit + 0.05,
            "the raised tag must stay inside the page margin {margin_limit}, got {right}"
        );
        assert!(
            right > 508.0,
            "the raised tag must extend past the justified edge 508, got {right}"
        );
    }

    /// A legibility floor ensures that a tag on a non-display-size line is never
    /// drawn below 6.0 pt, unless the page border or clip prevents it.
    #[test]
    fn a_legibility_floor_raises_illegible_tag() {
        // 8-char value (48pt) on a 12pt line, tag is 20 chars (120pt wide).
        // Fitting the value's width draws the tag at 40% of the size = 4.8pt,
        // which is below the 6.0 pt floor. The floor should raise it to >= 6pt
        // while keeping the right edge within the page margin.
        let stream = b"BT /F1 12 Tf 1 0 0 1 460 700 Tm (proposal) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();
        let page = [0.0, 0.0, 595.32, 841.92];

        let _write = write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some(page),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        // The floor must raise the illegible tag to at least 6.0 pt.
        assert!(
            size >= 6.0,
            "an illegible tag must be raised to at least 6.0 pt: {size}"
        );
        // The right edge must not exceed the page margin limit (595.32 - 5%).
        let right = 460.0 + 20.0 * 0.5 * size;
        let margin_limit = 595.32 * (1.0 - 0.05);
        assert!(
            right <= margin_limit + 0.05,
            "the illegible tag's right edge must be <= page margin ({margin_limit:.1}), got {right:.1}"
        );
    }

    /// A legibility floor on a legible tag leaves output unchanged (delta 0, right edge same).
    #[test]
    fn a_legibility_floor_keeps_legible_tag() {
        // 16-char value (96pt) on a 12pt line, tag is 20 chars (120pt wide).
        // Fitting the value's width draws the tag at 80% = 9.6pt, which is >= 6.0 pt,
        // so the floor does NOT apply. Output must be byte-identical to today (delta=0).
        let stream = b"BT /F1 12 Tf 1 0 0 1 460 700 Tm (proposalproposal) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        let write = write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            16,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        assert_eq!(
            write.delta, 0.0,
            "a legible tag must have delta 0 (no reflow)"
        );
        let size = drawn_tag_size(&rewritten).expect("a tag size");
        let right = 460.0 + 20.0 * 0.5 * size;
        let margin_limit = 595.32 * (1.0 - 0.05);
        assert!(
            right <= margin_limit + 0.05,
            "a legible tag's right edge must be <= page margin ({margin_limit:.1}), got {right:.1}"
        );
        assert!(size >= 6.0, "a legible tag must be >= 6.0 pt: {size}");
    }

    /// The legibility floor yields to clip_right: the clip always wins.
    #[test]
    fn a_legibility_floor_yields_to_clip() {
        // A tag with clip_right set should have its right edge capped at
        // clip_right - TAG_RIGHT_MARGIN, regardless of the legibility floor.
        // The value ends at 440 + 48 = 488, inside the clip, so the floor is
        // free to raise the tag until the clip stops it.
        let stream = b"BT /F1 12 Tf 1 0 0 1 440 700 Tm (proposal) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        let _write = write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                clip_right: Some(500.0),
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        let right = 440.0 + 20.0 * 0.5 * size;
        // The clip must cap the right edge at clip_right - TAG_RIGHT_MARGIN = 500 - 0.5 = 499.5.
        assert!(
            right <= 499.5 + 0.05,
            "the clip must cap the right edge at 499.5, got {right:.1}"
        );
        assert!(
            size < 6.0,
            "the clip must stop the raise below the floor: {size}"
        );
    }

    /// The legibility floor yields to the page border: a tag near the border
    /// may stay below 6 pt because the absolute page-border limits win.
    #[test]
    fn a_legibility_floor_yields_to_border() {
        // A tag near the page border may stay below 6 pt because the absolute
        // page-border limits (box_right) run after the legibility floor and win.
        // Use a small page box so the border clamps the tag down.
        let stream = b"BT /F1 12 Tf 1 0 0 1 500 700 Tm (proposal) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        // page_box right = 520, so the border is at 520.
        let _write = write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 520.0, 792.0]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        // The border may force the tag below 6 pt. Assert it is below 6.0.
        assert!(
            size < 6.0,
            "the page border may force a tag below 6.0 pt: {size}"
        );
        // But the right edge must still be within the page border.
        let right = 500.0 + 20.0 * 0.5 * size;
        assert!(
            right <= 520.0 + 0.05,
            "the right edge must be within the page border (520), got {right:.1}"
        );
    }

    /// (a) An illegible tag is raised to the 6 pt legibility floor while its
    /// right edge remains inside the page margin.
    #[test]
    fn a_legibility_floor_raises_an_illegible_tag() {
        // An 8-character value (4 em = 48 pt) against a 20-character tag
        // (10 em = 120 pt) fits at 12 * 48 / 120 = 4.8 pt, below the floor.
        let stream = b"BT /F1 12 Tf 1 0 0 1 460 700 Tm (proposal) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        let write = write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        assert!(
            size >= 6.0,
            "an illegible tag must be raised to the 6 pt floor: {size}"
        );
        let right = 460.0 + 20.0 * 0.5 * size;
        let margin_limit = 595.32 * 0.95;
        assert!(
            right <= margin_limit + 0.05,
            "the raised tag must stay inside the page margin: {right} > {margin_limit}"
        );
        assert!(
            write.delta > 0.0,
            "raising the tag must move the line by the width it added: {}",
            write.delta
        );
    }

    /// (b) A tag that is already legible keeps its fitted size: the floor
    /// must not change a tag that is already at or above 6 pt.
    #[test]
    fn a_legibility_floor_keeps_a_legible_tag() {
        // An 18-character value (9 em = 108 pt) against a 20-character tag
        // (10 em = 120 pt) fits at 12 * 108 / 120 = 10.8 pt, above the floor.
        let stream = b"BT /F1 12 Tf 1 0 0 1 460 700 Tm (proposal documents) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        let write = write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            18,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        assert!(
            (size - 10.8).abs() <= 0.05,
            "a legible tag must keep its fitted size, expected 10.8, got {size}"
        );
        assert_eq!(
            write.delta, 0.0,
            "a legible tag must not reflow the line: {}",
            write.delta
        );
        // The value is 18 characters at 0.5 em, so it already ends at
        // 460 + 108 = 568, past the 565.554 margin limit. A legible tag is
        // byte-identical to the output before the floor, so it keeps that right edge
        // rather than being shrunk to the margin.
        let right = 460.0 + 20.0 * 0.5 * size;
        assert!(
            (right - 568.0).abs() <= 0.05,
            "a legible tag must keep the value's right edge 568, got {right}"
        );
    }

    /// (c) The legibility floor yields to clip_right: the clip always wins.
    #[test]
    fn a_legibility_floor_yields_to_the_line_clip() {
        // The clip ends at 500.0. Raising the tag to 6 pt would put its right
        // edge at 450 + 60 = 510, past the clip, so the floor must not apply.
        let stream = b"BT /F1 12 Tf 1 0 0 1 450 700 Tm (proposal) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                clip_right: Some(500.0),
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        let right = 450.0 + 20.0 * 0.5 * size;
        assert!(
            right <= 500.0 + 0.05,
            "the clip must hold: {right} > 500.0 (size {size})"
        );
        assert!(
            size < 6.0,
            "the clip must override the legibility floor: {size}"
        );
    }

    /// (d) The legibility floor yields to the page margin: a tag that cannot
    /// reach 6 pt without crossing the margin stays below the floor.
    #[test]
    fn a_legibility_floor_yields_to_the_page_margin() {
        // The margin ends at 595.32 * 0.95 = 565.554. The value ends at
        // 510 + 48 = 558, inside it, but a 6 pt tag would end at 570, past the
        // margin, so the floor must stop where the margin does.
        let stream = b"BT /F1 12 Tf 1 0 0 1 510 700 Tm (proposal) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        let right = 510.0 + 20.0 * 0.5 * size;
        let margin_limit = 595.32 * 0.95;
        assert!(
            right <= margin_limit + 0.05,
            "the page margin must hold: {right} > {margin_limit} (size {size})"
        );
        assert!(
            size < 6.0,
            "the page margin must override the legibility floor: {size}"
        );
    }

    /// The legibility floor yields to clip_right: the clip always wins.
    #[test]
    fn a_tag_on_a_shorter_line_grows_to_the_text_edge_not_past_it() {
        // A second, wider line defines the page's justified edge. Its length
        // is computed from the literal, so the arithmetic cannot drift from
        // the text.
        const LONGER: &str =
            "the second line of this page is deliberately longer than the running header";
        let stream = format!(
            "BT /F1 12 Tf 1 0 0 1 460 700 Tm (proposal) Tj ET\r\n\
             BT /F1 12 Tf 1 0 0 1 99 660 Tm ({LONGER}) Tj ET"
        )
        .into_bytes();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        let right = 460.0 + 20.0 * 0.5 * size;
        // Every character is 0.5 em, so the wider line ends at
        // 99 + len x 0.5 x 12. That is the edge the tag may grow to.
        let justified = 99.0 + LONGER.chars().count() as f32 * 0.5 * 12.0;
        assert!(
            right <= justified + 0.05,
            "the line must stop at the justified edge {justified}, got {right} (size {size})"
        );
        assert!(
            size < 12.0,
            "the tag must be scaled rather than push the line: {size}"
        );
        // It must not have been shrunk further than the room required.
        assert!(size > 7.0, "the tag must use the room available: {size}");
    }

    /// A line inside a clip narrower than the page must not push its tail past
    /// the clip: the reflow would make it INVISIBLE (TRD section 29.1).
    ///
    /// The reported defect: a title-page subtitle drew inside
    /// `139.58 480.91 359.62 16.32 re W n` (right edge 499.2) while the page's
    /// justified edge was 541.5. The tag grew the line past the clip and the
    /// renderer cut the tail -- text disappeared.
    #[test]
    fn a_tag_respects_the_line_clip() {
        // A wide second line defines the justified edge at ~541; the clip of
        // the tagged line ends at 499.2.
        let stream = b"q 139.58 480.91 359.62 16.32 re W n\r\n\
                       BT /F1 12 Tf 1 0 0 1 144 490 Tm (proposal tail text) Tj ET\r\n\
                       Q\r\n\
                       BT /F1 12 Tf 1 0 0 1 99 400 Tm (a much longer body line that defines the justified text edge) Tj ET"
            .to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                line_gap: None,
                clip_right: Some(499.2),
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        // The value is 8 characters (4em = 48pt) and the tag 20 (10em), so a
        // tag drawn at the value's width ends at 144 + 48 = 192, far inside
        // the clip. The clip must hold however much room the page offered.
        let right = 144.0 + 20.0 * 0.5 * size;
        assert!(
            right <= 499.2 + 0.05,
            "the line must stop inside its clip 499.2, got {right} (size {size})"
        );
    }

    /// A display-size line (a title) is exempt from the justified-edge rule:
    /// growing its tag disturbs no alignment, while shrinking it to the
    /// value's width on a 36 pt line produced a 5 pt unreadable label.
    #[test]
    fn a_display_size_line_is_exempt_from_the_justified_edge() {
        // The title is 36 pt against a 12 pt body, 3x -- display size.
        const TITLE: &str = "Full Project Proposal";
        const BODY: &str = "a body line of ordinary twelve point text, the modal size";
        let stream = format!(
            "BT /F1 36 Tf 1 0 0 1 158 558 Tm ({TITLE}) Tj ET\r\n\
             BT /F1 12 Tf 1 0 0 1 99 400 Tm ({BODY}) Tj ET"
        )
        .into_bytes();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        write_tag_at_in(
            &mut rewritten,
            &runs,
            13,
            21,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                line_gap: None,
                clip_right: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        // The body line's right edge is 99 + 57 x 0.5 x 12 = 441, which would
        // be the justified-edge limit for an ordinary line. A display-size
        // line instead grows to the page's margin limit:
        // 595.32 - 595.32 x 0.05 = 565.55. The tag (20 chars at 0.5 em) at a
        // scale that uses that room must be well above what fitting the
        // value's width would give (13pt -> 13pt... the value is 8 chars =
        // 144pt, the tag 20 chars: fitting the value would draw at
        // 36 x 144/240 = 21.6pt).
        assert!(
            size > 13.0,
            "a title tag must use the margin room, not shrink to the value's width: {size}"
        );
    }

    /// A run that draws no glyphs defines no line a tag could spill onto.
    ///
    /// The real title page carries a column of invisible 11 pt space runs left
    /// by the converter, one of them ~9.5 pt from the 36 pt title's baseline.
    /// Measuring the line gap against that phantom capped the title tag at
    /// 6.17 pt -- exactly the unreadable label the display-size exemption
    /// exists to prevent -- although no glyphs sit there to be spilled onto.
    #[test]
    fn a_whitespace_only_run_does_not_cap_the_tag_height() {
        const TITLE: &str = "Full Project Proposal";
        let mut stream = String::new();
        // The phantom: invisible space runs, one 9.5 pt above the title's
        // baseline. Several of them, so the page's modal size is the 11 pt
        // body size and the title is display-size, as on the real page.
        for (index, baseline) in [567.5, 300.0, 450.0, 500.0, 520.0, 540.0]
            .iter()
            .enumerate()
        {
            stream.push_str(&format!(
                "BT /F1 11 Tf 1 0 0 1 {} {baseline} Tm ( ) Tj ET\r\n",
                99.0 + index as f32
            ));
        }
        stream.push_str(&format!(
            "BT /F1 36 Tf 1 0 0 1 158 558 Tm ({TITLE}) Tj ET\r\n\
             BT /F1 12 Tf 1 0 0 1 99 400 Tm (a body line of ordinary twelve point text) Tj ET"
        ));
        let stream = stream.into_bytes();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        write_tag_at_in(
            &mut rewritten,
            &runs,
            13,
            21,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                line_gap: nearest_line_gap(&runs, 558.0),
                clip_right: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        // The gap clamp against the phantom 9.5 pt line would give
        // 9.5 x 0.9 / (1.38 x 36) x 36 = 6.2 pt. The nearest run that draws
        // anything is the body line, 158 pt away, which caps nothing.
        assert!(
            size > 13.0,
            "an invisible space run must not shrink a title tag to an unreadable size: {size}"
        );
    }

    /// The clamp's real purpose still holds: a tag may not be taller than the
    /// gap to a neighbouring line of actual text.
    #[test]
    fn a_real_neighbouring_line_still_caps_the_tag_height() {
        let stream = b"BT /F1 11 Tf 1 0 0 1 99 567.5 Tm (a real short line) Tj ET\r\n\
                       BT /F1 36 Tf 1 0 0 1 158 558 Tm (Full Project Proposal) Tj ET"
            .to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();

        write_tag_at_in(
            &mut rewritten,
            &runs,
            13,
            21,
            "[REDACTED-NOUN-0001]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                line_gap: nearest_line_gap(&runs, 558.0),
                clip_right: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        // 9.5 pt of room between the baselines: the tag must stay inside it
        // (9.5 x 0.9 / 1.38 = 6.2 pt) rather than spill onto the line above.
        assert!(
            size < 7.0,
            "a tag must not spill onto a real neighbouring line: {size}"
        );
        assert!(size >= 36.0 * 0.05, "the readability floor holds: {size}");
    }

    /// Removing a value that spans several kerning-split operands must remove
    /// the kerning numbers BETWEEN them too.
    ///
    /// The reported defect: the header drew `Proposals of the` as one array,
    /// `[(P)-12(r)6(o)-4(p)-3(o)-4(s)3(a)-3(ls)5( o)-7(f)...] TJ`. Removing the
    /// covered operands but not the numbers between them left
    /// `-12 6 -4 -3 -4 3 -3 5`, which concatenated to `-126-4-3-43-35` -- five
    /// different numbers instead of the original eight -- and the pen advance
    /// after the tag was wrong by tens of points. That was the uneven gap
    /// after every tag in a running header.
    #[test]
    fn a_value_spanning_kerning_operands_leaves_no_stray_numbers() {
        // The real header's structure, reduced: one array, the value split
        // across seven operands with kerning numbers between them.
        let stream =
            b"BT /F1 9.96 Tf 1 0 0 1 153.38 798 Tm [(P)-12(r)6(o)-4(p)-3(o)-4(s)3(a)-3(ls)5( o)-7(f)] TJ ET"
                .to_vec();
        let runs = collect_text_runs(&stream);
        assert_eq!(concat_runs(&runs), "Proposals of");

        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();
        write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            9,
            "[REDACTED-NOUN-0002]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 595.32, 841.92]),
                line_share: 1,
                line_gap: None,
                clip_right: None,
            },
        )
        .expect("tag written");

        let after = String::from_utf8(rewritten).expect("utf-8");
        // The reopened array holds only the untouched tail: the 5 that sat
        // between `ls` and ` o` survives (it is the kerning between the value
        // and the following word), and NO concatenation of the covered
        // region's numbers appears.
        assert!(
            !after.contains("-126"),
            "adjacent kerning numbers must not merge: {after}"
        );
        assert!(
            !after.contains("-43"),
            "adjacent kerning numbers must not merge: {after}"
        );
        assert!(
            !after.contains("-35"),
            "adjacent kerning numbers must not merge: {after}"
        );
        // The tail is intact and still one well-formed array.
        assert!(after.contains("[5( o)-7(f)] TJ"), "got: {after}");
        assert!(!after.contains("Proposals"), "the value must be gone");
    }

    /// The tag's drawn width is corrected to the measured width with `Tc`,
    /// so the reflow's move is exact and no uneven gap follows the tag.
    #[test]
    fn the_tag_width_is_corrected_with_character_spacing() {
        let stream = b"BT /F6 12 Tf 1 0 0 1 40 750 Tm [(Total)] TJ ET\r\n\
                       BT /F6 12 Tf 1 0 0 1 200 750 Tm [(next)] TJ ET"
            .to_vec();
        let runs = collect_text_runs(&stream);

        let mut metrics = BTreeMap::new();
        metrics.insert(
            "F6".to_string(),
            FontMetrics {
                first_char: 32,
                widths: vec![250.0],
                missing_width: 500.0,
                base_font: String::new(),
                ascent: 0.891,
                descent: 0.216,
                by_char: BTreeMap::new(),
            },
        );

        let mut rewritten = stream.clone();
        assert!(write_and_reflow(
            &mut rewritten,
            &runs,
            0,
            5,
            "[REDACTED]",
            Some(&metrics)
        ));

        let after = String::from_utf8(rewritten).expect("utf-8");
        // The tag is scaled to half the size (the page's only line is the
        // justified edge, so it fits the value's width). The point of the test
        // is the stream shape: the tag operand is intact and no `Tc` noise is
        // emitted when the table and the drawn width agree.
        assert!(
            after.contains("([REDACTED]) Tj"),
            "the tag must be written: {after}"
        );
        assert!(
            !after.contains(" Tc "),
            "a table that agrees with the drawn width needs no correction: {after}"
        );
    }

    // -----------------------------------------------------------------------
    // OCR assessment (TRD section 34)
    // -----------------------------------------------------------------------

    /// Assess a hand-made stream with the given XObject map.
    fn assess(stream: &[u8], xobjects: &[(&str, bool)], page_box: [f32; 4]) -> OcrAssessment {
        let map: BTreeMap<String, bool> = xobjects
            .iter()
            .map(|(name, is_image)| ((*name).to_string(), *is_image))
            .collect();
        let (runs, images) = collect_content(stream, &map, &PageFonts::new());
        assess_page(1, &runs, &images, page_box)
    }

    const OCR_PAGE: [f32; 4] = [0.0, 0.0, 595.32, 841.92];

    #[test]
    fn a_page_with_no_text_layer_requires_ocr() {
        // A positioning operator with nothing shown: no text exists.
        let assessment = assess(b"BT /F1 11 Tf 1 0 0 1 72 700 Tm ET", &[], OCR_PAGE);
        assert!(assessment.requires_ocr);
        assert_eq!(assessment.text_chars, 0);
    }

    #[test]
    fn an_ordinary_text_page_requires_no_ocr() {
        let stream = b"BT /F1 11 Tf 1 0 0 1 72 700 Tm (Hello world) Tj ET";
        let assessment = assess(stream, &[], OCR_PAGE);
        assert!(!assessment.requires_ocr, "{assessment:?}");
        assert!(assessment.text_chars > 0);
        assert!(assessment.image_coverage < 0.01);
    }

    #[test]
    fn a_full_page_scan_requires_ocr_even_with_a_text_layer() {
        // A searchable scan: the text layer is redactable, but the scan
        // underneath still holds every value in its pixels.
        let stream = b"q 595.32 0 0 841.92 0 0 cm /Im0 Do Q\r\n\
                       BT /F1 11 Tf 1 0 0 1 72 700 Tm (OCR text layer) Tj ET";
        let assessment = assess(stream, &[("Im0", true)], OCR_PAGE);
        assert!(assessment.requires_ocr, "{assessment:?}");
        assert!(assessment.image_coverage >= OCR_IMAGE_COVER_FRACTION);
        assert!(assessment.text_chars > 0, "the text layer exists");
    }

    #[test]
    fn a_small_logo_image_does_not_make_a_page_a_scan() {
        // Page 1 of the real test document: a 466x103 logo on an A4 page.
        let stream = b"q 466.5 0 0 102.75 49.2 679.17 cm /Im0 Do Q\r\n\
                       BT /F1 11 Tf 1 0 0 1 72 700 Tm (Full Project Proposal) Tj ET";
        let assessment = assess(stream, &[("Im0", true)], OCR_PAGE);
        assert!(!assessment.requires_ocr, "{assessment:?}");
        assert!(assessment.image_coverage < 0.15);
    }

    #[test]
    fn an_invisible_text_layer_requires_ocr() {
        // Render mode 3 draws nothing: the glyphs exist for extraction only,
        // and the pixels underneath carry the visible content.
        let stream = b"BT /F1 11 Tf 1 0 0 1 72 700 Tm 3 Tr (SECRET) Tj ET";
        let assessment = assess(stream, &[], OCR_PAGE);
        assert!(assessment.requires_ocr, "{assessment:?}");
        assert!(assessment.invisible_text);
    }

    #[test]
    fn a_visible_run_keeps_the_page_out_of_the_ocr_path() {
        let stream = b"BT /F1 11 Tf 1 0 0 1 72 700 Tm (VISIBLE) Tj 3 Tr (hidden) Tj ET";
        let assessment = assess(stream, &[], OCR_PAGE);
        assert!(!assessment.requires_ocr, "{assessment:?}");
        assert!(!assessment.invisible_text);
    }

    #[test]
    fn a_form_xobject_is_not_counted_as_a_scan() {
        // A form carries no pixels of its own; only image subtypes do.
        let stream = b"q 595.32 0 0 841.92 0 0 cm /Form0 Do Q\r\n\
                       BT /F1 11 Tf 1 0 0 1 72 700 Tm (Hello world) Tj ET";
        let assessment = assess(stream, &[("Form0", false)], OCR_PAGE);
        assert!(!assessment.requires_ocr, "{assessment:?}");
    }

    #[test]
    fn the_real_document_requires_no_ocr() {
        let input = crate::test_inputs::test_pdf();
        let mut adapter = PdfAdapter::new(&input).unwrap();
        adapter.open().unwrap();
        assert!(
            adapter.pages_needing_ocr().is_empty(),
            "every page of the real document has a text layer and no full-page image"
        );
        // Page 1 carries the Treaty logo, whose coverage stays far below the
        // scan threshold.
        let first = adapter.ocr_assessments.get(&1).expect("page 1 assessed");
        assert!(first.image_coverage < OCR_IMAGE_COVER_FRACTION, "{first:?}");
        assert!(first.text_chars > 0);
    }

    /// Build an adapter around a hand-made document, for the box tests.
    fn adapter_for(document: Document) -> PdfAdapter {
        PdfAdapter {
            document,
            needs_ocr: Vec::new(),
            unread_text: Vec::new(),
            unread_forms: Vec::new(),
            ocr_assessments: BTreeMap::new(),
            page_streams: BTreeMap::new(),
            page_fonts: BTreeMap::new(),
            font_metrics: BTreeMap::new(),
            metadata: Vec::new(),
            outlines: Vec::new(),
            verification_warnings: Vec::new(),
            substituted_fonts: std::collections::BTreeMap::new(),
            adjusted_lines: std::collections::BTreeSet::new(),
            ocr_words: BTreeMap::new(),
            scanned_images: BTreeMap::new(),
            ocr_read_pages: std::collections::BTreeSet::new(),
            ocr_all_pages: false,
            cancel_token: None,
        }
    }

    /// A box entry as the numbers a PDF writes for it.
    fn box_object(left: i64, bottom: i64, right: i64, top: i64) -> Object {
        Object::Array(vec![
            Object::Integer(left),
            Object::Integer(bottom),
            Object::Integer(right),
            Object::Integer(top),
        ])
    }

    /// The visible box is `/CropBox` when the page sets one, not `/MediaBox`.
    ///
    /// A reader shows the crop box, so clamping a label to the larger media box
    /// would place it outside the visible page even though it is inside the
    /// media box.
    #[test]
    fn the_page_box_prefers_the_crop_box() {
        let mut document = Document::with_version("1.7");
        let mut page = lopdf::Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("MediaBox", box_object(0, 0, 612, 792));
        page.set("CropBox", box_object(10, 20, 500, 700));
        let page_id = document.add_object(page);

        let adapter = adapter_for(document);
        assert_eq!(adapter.page_box(page_id), [10.0, 20.0, 500.0, 700.0]);
    }

    /// With no `/CropBox`, the media box is the visible box ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â the format's own
    /// default for `/CropBox` ÃƒÂ¢Ã¢â€šÂ¬Ã¢â‚¬Â and it is inherited from the nearest ancestor
    /// that sets it.
    #[test]
    fn the_page_box_falls_back_to_the_media_box() {
        let mut document = Document::with_version("1.7");
        let mut parent = lopdf::Dictionary::new();
        parent.set("MediaBox", box_object(0, 0, 595, 842));
        let parent_id = document.add_object(parent);

        let mut page = lopdf::Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("Parent", Object::Reference(parent_id));
        let page_id = document.add_object(page);

        let adapter = adapter_for(document);
        assert_eq!(adapter.page_box(page_id), [0.0, 0.0, 595.0, 842.0]);
    }

    /// F7: a crop box stored by reference, or written with its corners
    /// reversed, is still the visible box, as PDFium shows it; it is also
    /// clipped to the media box.
    #[test]
    fn an_indirect_or_reversed_crop_box_is_used() {
        let mut document = Document::with_version("1.7");
        let crop_id = document.add_object(box_object(500, 700, 10, 20));
        let mut page = lopdf::Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("MediaBox", box_object(0, 0, 400, 792));
        page.set("CropBox", Object::Reference(crop_id));
        let page_id = document.add_object(page);

        let adapter = adapter_for(document);
        assert_eq!(adapter.page_box(page_id), [10.0, 20.0, 400.0, 700.0]);
    }

    /// The two boxes are inherited independently: a page that sets only a media
    /// box under an ancestor that sets a crop box is still cropped.
    #[test]
    fn the_crop_box_is_inherited_independently_of_the_media_box() {
        let mut document = Document::with_version("1.7");
        let mut parent = lopdf::Dictionary::new();
        parent.set("CropBox", box_object(0, 0, 400, 600));
        let parent_id = document.add_object(parent);

        let mut page = lopdf::Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("Parent", Object::Reference(parent_id));
        page.set("MediaBox", box_object(0, 0, 612, 792));
        let page_id = document.add_object(page);

        let adapter = adapter_for(document);
        assert_eq!(adapter.page_box(page_id), [0.0, 0.0, 400.0, 600.0]);
    }

    /// The label must not cross the page's bottom border.
    #[test]
    fn a_tag_that_would_cross_the_bottom_border_is_scaled_to_fit() {
        let stream = b"BT /F1 12 Tf 1 0 0 1 100 20 Tm (proposal here) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let mut widths = vec![500.0; 95];
        widths[(b'[' - 32) as usize] = 0.0;
        let metrics = subset_metrics("ABCDEE+Cambria", widths);
        let mut rewritten = stream.clone();
        write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 19.6, 612.0, 792.0]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let size = drawn_tag_size(&rewritten).expect("a tag size");
        // Times descent 217/1000 em.
        let bottom = 20.0 - 0.217 * size;
        assert!(
            bottom >= 19.6 - 0.05,
            "the tag must start at or above 19.6, got {bottom} (size {size})"
        );
    }

    /// A value that began left of the page shifts the label onto the border,
    /// so the label itself stays inside the page.
    #[test]
    fn a_value_left_of_the_page_shifts_the_label_onto_the_border() {
        let stream = b"BT /F1 12 Tf 1 0 0 1 -10 700 Tm (proposal here) Tj ET".to_vec();
        let runs = collect_text_runs(&stream);
        let metrics = subset_metrics("ABCDEE+Calibri", vec![500.0; 95]);
        let mut rewritten = stream.clone();
        write_tag_at_in(
            &mut rewritten,
            &runs,
            0,
            8,
            "[REDACTED]",
            Some(&metrics),
            TagBounds {
                page_box: Some([0.0, 0.0, 612.0, 792.0]),
                line_share: 1,
                clip_right: None,
                line_gap: None,
            },
        )
        .expect("tag written");

        let after = String::from_utf8(rewritten).expect("utf-8");
        assert!(
            after.contains("10 0 Td ") && after.contains(" -10 0 Td"),
            "the label must be shifted onto the border and the pen restored: {after}"
        );
    }

    /// The width of a page, from its `/MediaBox` or the nearest ancestor's.
    fn media_box_width(document: &Document, page_id: ObjectId) -> f32 {
        let mut current = page_id;
        while let Ok(Object::Dictionary(page)) = document.get_object(current) {
            if let Ok(Object::Array(media_box)) = page.get(b"MediaBox") {
                match media_box.get(2) {
                    Some(Object::Real(right)) => return *right,
                    Some(Object::Integer(right)) => return *right as f32,
                    _ => {}
                }
            }
            match page.get(b"Parent").and_then(Object::as_reference) {
                Ok(parent) => current = parent,
                Err(_) => break,
            }
        }
        595.0
    }

    /// Extract the tag draws from a content stream:
    /// `(x, y, size, tag, font)`.
    fn tag_draws(stream: &[u8]) -> Vec<(f32, f32, f32, String, &'static FallbackFont)> {
        let text = String::from_utf8_lossy(stream).into_owned();
        let mut out = Vec::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find(" Tf (") {
            let head = &rest[..at];
            let mut tokens = head.split_whitespace().rev();
            let size: f32 = tokens.next().and_then(|t| t.parse().ok()).unwrap_or(0.0);
            let name = tokens.next().unwrap_or("").trim_start_matches('/');
            let Some(font) = FALLBACK_FONTS.iter().find(|font| font.resource == name) else {
                rest = &rest[at + 4..];
                continue;
            };
            let tag_start = at + 5;
            let Some(end) = rest[tag_start..].find(") Tj") else {
                break;
            };
            let tag = rest[tag_start..tag_start + end].replace('\\', "");
            // `a b c d e f Tm`: the six tokens reversed are [f, e, d, c, b, a],
            // so the y coordinate is first and the x coordinate second.
            let (tag_y, tag_x) = head
                .rfind(" Tm")
                .map(|tm| {
                    let numbers: Vec<f32> = head[..tm]
                        .split_whitespace()
                        .rev()
                        .take(6)
                        .filter_map(|token| token.parse().ok())
                        .collect();
                    (
                        numbers.first().copied().unwrap_or(0.0),
                        numbers.get(1).copied().unwrap_or(0.0),
                    )
                })
                .unwrap_or((0.0, 0.0));
            out.push((tag_x, tag_y, size, tag, font));
            rest = &rest[tag_start + end + 4..];
        }
        out
    }

    /// An adapter whose page 1 carries exactly one annotation, so the
    /// annotation scan can be driven without a file.
    fn adapter_with_annotation(subtype: &str, contents: Option<&str>) -> PdfAdapter {
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let mut annot = lopdf::Dictionary::new();
        annot.set("Type", Object::Name(b"Annot".to_vec()));
        annot.set("Subtype", Object::Name(subtype.as_bytes().to_vec()));
        annot.set("Rect", box_object(10, 10, 100, 30));
        if let Some(text) = contents {
            annot.set(
                "Contents",
                Object::String(text.as_bytes().to_vec(), lopdf::StringFormat::Literal),
            );
        }
        let annot_id = adapter.document.add_object(annot);
        let page_id = PdfAdapter::page_ids(&adapter.document)[0];
        if let Ok(Object::Dictionary(page)) = adapter.document.get_object_mut(page_id) {
            page.set("Annots", Object::Array(vec![Object::Reference(annot_id)]));
        }
        adapter
    }

    /// A case-sensitive literal rule, for the verification tests.
    fn literal_rule(pattern: &str) -> crate::models::RedactionRule {
        use crate::models::{MatchType, RedactionRule, RuleCategory};
        RedactionRule {
            id: "r".to_string(),
            name: "r".to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        }
    }

    /// The panel's "Annotations & comments" row reads NOT INSPECTED for a
    /// format that cannot enumerate its annotations. This adapter can, so it
    /// must say so, and it must hand verification the text it holds.
    #[test]
    fn an_annotation_that_can_hold_text_is_inspectable() {
        let adapter = adapter_with_annotation("Text", Some("proposal"));
        assert!(adapter.annotations_inspectable());
        assert_eq!(adapter.annotations_fields(), vec!["proposal".to_string()]);
    }

    /// Triage F6: image inflation stops at the limit instead of decompressing
    /// a bomb in full.
    #[test]
    fn image_inflation_is_capped() {
        use lopdf::dictionary;
        // Images now inflate through the shared filter chain (F15), which
        // stops at its limit.
        let bomb = lopdf::Stream::new(
            dictionary! { "Filter" => "FlateDecode" },
            deflate_bytes(&vec![0u8; 1 << 20]),
        );
        let capped = super::super::pdf_filters::decode(&bomb, 1024);
        assert!(
            !matches!(capped, Ok(ref d) if d.complete),
            "a bomb was inflated in full"
        );
        let whole = super::super::pdf_filters::decode(&bomb, 1 << 20).unwrap();
        assert!(whole.complete && whole.bytes.len() == 1 << 20);
    }

    /// Inflate a zlib stream, for reading the bytes a test wrote.
    fn inflate_bytes(data: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(data)
            .read_to_end(&mut out)
            .ok()?;
        Some(out)
    }

    /// C78: a small `/W` array of full-size ranges must not expand into
    /// hundreds of millions of width entries.
    #[test]
    fn a_huge_w_array_is_capped() {
        use lopdf::dictionary;
        let adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let mut w = Vec::new();
        for _ in 0..4_000 {
            w.extend([
                Object::Integer(0),
                Object::Integer(0xFFFF),
                Object::Integer(500),
            ]);
        }
        let descendant = dictionary! { "W" => Object::Array(w) };
        let font = dictionary! {
            "Subtype" => "Type0",
            "DescendantFonts" => Object::Array(vec![Object::Dictionary(descendant)]),
        };
        let codes = FontCodes::default();
        let started = std::time::Instant::now();
        let _ = adapter.composite_widths(&font, &codes);
        assert!(
            started.elapsed().as_secs() < 3,
            "took {:?}",
            started.elapsed()
        );
    }

    /// C50: operands are read since the previous operator, not from a fixed
    /// 8 KB window behind every operator.
    #[test]
    fn many_operators_scan_in_linear_time() {
        let stream = b"1 0 0 1 0 0 Tm ".repeat(150_000);
        let started = std::time::Instant::now();
        let _ = scan_content(&stream, &BTreeMap::new(), &PageFonts::new());
        assert!(
            started.elapsed().as_secs() < 3,
            "took {:?}",
            started.elapsed()
        );
    }

    /// C52: an inline image with no `EI` must not make the scan quadratic.
    #[test]
    fn unterminated_inline_images_scan_in_linear_time() {
        let stream = b" BI ID x".repeat(40_000);
        let started = std::time::Instant::now();
        let _ = scan_content(&stream, &BTreeMap::new(), &PageFonts::new());
        assert!(
            started.elapsed().as_secs() < 3,
            "took {:?}",
            started.elapsed()
        );
    }

    /// C40: a page that names itself as its parent must not hang a walk.
    #[test]
    fn a_parent_loop_does_not_hang() {
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let page_id = PdfAdapter::page_ids(&adapter.document)[0];
        if let Ok(Object::Dictionary(page)) = adapter.document.get_object_mut(page_id) {
            page.remove(b"Rotate");
            page.remove(b"MediaBox");
            page.remove(b"Resources");
            page.set("Parent", Object::Reference(page_id));
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = adapter.page_rotation(page_id);
            let _ = sender.send(());
        });
        assert!(
            receiver
                .recv_timeout(std::time::Duration::from_secs(5))
                .is_ok(),
            "the /Parent walk hung"
        );
    }

    /// `/Annots 12 0 R` is as legal as a direct array: the comment must be
    /// both seen by verification and removed by sanitising.
    #[test]
    fn an_indirect_annots_array_is_read_and_removed() {
        let mut adapter = adapter_with_annotation("Text", Some("proposal"));
        let page_id = PdfAdapter::page_ids(&adapter.document)[0];
        let Ok(Object::Dictionary(page)) = adapter.document.get_object(page_id) else {
            panic!("no page");
        };
        let array = page.get(b"Annots").unwrap().clone();
        let array_id = adapter.document.add_object(array);
        if let Ok(Object::Dictionary(page)) = adapter.document.get_object_mut(page_id) {
            page.set("Annots", Object::Reference(array_id));
        }
        assert_eq!(adapter.annotations_fields(), vec!["proposal".to_string()]);
        adapter.sanitize_metadata().unwrap();
        assert!(adapter.annotations_fields().is_empty());
    }

    /// C54 (D-178, option A): the structure tree, and the alt text and
    /// ActualText it holds, is removed on save.
    #[test]
    fn the_structure_tree_is_removed() {
        use lopdf::dictionary;
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let element = adapter.document.add_object(dictionary! {
            "Type" => "StructElem",
            "Alt" => Object::string_literal("Passport proposal"),
        });
        let root = adapter.document.add_object(dictionary! {
            "Type" => "StructTreeRoot",
            "K" => Object::Reference(element),
        });
        let catalog_id = adapter
            .document
            .trailer
            .get(b"Root")
            .and_then(Object::as_reference)
            .unwrap();
        if let Ok(Object::Dictionary(catalog)) = adapter.document.get_object_mut(catalog_id) {
            catalog.set("StructTreeRoot", Object::Reference(root));
            catalog.set("MarkInfo", dictionary! { "Marked" => true });
        }
        adapter.sanitize_metadata().unwrap();
        let alt = adapter
            .document
            .objects
            .values()
            .any(|o| matches!(o, Object::Dictionary(d) if d.get(b"Alt").is_ok()));
        assert!(!alt, "alt text survived");
        let catalog = adapter.document.get_dictionary(catalog_id).unwrap();
        assert!(!catalog.has(b"StructTreeRoot") && !catalog.has(b"MarkInfo"));
    }

    /// F3: an image shared by two pages keeps the paint of both, not just the
    /// last page's copy.
    #[test]
    fn a_shared_image_keeps_every_pages_paint() {
        use lopdf::dictionary;
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let id = adapter
            .document
            .add_object(Object::Stream(lopdf::Stream::new(
                dictionary! { "Subtype" => "Image", "Width" => 2, "Height" => 1 },
                vec![255; 6],
            )));
        for (page, x) in [(1u32, 0u32), (2, 1)] {
            let mut image = image::RgbImage::from_pixel(2, 1, image::Rgb([255, 255, 255]));
            image.put_pixel(x, 0, image::Rgb([0, 0, 0]));
            adapter.scanned_images.insert(
                (page, id),
                ScannedImage {
                    image: DynamicImage::ImageRgb8(image),
                    width: 2,
                    height: 1,
                    dirty: true,
                },
            );
        }
        let mut copy = adapter.document.clone();
        adapter.write_redacted_images(&mut copy).unwrap();
        let Ok(Object::Stream(stream)) = copy.get_object(id) else {
            panic!("no image");
        };
        let pixels = inflate_bytes(&stream.content).unwrap();
        assert_eq!(pixels, vec![0; 6], "a page's paint was lost");
    }

    /// F5: a page that draws a form XObject or an inline image beyond the
    /// images OCR read is not "everything read".
    #[test]
    fn forms_and_inline_images_are_not_counted_as_read() {
        assert!(draws_unread_images(b"q /Fm1 Do Q", 0));
        assert!(draws_unread_images(b"BI /W 1 /H 1 ID \x00 EI", 0));
        assert!(draws_unread_images(b"/Im1 Do /Fm1 Do", 1));
        assert!(!draws_unread_images(b"q 10 0 0 10 0 0 cm /Im1 Do Q", 1));
        assert!(!draws_unread_images(b"0 0 m 1 1 l S", 0));
    }

    /// F24 (D-180): a text page that places an image OCR did not read is
    /// reported, and the "OCR every page" option sends that page to OCR.
    #[test]
    fn images_on_text_pages_are_reported_or_read_when_asked() {
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let logo = OcrAssessment {
            page: 1,
            text_chars: 40,
            image_coverage: 0.1,
            invisible_text: false,
            requires_ocr: false,
        };
        assert!(!adapter.wants_ocr(&logo));
        adapter.ocr_assessments.insert(1, logo.clone());
        let warned = adapter.verification_warnings();
        assert!(
            warned
                .iter()
                .any(|w| w.code == "GENERAL" && w.message.contains("[1]")),
            "{warned:?}"
        );
        assert!(
            adapter.unsupported_content().is_empty(),
            "a warning, not a failure"
        );
        adapter.ocr_read_pages.insert(1);
        assert!(adapter.verification_warnings().is_empty());

        adapter.ocr_all_pages = true;
        assert!(adapter.wants_ocr(&logo));
        assert!(!adapter.wants_ocr(&OcrAssessment {
            image_coverage: 0.0,
            ..logo
        }));
    }

    /// F15, F33: scan images with a PNG predictor or 16-bit samples decode to
    /// their real pixels, not a shifted or doubled reading of the bytes.
    #[test]
    fn predicted_and_sixteen_bit_images_decode_correctly() {
        use lopdf::dictionary;
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let predicted = adapter
            .document
            .add_object(Object::Stream(lopdf::Stream::new(
                dictionary! {
                    "Subtype" => "Image", "Width" => 2, "Height" => 1,
                    "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
                    "Filter" => "FlateDecode",
                    "DecodeParms" => dictionary! { "Predictor" => 12, "Columns" => 2 },
                },
                deflate_bytes(&[0, 10, 200]),
            )));
        let deep = adapter
            .document
            .add_object(Object::Stream(lopdf::Stream::new(
                dictionary! {
                    "Subtype" => "Image", "Width" => 2, "Height" => 1,
                    "ColorSpace" => "DeviceGray", "BitsPerComponent" => 16,
                },
                vec![10, 0, 200, 0],
            )));
        for id in [predicted, deep] {
            let image = adapter.decode_image_object(id).expect("decodes").to_rgb8();
            assert_eq!(
                (image.get_pixel(0, 0)[0], image.get_pixel(1, 0)[0]),
                (10, 200),
                "{id:?}"
            );
        }
    }

    /// F18, F36: a page thumbnail and an image's alternates are copies of the
    /// original pixels; neither may reach the output.
    #[test]
    fn thumbnails_and_alternate_images_are_removed() {
        use lopdf::dictionary;
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let image = |doc: &mut Document, marker: &str| {
            doc.add_object(Object::Stream(lopdf::Stream::new(
                dictionary! { "Subtype" => "Image", "Marker" => Object::string_literal(marker) },
                vec![0; 3],
            )))
        };
        let thumb = image(&mut adapter.document, "thumb");
        let alternate = image(&mut adapter.document, "alternate");
        let main = adapter.document.add_object(Object::Stream(lopdf::Stream::new(
            dictionary! {
                "Subtype" => "Image",
                "Alternates" => vec![Object::Dictionary(dictionary! { "Image" => Object::Reference(alternate) })],
            },
            vec![0; 3],
        )));
        let page_id = PdfAdapter::page_ids(&adapter.document)[0];
        if let Ok(Object::Dictionary(page)) = adapter.document.get_object_mut(page_id) {
            page.set("Thumb", Object::Reference(thumb));
            page.set(
                "Resources",
                dictionary! { "XObject" => dictionary! { "Im1" => Object::Reference(main) } },
            );
        }
        adapter.sanitize_metadata().unwrap();
        let left = adapter.document.objects.values().any(|o| match o {
            Object::Stream(s) => s.dict.has(b"Marker") || s.dict.has(b"Alternates"),
            Object::Dictionary(d) => d.has(b"Thumb"),
            _ => false,
        });
        assert!(!left, "a thumbnail or alternate image survived");
    }

    /// F1: a page's /PieceInfo holds application-private data the rules never
    /// see; it must not reach the output.
    #[test]
    fn page_piece_info_is_removed() {
        use lopdf::dictionary;
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let private = adapter.document.add_object(dictionary! {
            "Private" => Object::string_literal("Passport proposal"),
        });
        let page_id = PdfAdapter::page_ids(&adapter.document)[0];
        if let Ok(Object::Dictionary(page)) = adapter.document.get_object_mut(page_id) {
            page.set(
                "PieceInfo",
                dictionary! { "App" => dictionary! { "Private" => Object::Reference(private) } },
            );
        }
        adapter.sanitize_metadata().unwrap();
        let left = adapter.document.objects.values().any(
            |o| matches!(o, Object::Dictionary(d) if d.has(b"PieceInfo") || d.has(b"Private")),
        );
        assert!(!left, "PieceInfo data survived");
    }

    /// A tagged PDF's structure tree can still point at a removed comment
    /// (StructElem -> OBJR -> annot); the comment object must still go.
    #[test]
    fn a_removed_annotation_referenced_by_the_structure_tree_is_deleted() {
        let mut adapter = adapter_with_annotation("Text", Some("proposal"));
        let page_id = PdfAdapter::page_ids(&adapter.document)[0];
        let Ok(Object::Dictionary(page)) = adapter.document.get_object(page_id) else {
            panic!("no page");
        };
        let Ok(Object::Array(annots)) = page.get(b"Annots") else {
            panic!("no annots");
        };
        let annot_ref = annots[0].clone();
        let mut objr = lopdf::Dictionary::new();
        objr.set("Type", Object::Name(b"OBJR".to_vec()));
        objr.set("Obj", annot_ref);
        let mut root = lopdf::Dictionary::new();
        root.set("Type", Object::Name(b"StructTreeRoot".to_vec()));
        root.set("K", Object::Dictionary(objr));
        let root_id = adapter.document.add_object(root);
        let catalog_id = adapter
            .document
            .trailer
            .get(b"Root")
            .and_then(Object::as_reference)
            .unwrap();
        if let Ok(Object::Dictionary(catalog)) = adapter.document.get_object_mut(catalog_id) {
            catalog.set("StructTreeRoot", Object::Reference(root_id));
        }
        adapter.sanitize_metadata().unwrap();
        let survivors = adapter
            .document
            .objects
            .values()
            .filter(|o| {
                matches!(o, Object::Dictionary(d)
                    if matches!(d.get(b"Contents"), Ok(Object::String(v, _)) if v == b"proposal"))
            })
            .count();
        assert_eq!(survivors, 0, "the comment object is still in the file");
    }

    /// A `/Link` is the one annotation kind that survives sanitisation, so its
    /// text is the only annotation value that can reach the output. It must
    /// still be scanned.
    #[test]
    fn a_link_annotation_that_holds_text_is_still_inspected() {
        let adapter = adapter_with_annotation("Link", Some("proposal"));
        assert_eq!(adapter.annotations_fields(), vec!["proposal".to_string()]);
    }

    /// An annotation with no text contributes nothing to the scan, but the
    /// enumeration still ran, so the row is still INSPECTED.
    #[test]
    fn an_annotation_with_no_text_contributes_nothing() {
        let adapter = adapter_with_annotation("Link", None);
        assert!(adapter.annotations_fields().is_empty());
        assert!(
            adapter.annotations_inspectable(),
            "the enumeration ran, so the scan must be reported"
        );
    }

    /// The end-to-end claim the panel's row rests on: a value that survives
    /// ONLY in an annotation is a residual match, and the report says the
    /// annotations were checked.
    #[test]
    fn a_value_that_survives_only_in_an_annotation_fails_verification() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pdf");
        adapter_with_annotation("Link", Some("SECRET"))
            .document
            .save(&path)
            .unwrap();

        let report = crate::verification::verify_output(&path, &[literal_rule("SECRET")], &[])
            .expect("verification runs");

        assert!(
            report.annotations_checked,
            "the annotations were enumerated, so the report must say so"
        );
        assert_eq!(
            report.remaining_matches, 1,
            "the annotation text is residual: {:?}",
            report.warnings
        );
        assert!(!report.passed);
    }

    /// The other side: an annotation holding no matched value leaves the report
    /// clean, so the row cannot be a permanent WARNING.
    #[test]
    fn an_annotation_with_no_matched_value_leaves_the_report_clean() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pdf");
        adapter_with_annotation("Link", Some("nothing sensitive"))
            .document
            .save(&path)
            .unwrap();

        let report = crate::verification::verify_output(&path, &[literal_rule("SECRET")], &[])
            .expect("verification runs");

        assert!(report.annotations_checked);
        assert_eq!(report.remaining_matches, 0, "{:?}", report.warnings);
    }

    /// C79 (owner decision, option C): link and bookmark targets are kept,
    /// but verification reads them, so a matched value fails the check.
    #[test]
    fn link_and_bookmark_targets_are_read_for_verification() {
        let uri = |text: &str| {
            let mut action = lopdf::Dictionary::new();
            action.set("S", Object::Name(b"URI".to_vec()));
            action.set(
                "URI",
                Object::String(text.as_bytes().to_vec(), lopdf::StringFormat::Literal),
            );
            Object::Dictionary(action)
        };
        let mut adapter = adapter_with_annotation("Link", None);
        let page_id = PdfAdapter::page_ids(&adapter.document)[0];
        let Ok(Object::Dictionary(page)) = adapter.document.get_object(page_id) else {
            panic!("no page");
        };
        let Ok(Object::Array(annots)) = page.get(b"Annots") else {
            panic!("no annots");
        };
        let annot_id = annots[0].as_reference().unwrap();
        if let Ok(Object::Dictionary(annot)) = adapter.document.get_object_mut(annot_id) {
            annot.set("A", uri("mailto:link@x"));
        }
        let outlines_id = add_outline(&mut adapter, &["Contact"]);
        let first = adapter
            .document
            .get_dictionary(outlines_id)
            .unwrap()
            .get(b"First")
            .and_then(Object::as_reference)
            .unwrap();
        if let Ok(Object::Dictionary(item)) = adapter.document.get_object_mut(first) {
            item.set("A", uri("mailto:mark@x"));
        }
        let fields = adapter.annotations_fields();
        assert!(fields.contains(&"mailto:link@x".to_string()), "{fields:?}");
        assert!(fields.contains(&"mailto:mark@x".to_string()), "{fields:?}");
    }

    /// Give the adapter's document an outline whose top-level items carry
    /// `titles`, in order. Returns the outline dictionary's object id.
    fn add_outline(adapter: &mut PdfAdapter, titles: &[&str]) -> ObjectId {
        let ids: Vec<ObjectId> = titles
            .iter()
            .map(|title| {
                let mut item = lopdf::Dictionary::new();
                item.set(
                    "Title",
                    Object::String(title.as_bytes().to_vec(), lopdf::StringFormat::Literal),
                );
                adapter.document.add_object(item)
            })
            .collect();
        // Siblings, linked the way a PDF generator links them.
        for (index, id) in ids.iter().enumerate() {
            if let Ok(Object::Dictionary(item)) = adapter.document.get_object_mut(*id) {
                if let Some(next) = ids.get(index + 1) {
                    item.set("Next", Object::Reference(*next));
                }
                if index > 0 {
                    item.set("Prev", Object::Reference(ids[index - 1]));
                }
            }
        }
        let mut outlines = lopdf::Dictionary::new();
        outlines.set("Type", Object::Name(b"Outlines".to_vec()));
        if let Some(first) = ids.first() {
            outlines.set("First", Object::Reference(*first));
        }
        if let Some(last) = ids.last() {
            outlines.set("Last", Object::Reference(*last));
        }
        outlines.set("Count", Object::Integer(ids.len() as i64));
        let outlines_id = adapter.document.add_object(outlines);
        let catalog_id = adapter
            .document
            .trailer
            .get(b"Root")
            .and_then(Object::as_reference)
            .expect("a catalog");
        if let Ok(Object::Dictionary(catalog)) = adapter.document.get_object_mut(catalog_id) {
            catalog.set("Outlines", Object::Reference(outlines_id));
        }
        outlines_id
    }

    /// A bookmark's `/Title` is a metadata string (TRD section 29 lists
    /// bookmarks with the Info dictionary, XMP and annotation `/Contents`), so
    /// verification has to scan it. Text extraction never reads an outline, so
    /// without this a value in a bookmark was neither redacted nor reported.
    #[test]
    fn a_bookmark_title_is_reported_as_a_metadata_field() {
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        add_outline(&mut adapter, &["proposal 2026"]);
        adapter.open().expect("opens");

        assert!(
            adapter
                .metadata_fields()
                .iter()
                .any(|value| value == "proposal 2026"),
            "the bookmark title must be an input verification scans: {:?}",
            adapter.metadata_fields()
        );
    }

    /// The end-to-end claim: a value that survives ONLY in a bookmark is a
    /// residual match, not a clean output.
    #[test]
    fn a_value_that_survives_only_in_a_bookmark_fails_verification() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pdf");
        let mut adapter = adapter_with_page(
            b"BT /F1 12 Tf 1 0 0 1 40 750 Tm (nothing sensitive) Tj ET",
            BTreeMap::new(),
        );
        add_outline(&mut adapter, &["proposal 2026"]);
        adapter.document.save(&path).unwrap();

        let report = crate::verification::verify_output(&path, &[literal_rule("proposal")], &[])
            .expect("verification runs");

        // Counted once for the metadata SEGMENT (TRD section 69 input 1) and
        // once for the metadata FIELD list (input 2), which is what a surviving
        // `/Info` value does too -- see the companion test below. The point
        // here is that it is reported at all.
        assert!(
            report.remaining_matches > 0,
            "a value in a bookmark must be reported, not passed: {:?}",
            report.warnings
        );
        assert!(!report.passed);
    }

    /// The companion case, for comparison: a value surviving in `/Info` is
    /// counted the same way, so a bookmark behaves like the metadata strings it
    /// is grouped with (TRD section 29) rather than like a new kind of input.
    #[test]
    fn a_value_that_survives_only_in_the_info_dictionary_is_counted_the_same_way() {
        let dir = tempfile::tempdir().unwrap();
        let info_path = dir.path().join("info.pdf");
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let mut info = lopdf::Dictionary::new();
        info.set(
            "Title",
            Object::String(b"proposal 2026".to_vec(), lopdf::StringFormat::Literal),
        );
        let info_id = adapter.document.add_object(info);
        adapter
            .document
            .trailer
            .set("Info", Object::Reference(info_id));
        adapter.document.save(&info_path).unwrap();

        let info_report =
            crate::verification::verify_output(&info_path, &[literal_rule("proposal")], &[])
                .expect("verification runs");

        let bookmark_path = dir.path().join("bookmark.pdf");
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        add_outline(&mut adapter, &["proposal 2026"]);
        adapter.document.save(&bookmark_path).unwrap();
        let bookmark_report =
            crate::verification::verify_output(&bookmark_path, &[literal_rule("proposal")], &[])
                .expect("verification runs");

        assert_eq!(
            bookmark_report.remaining_matches, info_report.remaining_matches,
            "a bookmark must be counted exactly as an `/Info` value is: \
             bookmark={} info={}",
            bookmark_report.remaining_matches, info_report.remaining_matches
        );
    }

    /// The negative case, so the scan cannot be a permanent warning: a bookmark
    /// with no matched value leaves the report clean.
    #[test]
    fn a_bookmark_with_no_matched_value_leaves_the_report_clean() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pdf");
        let mut adapter = adapter_with_page(
            b"BT /F1 12 Tf 1 0 0 1 40 750 Tm (nothing sensitive) Tj ET",
            BTreeMap::new(),
        );
        add_outline(&mut adapter, &["chapter one", "chapter two"]);
        adapter.document.save(&path).unwrap();

        let report = crate::verification::verify_output(&path, &[literal_rule("proposal")], &[])
            .expect("verification runs");

        assert_eq!(report.remaining_matches, 0, "{:?}", report.warnings);
        assert!(report.passed, "{:?}", report.warnings);
    }

    /// A nested bookmark is reached, not only the top level: an outline is a
    /// tree, and a value hides as readily in a sub-heading as in a chapter.
    #[test]
    fn a_nested_bookmark_title_is_reached() {
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        let outlines_id = add_outline(&mut adapter, &["level one"]);

        let mut child = lopdf::Dictionary::new();
        child.set(
            "Title",
            Object::String(b"proposal 2026".to_vec(), lopdf::StringFormat::Literal),
        );
        let child_id = adapter.document.add_object(child);
        let first = {
            let outlines = adapter
                .document
                .get_dictionary(outlines_id)
                .expect("the outline dictionary");
            outlines
                .get(b"First")
                .and_then(Object::as_reference)
                .expect("a first item")
        };
        if let Ok(Object::Dictionary(item)) = adapter.document.get_object_mut(first) {
            item.set("First", Object::Reference(child_id));
        }

        adapter.open().expect("opens");
        assert!(
            adapter
                .metadata_fields()
                .iter()
                .any(|value| value == "proposal 2026"),
            "a nested bookmark must be reached: {:?}",
            adapter.metadata_fields()
        );
    }

    /// A bookmark title is redacted by the same rules and the same numbering as
    /// body content (TRD section 29), so the write-back has to reach the
    /// outline dictionary and not only the information dictionary.
    #[test]
    fn a_bookmark_title_is_written_back_redacted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pdf");
        let mut adapter = adapter_with_page(b"BT ET", BTreeMap::new());
        add_outline(&mut adapter, &["proposal 2026"]);
        adapter.open().expect("opens");

        // Stand in for the pipeline: the segment carries the title, and the
        // engine returns the value it replaced.
        let segment = adapter
            .segments()
            .into_iter()
            .find(|segment| segment.segment_id == METADATA_SEGMENT)
            .expect("a metadata segment");
        assert!(
            segment.content.contains("proposal"),
            "the title must reach the rules: {:?}",
            segment.content
        );
        adapter.redact_metadata(&[crate::formats::TaggedReplacement {
            value: "proposal".to_string(),
            replacement: "[REDACTED-DOC-0001]".to_string(),
            start: 0,
            end: 8,
        }]);
        adapter.save(&path).expect("saves");

        let saved = Document::load(&path).expect("reloads");
        let titles = read_outline_titles(&saved);
        assert_eq!(titles.len(), 1);
        assert!(
            !titles[0].1.contains("proposal"),
            "the saved bookmark must not still name the value: {:?}",
            titles
        );
        assert!(
            titles[0].1.contains("[REDACTED-DOC-0001]"),
            "the saved bookmark must hold the tag: {:?}",
            titles
        );
    }

    /// The real-document regression (TRD sections 29, 29.1, 38, 69, 70).
    ///
    /// Runs `test.pdf` through the pipeline exactly as the GUI does and
    /// asserts the acceptance criteria on the result: the extracted word
    /// sequence, no out-of-bounds text, no empty operands, no `Tz`, the
    /// metadata policy, surviving link annotations and matching tag fonts.
    ///
    /// Runs against the reference `test.pdf`, verified by hash.
    #[test]
    fn real_document_criteria() {
        use crate::engine::pipeline::{run_pipeline, CancelToken, PipelineOptions};
        use crate::engine::replacement::ReplacementMode;
        use crate::models::{MatchType, RedactionRule, RuleCategory};

        let source = crate::test_inputs::test_pdf();
        let output = std::env::temp_dir().join("redactify_criteria_output.pdf");

        let rule = |id: &str, pattern: &str| RedactionRule {
            id: id.to_string(),
            name: pattern.to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Literal,
            case_sensitive: false,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        };
        let rules = [rule("rule-1", "total"), rule("rule-2", "proposal")];
        let options = PipelineOptions {
            replacement_mode: ReplacementMode::Labelled {
                prefix: "REDACTED".to_string(),
            },
            sanitise_metadata: true,
            ..Default::default()
        };
        let outcome = run_pipeline(&source, &output, &rules, &options, &CancelToken::new())
            .expect("the pipeline");

        // Every match is replaced, including the two in the metadata.
        assert_eq!(outcome.replacement_count, 62, "60 body + 2 metadata");
        let verification = outcome.verification.expect("verification ran");
        assert!(
            verification.passed,
            "verification must pass: {verification:?}"
        );
        assert_eq!(verification.remaining_matches, 0);

        let mut adapter = PdfAdapter::new(&output).expect("open the output");
        adapter.open().expect("parse the output");

        // 2c / 2d: no empty literal operand, and no `Tz` other than 100.
        for (page, stream) in &adapter.page_streams {
            let bytes = stream.as_slice();
            for index in 0..bytes.len().saturating_sub(1) {
                if bytes[index] == b'(' && bytes[index + 1] == b')' {
                    // `\()` is an escaped literal parenthesis, not an empty
                    // operand; only an even number of preceding backslashes
                    // leaves the `(` unescaped.
                    let mut backslashes = 0usize;
                    let mut cursor = index;
                    while cursor > 0 && bytes[cursor - 1] == b'\\' {
                        backslashes += 1;
                        cursor -= 1;
                    }
                    assert!(
                        backslashes % 2 == 1,
                        "page {page} carries an empty `()` operand"
                    );
                }
            }
            let mut index = 0usize;
            while let Some(position) = bytes[index..].windows(2).position(|w| w == b"Tz") {
                let at = index + position;
                let mut end = at;
                while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                    end -= 1;
                }
                let mut start = end;
                while start > 0
                    && (bytes[start - 1].is_ascii_digit()
                        || bytes[start - 1] == b'.'
                        || bytes[start - 1] == b'-')
                {
                    start -= 1;
                }
                let value: f32 = std::str::from_utf8(&bytes[start..end])
                    .unwrap_or("")
                    .parse()
                    .unwrap_or(100.0);
                assert!(
                    (value - 100.0).abs() < 0.001,
                    "page {page} introduces Tz {value}"
                );
                index = at + 2;
            }
        }

        // 2b: every tag is drawn at the value's width, so it cannot extend
        // past the page.
        let page_ids = PdfAdapter::page_ids(&adapter.document);
        for (page, stream) in &adapter.page_streams {
            let page_id = page_ids
                .get(*page as usize - 1)
                .copied()
                .unwrap_or(page_ids[0]);
            let page_width = media_box_width(&adapter.document, page_id);
            for (x, _y, size, tag, font) in tag_draws(stream) {
                let width = font
                    .text_width(&tag)
                    .map(|width| width / 1000.0 * size)
                    .unwrap_or(0.0);
                assert!(
                    x >= -0.5 && x + width <= page_width + 1.0,
                    "page {page} tag at {x} width {width} exceeds {page_width}"
                );
            }
        }

        // 3b: every tag is drawn in a standard font whose family matches one
        // the page itself uses.
        for page in adapter.page_streams.keys().copied().collect::<Vec<_>>() {
            let metrics = adapter.font_metrics_of(page);
            let allowed: std::collections::BTreeSet<&str> = metrics
                .values()
                .map(|metrics| FallbackFont::closest_to(&metrics.base_font).base_font)
                .collect();
            for (_x, _y, _size, _tag, font) in tag_draws(&adapter.page_streams[&page]) {
                assert!(
                    allowed.contains(font.base_font),
                    "page {page} draws a tag in {}, which does not match the page's families",
                    font.base_font
                );
            }
        }

        // The label must not cross any page border (TRD section 29.1): the
        // tag's box, at the position and size it was drawn, must lie inside
        // the page's media box.
        let mut violations: Vec<String> = Vec::new();
        for page in 1..=page_ids.len() as u32 {
            let page_id = page_ids
                .get(page as usize - 1)
                .copied()
                .unwrap_or(page_ids[0]);
            let page_bounds = adapter.page_box(page_id);
            let metrics = adapter.font_metrics_of(page);
            let stream = adapter.page_streams.get(&page).cloned().unwrap_or_default();
            let runs = adapter.text_runs(page, &stream);
            let offsets = run_char_offsets(&runs);
            for (index, run) in runs.iter().enumerate() {
                if !run.text.contains("[REDACTED") {
                    continue;
                }
                let Some(left) =
                    value_left_x(&runs, &offsets, index, offsets[index], Some(&metrics))
                else {
                    violations.push(format!("page {page}: cannot locate {:?}", run.text));
                    continue;
                };
                let Some(width) = text_width_resolved(
                    &run.text,
                    run.font.as_deref(),
                    run.font_size,
                    Some(&metrics),
                ) else {
                    violations.push(format!("page {page}: cannot size {:?}", run.text));
                    continue;
                };
                let size = run.font_size.unwrap_or(0.0);
                let baseline = run.matrix.map(|matrix| matrix[5]).unwrap_or(0.0);
                let right = left + width;
                let top = baseline + 0.9 * size;
                let bottom = baseline - 0.3 * size;
                if left < page_bounds[0] - 0.5
                    || right > page_bounds[2] + 0.5
                    || top > page_bounds[3] + 0.5
                    || bottom < page_bounds[1] - 0.5
                {
                    violations.push(format!(
                        "page {page} {:?} font={:?} size={size} left={left:.2} right={right:.2} \
                         top={top:.2} bottom={bottom:.2} page={page_bounds:?}",
                        run.text, run.font
                    ));
                }
            }
        }
        assert!(
            violations.is_empty(),
            "labels outside the page:\n{}",
            violations.join("\n")
        );

        // The page must keep its right margin (TRD section 29.1's "margin
        // limit"). A replacement may grow a line into the margin, but not to
        // the border: a full-width running header whose tag consumed the whole
        // margin ended 1 pt from the page edge and read as text running off the
        // page.
        let mut narrow_margins: Vec<String> = Vec::new();
        for page in 1..=page_ids.len() as u32 {
            let page_id = page_ids
                .get(page as usize - 1)
                .copied()
                .unwrap_or(page_ids[0]);
            let page_bounds = adapter.page_box(page_id);
            let width = page_bounds[2] - page_bounds[0];
            let allowed = page_bounds[2] - width * TAG_MARGIN_FRACTION;
            let metrics = adapter.font_metrics_of(page);
            let stream = adapter.page_streams.get(&page).cloned().unwrap_or_default();
            let runs = adapter.text_runs(page, &stream);
            let offsets = run_char_offsets(&runs);
            for (index, run) in runs.iter().enumerate() {
                let Some(left) = run_left_x(&runs, index, Some(&metrics)) else {
                    continue;
                };
                let Some(run_width) = text_width_resolved(
                    &run.text,
                    run.font.as_deref(),
                    run.font_size,
                    Some(&metrics),
                ) else {
                    continue;
                };
                // Skip a run whose own text is the tag: the tag may be drawn
                // right up to the limit, so the test is about the whole line.
                let _ = offsets;
                if left + run_width > allowed + 0.5 {
                    narrow_margins.push(format!(
                        "page {page} {:?} ends at {:.2}, past the margin limit {:.2}",
                        run.text,
                        left + run_width,
                        allowed
                    ));
                }
            }
        }
        assert!(
            narrow_margins.is_empty(),
            "text inside the page margin:\n{}",
            narrow_margins.join("\n")
        );

        // 3c: one `LAYOUT_ADJUSTED` per refitted line, not per tag.
        let layout = verification
            .warnings
            .iter()
            .find(|warning| {
                warning.code == crate::models::verification_warning_code::LAYOUT_ADJUSTED
            })
            .expect("a LAYOUT_ADJUSTED warning");
        let mut lines: std::collections::BTreeSet<(u32, i32)> = std::collections::BTreeSet::new();
        let mut tag_runs = 0usize;
        for (page, stream) in &adapter.page_streams {
            for run in adapter.text_runs(*page, stream) {
                if !run.text.starts_with("[REDACTED") {
                    continue;
                }
                tag_runs += 1;
                // The same key the adapter records: the run's own matrix y,
                // quantised. Using the engine's own extraction keeps the two
                // counts comparable.
                let y = run.matrix.map(|matrix| matrix[5]).unwrap_or(0.0);
                lines.insert((*page, (y * 100.0) as i32));
            }
        }
        assert_eq!(
            layout.count,
            lines.len(),
            "one LAYOUT_ADJUSTED per refitted line ({tag_runs} tags on {} lines)",
            lines.len()
        );

        // 2a: the extracted word sequence equals the source's with each match
        // replaced by a tag.
        const PLACEHOLDER: &str = "\u{FFFC}";
        let mut source_adapter = PdfAdapter::new(&source).expect("open the source");
        source_adapter.open().expect("parse the source");
        let mut expected: Vec<String> = Vec::new();
        for segment in source_adapter.segments() {
            if segment.segment_type == "pdf_metadata" {
                continue;
            }
            let mut spans =
                crate::engine::matcher::find_matches(&segment.content, &rules, &CancelToken::new())
                    .expect("matches");
            // `find_matches` does not promise an order, so sort by offset
            // descending: a replacement changes the length, and an earlier
            // span must not be shifted by one applied after it.
            spans.sort_by_key(|span| std::cmp::Reverse(span.start));
            let mut text = segment.content.clone();
            for span in &spans {
                text.replace_range(span.start..span.end, PLACEHOLDER);
            }
            expected.extend(text.split_whitespace().map(str::to_string));
        }
        let mut actual: Vec<String> = Vec::new();
        for segment in adapter.segments() {
            if segment.segment_type == "pdf_metadata" {
                continue;
            }
            let mut text = segment.content.clone();
            while let Some(at) = text.find("[REDACTED-") {
                let Some(end) = text[at..].find(']') else {
                    break;
                };
                text.replace_range(at..at + end + 1, PLACEHOLDER);
            }
            actual.extend(text.split_whitespace().map(str::to_string));
        }
        // A tag next to punctuation may extract attached (`[TAG]:`) or split
        // (`[TAG]`, `:`), depending on whether the reader groups by position.
        // Split the placeholder out of a token on BOTH sides so the comparison
        // is about the words, not the tokenizer.
        fn split_placeholder(words: Vec<String>) -> Vec<String> {
            let mut out = Vec::new();
            for word in words {
                let mut current = String::new();
                for ch in word.chars() {
                    if ch == '\u{FFFC}' {
                        if !current.is_empty() {
                            out.push(std::mem::take(&mut current));
                        }
                        out.push(ch.to_string());
                    } else {
                        current.push(ch);
                    }
                }
                if !current.is_empty() {
                    out.push(current);
                }
            }
            out
        }
        let expected = split_placeholder(expected);
        let actual = split_placeholder(actual);
        if let Some(at) = expected.iter().zip(actual.iter()).position(|(a, b)| a != b) {
            let lo = at.saturating_sub(6);
            panic!(
                "word {at} differs: expected {:?}, actual {:?}\nexpected: {:?}\nactual:   {:?}",
                expected.get(at),
                actual.get(at),
                &expected[lo..(at + 6).min(expected.len())],
                &actual[lo..(at + 6).min(actual.len())],
            );
        }
        assert_eq!(
            expected.len(),
            actual.len(),
            "the word counts must match (expected {} vs actual {})",
            expected.len(),
            actual.len()
        );

        // 2e: the metadata policy. Title and Subject carry the tag, and every
        // other field survives.
        let meta = |key: &str| {
            adapter
                .metadata
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };
        assert!(
            meta("Title").contains("[REDACTED-"),
            "title: {}",
            meta("Title")
        );
        assert!(
            meta("Subject").contains("[REDACTED-"),
            "subject: {}",
            meta("Subject")
        );
        assert!(!meta("Title").to_lowercase().contains("proposal"));
        assert!(!meta("Subject").to_lowercase().contains("proposal"));
        assert_eq!(meta("Author"), "Adler, Stephanie");
        assert!(meta("Producer").contains("Microsoft"));
        assert!(meta("CreationDate").starts_with("D:"));

        // 3a: the link annotations survive.
        let mut links = 0usize;
        for page_id in PdfAdapter::page_ids(&adapter.document) {
            let Ok(Object::Dictionary(page)) = adapter.document.get_object(page_id) else {
                continue;
            };
            let Some(Object::Array(annots)) =
                page.get(b"Annots").ok().and_then(|a| adapter.resolve(a))
            else {
                continue;
            };
            links += annots
                .iter()
                .filter(|annot| adapter.annotation_is_link(annot))
                .count();
        }
        assert_eq!(links, 7, "the 7 /Link annotations must survive");
    }

    // ------------------------------------------------------------------
    // Scanned-page OCR (TRD section 34, decision D-b)
    // ------------------------------------------------------------------

    /// A one-page PDF whose page is a single full-bleed JPEG scan.
    fn write_scanned_pdf(path: &std::path::Path, image: &DynamicImage) {
        let rgb = image.to_rgb8();
        let (width, height) = (rgb.width(), rgb.height());
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .expect("jpeg encode");
        let jpeg = jpeg.into_inner();

        let mut document = Document::with_version("1.7");
        let mut image_dict = lopdf::Dictionary::new();
        image_dict.set("Type", Object::Name(b"XObject".to_vec()));
        image_dict.set("Subtype", Object::Name(b"Image".to_vec()));
        image_dict.set("Width", Object::Integer(width as i64));
        image_dict.set("Height", Object::Integer(height as i64));
        image_dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        image_dict.set("BitsPerComponent", Object::Integer(8));
        image_dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));
        let image_id = document.add_object(Object::Stream(lopdf::Stream::new(image_dict, jpeg)));

        let content = format!("q {width} 0 0 {height} 0 0 cm /Im0 Do Q").into_bytes();
        let content_id = document.add_object(Object::Stream(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            content,
        )));

        let mut xobjects = lopdf::Dictionary::new();
        xobjects.set("Im0", Object::Reference(image_id));
        let mut resources = lopdf::Dictionary::new();
        resources.set("XObject", xobjects);

        let mut page = lopdf::Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("MediaBox", box_object(0, 0, width as i64, height as i64));
        page.set("Resources", resources);
        page.set("Contents", Object::Reference(content_id));
        let page_id = document.add_object(page);

        let mut pages = lopdf::Dictionary::new();
        pages.set("Type", Object::Name(b"Pages".to_vec()));
        pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages.set("Count", Object::Integer(1));
        let pages_id = document.add_object(pages);
        if let Ok(Object::Dictionary(page)) = document.get_object_mut(page_id) {
            page.set("Parent", Object::Reference(pages_id));
        }
        let mut catalog = lopdf::Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        let catalog_id = document.add_object(catalog);
        document.trailer.set("Root", Object::Reference(catalog_id));
        document.save(path).expect("save scanned pdf");
    }

    /// A scan of one word, as the adapter reads it: page 1 flagged, the word
    /// present, its box mapped into the page's user space.
    #[test]
    #[cfg(feature = "ocr")]
    fn a_scanned_page_is_read_and_its_words_exposed() {
        let image = crate::formats::ocr::test_support::text_image("proposal");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.pdf");
        write_scanned_pdf(&path, &image);

        let mut adapter = PdfAdapter::new(&path).unwrap();
        adapter.open().unwrap();

        assert_eq!(adapter.pages_needing_ocr(), &[1]);
        let words = adapter.ocr_words.get(&1).expect("the scan was read");
        let texts: Vec<String> = words.iter().map(|s| s.word.text.clone()).collect();
        assert!(
            words
                .iter()
                .any(|s| s.word.text.to_lowercase().contains("proposal")),
            "the scan's word must be read, got {texts:?}"
        );
        // The pixel box is mapped into the page's user space, whose box is
        // the image's own dimensions in points. The engine's recognition
        // input is padded, so a box may overhang an edge by a few points --
        // the same tolerance the image adapter documents; the fill clips it.
        for scanned in words {
            let bounds = scanned.page_bounds;
            assert!(bounds.x >= -8.0, "{bounds:?}");
            assert!(bounds.y >= -8.0, "{bounds:?}");
            assert!(
                bounds.x + bounds.width <= image.width() as f32 + 8.0
                    && bounds.y + bounds.height <= image.height() as f32 + 8.0,
                "the word box must sit on the page within the OCR overhang, got {bounds:?}"
            );
        }
    }

    /// A match in a scan is painted out of the image's pixels, and the saved
    /// XObject carries the redacted pixels -- the original bytes are gone.
    #[test]
    #[cfg(feature = "ocr")]
    fn a_matched_scanned_word_is_painted_out_of_the_pixels() {
        let image = crate::formats::ocr::test_support::text_image("proposal");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.pdf");
        write_scanned_pdf(&path, &image);
        let output = dir.path().join("out.pdf");

        let mut adapter = PdfAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let words = adapter.ocr_words.get(&1).expect("the scan was read");
        let scanned = words
            .iter()
            .find(|s| s.word.text.to_lowercase().contains("proposal"))
            .expect("the word");
        let pixel_box = scanned.word.bounds;
        let image_object = scanned.image_object;
        let segment_id = "ocrpage1l0".to_string();

        adapter
            .replace_segment_tagged(
                &segment_id,
                "",
                &[crate::formats::TaggedReplacement {
                    value: "proposal".to_string(),
                    replacement: "[REDACTED-NOUN-0001]".to_string(),
                    start: 0,
                    end: 8,
                }],
            )
            .unwrap();

        // The painted image is marked dirty, so save must rewrite the stream.
        let entry = adapter
            .scanned_images
            .get(&(1, image_object))
            .expect("the scan's pixels are held");
        assert!(entry.dirty);

        adapter.save(&output).unwrap();

        // Independently: reload the output, find the image stream, and check
        // that it is flate-compressed RGB whose word box is now all black.
        let reloaded = Document::load(&output).unwrap();
        let Object::Stream(stream) = reloaded.get_object(image_object).unwrap() else {
            panic!("the image object must survive");
        };
        assert!(
            dict_names(&stream.dict, b"Filter")
                .iter()
                .any(|name| name == "FlateDecode"),
            "the rewritten stream must be FlateDecode: {:?}",
            dict_names(&stream.dict, b"Filter")
        );
        let samples = inflate_bytes(&stream.content).expect("inflate");
        let left = pixel_box.x.max(0.0).floor() as u32;
        let top = pixel_box.y.max(0.0).floor() as u32;
        let right = ((pixel_box.x + pixel_box.width).ceil() as u32).min(entry.width);
        let bottom = ((pixel_box.y + pixel_box.height).ceil() as u32).min(entry.height);
        let stride = entry.width as usize * 3;
        let mut lit = 0usize;
        for y in top..bottom {
            for x in left..right {
                let at = y as usize * stride + x as usize * 3;
                if samples[at] != 0 || samples[at + 1] != 0 || samples[at + 2] != 0 {
                    lit += 1;
                }
            }
        }
        assert_eq!(lit, 0, "every pixel of the word's box must be painted out");
    }

    /// A scanned page the engine read is inspected content: no
    /// `unsupported_content` warning, and verification's OCR row reports the
    /// scan as read.
    #[test]
    #[cfg(feature = "ocr")]
    fn a_read_scan_is_not_reported_as_uninspected() {
        let image = crate::formats::ocr::test_support::text_image("proposal");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.pdf");
        write_scanned_pdf(&path, &image);

        let mut adapter = PdfAdapter::new(&path).unwrap();
        adapter.open().unwrap();

        assert!(
            adapter.unsupported_content().is_empty(),
            "the scan was read; it must not be reported as uninspected: {:?}",
            adapter.unsupported_content()
        );
        assert!(adapter.ocr_checked());
    }

    /// A pre-cancelled token stops the scanned-page read: the job must not
    /// report partial OCR as success.
    #[test]
    #[cfg(feature = "ocr")]
    fn a_pre_cancelled_token_stops_the_scanned_page_read() {
        let image = crate::formats::ocr::test_support::text_image("proposal");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.pdf");
        write_scanned_pdf(&path, &image);

        let mut adapter = PdfAdapter::new(&path).unwrap();
        let cancel = crate::engine::pipeline::CancelToken::new();
        cancel.cancel();
        DocumentAdapter::set_cancel_token(&mut adapter, &cancel);

        let result = adapter.open();
        assert!(
            matches!(result, Err(RedactifyError::Cancelled)),
            "expected Err(Cancelled), got {result:?}"
        );
    }

    /// A scan whose engine could not read the pixels keeps its warning: the
    /// page is reported as uninspected, never as clean.
    #[test]
    #[cfg(feature = "ocr")]
    fn an_undecodable_scan_stays_reported_as_uninspected() {
        use lopdf::Stream;
        // A scan whose stream claims a filter no decoder here supports.
        let mut document = Document::with_version("1.7");
        let mut image_dict = lopdf::Dictionary::new();
        image_dict.set("Type", Object::Name(b"XObject".to_vec()));
        image_dict.set("Subtype", Object::Name(b"Image".to_vec()));
        image_dict.set("Width", Object::Integer(2));
        image_dict.set("Height", Object::Integer(2));
        image_dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        image_dict.set("BitsPerComponent", Object::Integer(8));
        image_dict.set("Filter", Object::Name(b"JBIG2Decode".to_vec()));
        let image_id = document.add_object(Object::Stream(Stream::new(image_dict, vec![0u8; 4])));
        let content = b"q 2 0 0 2 0 0 cm /Im0 Do Q".to_vec();
        let content_id = document.add_object(Object::Stream(Stream::new(
            lopdf::Dictionary::new(),
            content,
        )));
        let mut xobjects = lopdf::Dictionary::new();
        xobjects.set("Im0", Object::Reference(image_id));
        let mut resources = lopdf::Dictionary::new();
        resources.set("XObject", xobjects);
        let mut page = lopdf::Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("MediaBox", box_object(0, 0, 2, 2));
        page.set("Resources", resources);
        page.set("Contents", Object::Reference(content_id));
        let page_id = document.add_object(page);
        let mut pages = lopdf::Dictionary::new();
        pages.set("Type", Object::Name(b"Pages".to_vec()));
        pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages.set("Count", Object::Integer(1));
        let pages_id = document.add_object(pages);
        if let Ok(Object::Dictionary(page)) = document.get_object_mut(page_id) {
            page.set("Parent", Object::Reference(pages_id));
        }
        let mut catalog = lopdf::Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        let catalog_id = document.add_object(catalog);
        document.trailer.set("Root", Object::Reference(catalog_id));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.pdf");
        document.save(&path).unwrap();

        let mut adapter = PdfAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        assert!(
            !adapter.ocr_words.contains_key(&1),
            "an undecodable scan must yield no words"
        );
        assert!(
            !adapter.unsupported_content().is_empty(),
            "the page must stay reported as uninspected"
        );
        assert!(!adapter.ocr_checked());
    }
}
