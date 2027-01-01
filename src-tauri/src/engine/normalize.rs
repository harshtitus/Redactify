//! Unicode normalisation for the matching engine (TRD section 16, UI spec
//! section 23).
//!
//! The engine must operate on normalized content **while retaining a mapping to
//! the original document coordinates**. A rule written `é` (NFC, U+00E9) has to
//! match a document that stores `e` + U+0301 (NFD), and the match still has to
//! report the original byte range: a caller that wrote the replacement at the
//! normalized offset would edit the wrong bytes of the original file.
//!
//! The content is normalised to NFC. Canonical composition never crosses a
//! *starter* boundary, so the text is split into canonical combining sequences
//! (a starter plus the marks that follow it) and each sequence is normalised on
//! its own. The concatenation of those results is the NFC of the whole string,
//! and every character of a sequence's result is known to have come from that
//! sequence's original byte range.
//!
//! Hangul is the one script whose composition spans several starters, so a
//! sequence that begins with a Hangul jamo keeps the jamo that follow it.
//!
//! Text that is already NFC is returned with an identity map and
//! `changed == false`, so the common case costs one comparison and no
//! allocation beyond the copy the map needs.

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Content in NFC, with a map back to the original byte offsets.
///
/// `starts` and `ends` are parallel to the **characters** of `text`, not to its
/// bytes: a character that came from a combining sequence maps to the whole
/// original sequence, which is the conservative answer a range mapping needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Normalized {
    /// The NFC form of the content.
    pub text: String,
    /// Byte offset in the original string where each char of `text` starts.
    starts: Vec<usize>,
    /// Byte offset in the original string one past each char of `text`.
    ends: Vec<usize>,
    /// Byte offset of each char within `text` itself.
    nfc_starts: Vec<usize>,
    /// Whether `text` differs from the original string.
    pub changed: bool,
}

impl Normalized {
    /// The original byte range that produced `text[start..end]`.
    ///
    /// The range is widened to whole characters, so a match that begins or ends
    /// inside a composed character still maps to the bytes that character came
    /// from. An empty range maps to a zero-width range at the original position
    /// of the nearest character.
    pub fn original_range(&self, start: usize, end: usize) -> (usize, usize) {
        let chars = self.starts.len();
        if chars == 0 {
            return (0, 0);
        }
        // `start` and `end` are byte offsets in `text`, so the search runs on
        // the offsets of `text`, not on the original ones.
        // They are sorted, so both searches are binary: this runs once per match,
        // and walking from the start made a long text quadratic.
        if start >= self.text.len() {
            return (self.starts[chars - 1], self.ends[chars - 1]);
        }
        // Index of the first char of `text` that ends after `start`: a char ends
        // where the next one starts.
        let first = self.nfc_starts[1..].partition_point(|&offset| offset <= start);
        // Index one past the last char of `text` that starts before `end`.
        let last = first + self.nfc_starts[first..].partition_point(|&offset| offset < end);
        if last <= first {
            return (self.starts[first], self.ends[first]);
        }
        (self.starts[first], self.ends[last - 1])
    }

    /// True when the whole string was left alone, so a caller may skip the map.
    #[cfg(test)] // housekeeping 2026-11-29: only tests call this
    pub fn is_identity(&self) -> bool {
        !self.changed
    }
}

/// Normalise `text` to NFC, retaining a byte-offset map to the original.
pub fn normalize(text: &str) -> Normalized {
    if text.is_empty() {
        return Normalized {
            text: String::new(),
            starts: Vec::new(),
            ends: Vec::new(),
            nfc_starts: Vec::new(),
            changed: false,
        };
    }

    // Byte offset of every char, plus one past the end.
    let mut boundaries: Vec<usize> = text.char_indices().map(|(offset, _)| offset).collect();
    boundaries.push(text.len());

    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut starts: Vec<usize> = Vec::with_capacity(chars.len());
    let mut ends: Vec<usize> = Vec::with_capacity(chars.len());
    let mut nfc_starts: Vec<usize> = Vec::with_capacity(chars.len());

    let mut i = 0usize;
    while i < chars.len() {
        // F23: invisible characters are dropped and no-break spaces read as a
        // space, so neither can split a value away from its rule.
        if is_invisible(chars[i]) {
            i += 1;
            continue;
        }
        if is_no_break_space(chars[i]) {
            nfc_starts.push(out.len());
            out.push(' ');
            starts.push(boundaries[i]);
            ends.push(boundaries[i + 1]);
            i += 1;
            continue;
        }
        // A sequence is a starter plus the combining marks that follow it. A
        // leading combining mark (malformed text) is its own sequence.
        let mut j = i + 1;
        if is_starter(chars[i]) {
            while j < chars.len() && continues_sequence(chars[i], chars[j]) {
                j += 1;
            }
        }

        let group_start = boundaries[i];
        let group_end = boundaries[j];
        let group: String = chars[i..j].iter().collect();
        let composed: String = group.nfc().collect();

        // Each character of the result maps to the whole original sequence:
        // composition may consume several source characters into one result
        // character, so any narrower mapping would be a guess.
        for character in composed.chars() {
            nfc_starts.push(out.len());
            out.push(character);
            starts.push(group_start);
            ends.push(group_end);
        }
        i = j;
    }

    let changed = out != text;
    Normalized {
        text: out,
        starts,
        ends,
        nfc_starts,
        changed,
    }
}

/// Soft hyphen, zero-width space/joiners, word joiner and BOM.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
    )
}

/// No-break and fixed-width spaces that a reader sees as an ordinary space.
fn is_no_break_space(character: char) -> bool {
    matches!(
        character,
        '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// A starter is a character that canonical composition will not move behind.
///
/// Hangul jamo are starters (combining class zero) even though they compose
/// with the jamo around them; [`continues_sequence`] is what decides whether
/// they stay in one sequence.
fn is_starter(character: char) -> bool {
    !is_combining_mark(character)
}

/// Whether `next` continues the sequence begun by `starter`.
fn continues_sequence(starter: char, next: char) -> bool {
    if is_combining_mark(next) {
        return true;
    }
    // Hangul jamo all have combining class zero but still compose with the
    // jamo before them, so they must stay in one sequence.
    is_hangul_jamo(starter) && is_hangul_jamo(next)
}

/// Hangul jamo blocks that take part in canonical composition.
fn is_hangul_jamo(character: char) -> bool {
    let code = character as u32;
    (0x1100..=0x11FF).contains(&code)
        || (0xA960..=0xA97F).contains(&code)
        || (0xD7B0..=0xD7FF).contains(&code)
}

/// The characters for which `str::to_lowercase()` does **not** already produce
/// the simple case folding target.
///
/// Generated from the `Simple_Case_Folding` equivalence classes (Unicode 16.0,
/// the table `regex-syntax` carries as `CASE_FOLDING_SIMPLE`), by taking the
/// smallest lowercase, non-combining member of each class as its canonical
/// representative and keeping only the entries where the single-character
/// lowercase mapping disagrees with that representative.
///
/// Every one of the 2937 classes folds consistently under this table plus
/// `to_lowercase()`: no class maps two members to different values. That is the
/// property the numbering key needs, and it is the property a hand-written
/// list cannot be trusted to have -- the previous four-entry list here missed
/// `K` (U+212A) vs `k`, `ſ` (U+017F) vs `s`, `µ` vs `μ` and the whole
/// Cyrillic U+1C80..U+1C8A block.
///
/// U+0345 (combining ypogegrammeni) is added by hand: Unicode folds it to
/// `ι` (`CaseFolding.txt`, status `C`), but the equivalence-class table omits it
/// because its target has no back-mapping. The addition is consistent with the
/// iota class, whose representative is already `ι`.
///
/// The generator's own notion of "lowercase" is a Unicode version behind the
/// Rust one for a few recently encoded pairs (U+1C89/U+1C8A, U+A7CC/U+A7CD,
/// U+A7DA/U+A7DB and the U+10D50..U+10D85 Garay block), so the entries for those
/// were dropped: `to_lowercase()` already produces the correct target there.
/// The invariant test below pins this -- every target listed here must be a
/// fixed point of the fold, which is exactly what those 25 entries were not.
const CASE_FOLDING_PATCH: &[(char, char)] = &[
    ('\u{017f}', '\u{0073}'),
    ('\u{0345}', '\u{03b9}'),
    ('\u{039c}', '\u{00b5}'),
    ('\u{03a3}', '\u{03c2}'),
    ('\u{03bc}', '\u{00b5}'),
    ('\u{03c3}', '\u{03c2}'),
    ('\u{03d0}', '\u{03b2}'),
    ('\u{03d1}', '\u{03b8}'),
    ('\u{03d5}', '\u{03c6}'),
    ('\u{03d6}', '\u{03c0}'),
    ('\u{03f0}', '\u{03ba}'),
    ('\u{03f1}', '\u{03c1}'),
    ('\u{03f5}', '\u{03b5}'),
    ('\u{1c80}', '\u{0432}'),
    ('\u{1c81}', '\u{0434}'),
    ('\u{1c82}', '\u{043e}'),
    ('\u{1c83}', '\u{0441}'),
    ('\u{1c84}', '\u{0442}'),
    ('\u{1c85}', '\u{0442}'),
    ('\u{1c86}', '\u{044a}'),
    ('\u{1c87}', '\u{0463}'),
    ('\u{1c88}', '\u{a64b}'),
    ('\u{1e9b}', '\u{1e61}'),
    ('\u{1fbe}', '\u{03b9}'),
    ('\u{1fd3}', '\u{0390}'),
    ('\u{1fe3}', '\u{03b0}'),
    ('\u{a64a}', '\u{a64b}'),
    ('\u{a7cb}', '\u{0264}'),
    ('\u{a7dc}', '\u{019b}'),
    ('\u{a7dd}', '\u{0277}'),
    ('\u{a7e2}', '\u{027c}'),
    ('\u{ab6c}', '\u{ab4b}'),
    ('\u{ab6d}', '\u{ab4c}'),
    ('\u{fb06}', '\u{fb05}'),
    ('\u{1df40}', '\u{1df41}'),
    ('\u{1df48}', '\u{1df49}'),
    ('\u{1df4a}', '\u{1df4b}'),
    ('\u{1df4d}', '\u{1df4e}'),
    ('\u{1df51}', '\u{1df52}'),
    ('\u{1df68}', '\u{1df69}'),
    ('\u{1df6a}', '\u{1df6b}'),
    ('\u{1df6c}', '\u{1df6d}'),
    ('\u{1df6e}', '\u{1df6f}'),
    ('\u{1df72}', '\u{1df73}'),
    ('\u{1df74}', '\u{1df75}'),
    ('\u{1df76}', '\u{1df77}'),
    ('\u{1df78}', '\u{1df79}'),
    ('\u{1df7a}', '\u{1df7b}'),
    ('\u{1df7c}', '\u{1df7d}'),
    ('\u{1df7e}', '\u{1df7f}'),
    ('\u{1df95}', '\u{00df}'),
];

/// Unicode **simple** case folding, for the numbering comparison key
/// (TRD section 38.1.1.1 rule 4) and for the label-disclosure check.
///
/// Two mappings are composed:
///
/// 1. [`CASE_FOLDING_PATCH`], for the characters where the simple fold target
///    is not what `to_lowercase()` produces.
/// 2. `char::to_lowercase()`, restricted to its **single-character** form.
///    A multi-character expansion is the *full* lowercase mapping, which simple
///    case folding does not perform: `İ` (U+0130) would become `i` + U+0307
///    under the full mapping, and stays `İ` under the simple one.
pub fn simple_case_fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for character in text.chars() {
        if let Ok(index) =
            CASE_FOLDING_PATCH.binary_search_by_key(&character, |(source, _)| *source)
        {
            folded.push(CASE_FOLDING_PATCH[index].1);
            continue;
        }
        let mut lowered = character.to_lowercase();
        match (lowered.next(), lowered.next()) {
            (Some(single), None) => folded.push(single),
            // No mapping, or a full mapping that simple folding does not take.
            _ => folded.push(character),
        }
    }
    folded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn ascii_is_unchanged_and_identity() {
        let normalized = normalize("plain ASCII text");
        assert_eq!(normalized.text, "plain ASCII text");
        assert!(normalized.is_identity());
        assert_eq!(normalized.original_range(6, 11), (6, 11));
    }

    #[test]
    fn nfd_content_is_composed_to_nfc() {
        // `e` + U+0301 (combining acute) is NFD; its NFC is `é`.
        let normalized = normalize("cafe\u{0301}");
        assert_eq!(normalized.text, "caf\u{e9}");
        assert!(normalized.changed);
    }

    #[test]
    fn a_composed_character_maps_to_its_whole_source_sequence() {
        // "cafe" + e + combining acute: the `é` is the 4th character and came
        // from the 4th and 5th source characters (bytes 4..7).
        let normalized = normalize("cafe\u{0301}");
        assert_eq!(normalized.text, "caf\u{e9}");
        let (start, end) = normalized.original_range(3, 4);
        assert_eq!(
            (start, end),
            (3, 6),
            "the composed char must map to both source chars"
        );
    }

    #[test]
    fn a_range_after_a_composed_character_keeps_its_own_offsets() {
        let normalized = normalize("cafe\u{0301} bar");
        assert_eq!(normalized.text, "caf\u{e9} bar");
        // "bar" is bytes 6..9 of the NFC text, source bytes 7..10.
        let (start, end) = normalized.original_range(6, 9);
        assert_eq!((start, end), (7, 10));
    }

    #[test]
    fn hangul_jamo_compose_into_one_syllable() {
        // U+1100 + U+1161 + U+11A8 is the NFD of U+AC01 (각).
        let normalized = normalize("\u{1100}\u{1161}\u{11A8}");
        assert_eq!(normalized.text, "\u{ac01}");
        assert!(normalized.changed);
        let (start, end) = normalized.original_range(0, 3);
        assert_eq!((start, end), (0, 9), "all three jamo are one sequence");
    }

    #[test]
    fn simple_case_fold_matches_lowercase_for_ordinary_text() {
        assert_eq!(simple_case_fold("Proposal"), "proposal");
        assert_eq!(simple_case_fold("PROPOSAL"), "proposal");
        assert_eq!(simple_case_fold("Straße"), "straße");
    }

    #[test]
    fn simple_case_fold_keeps_dotted_capital_i_distinct() {
        // Full lowercase would expand `İ` to `i` + combining dot; simple case
        // folding leaves it alone, so it is not the same value as `i`.
        assert_eq!(simple_case_fold("\u{130}"), "\u{130}");
        assert_ne!(simple_case_fold("\u{130}"), simple_case_fold("i"));
    }

    #[test]
    fn simple_case_fold_unifies_final_sigma() {
        // `Σ`, `σ` and `ς` are one value under simple case folding, but not
        // under `to_lowercase()`, which leaves `ς` alone. Asserted as an
        // equivalence rather than as one particular representative: which of
        // the three is canonical is arbitrary, that all three agree is not.
        assert_eq!(simple_case_fold("\u{3a3}"), simple_case_fold("\u{3c3}"));
        assert_eq!(simple_case_fold("\u{3c2}"), simple_case_fold("\u{3c3}"));
    }

    #[test]
    fn simple_case_fold_leaves_sharp_s_alone() {
        // Simple case folding has no mapping for `ß` (only the full one expands
        // it to `ss`), and neither does `to_lowercase()`.
        assert_eq!(simple_case_fold("\u{df}"), "\u{df}");
        assert_eq!(simple_case_fold("\u{1e9e}"), "\u{df}");
    }

    /// The characters the four-entry hand-written list missed.
    ///
    /// Each of these is a class where `to_lowercase()` and simple case folding
    /// disagree, so a fold built only from `to_lowercase()` gives two spellings
    /// of one value two different keys -- and therefore two tag numbers.
    #[test]
    fn simple_case_fold_unifies_the_classes_the_hand_list_missed() {
        // Kelvin sign vs `k` vs `K`.
        assert_eq!(simple_case_fold("\u{212a}"), "k");
        assert_eq!(simple_case_fold("K"), "k");
        assert_eq!(simple_case_fold("k"), "k");
        // Long s vs `s`.
        assert_eq!(simple_case_fold("\u{17f}"), "s");
        assert_eq!(simple_case_fold("S"), "s");
        // Micro sign vs Greek mu.
        assert_eq!(simple_case_fold("\u{b5}"), simple_case_fold("\u{3bc}"));
        assert_eq!(simple_case_fold("\u{39c}"), simple_case_fold("\u{3bc}"));
        // A Cyrillic block where lowercase and uppercase both fold.
        assert_eq!(simple_case_fold("\u{1c80}"), simple_case_fold("\u{432}"));
        assert_eq!(simple_case_fold("\u{1c88}"), simple_case_fold("\u{a64b}"));
        // Angstrom sign vs `å`.
        assert_eq!(simple_case_fold("\u{212b}"), simple_case_fold("\u{e5}"));
    }

    /// The property the numbering key depends on: **every member of a case
    /// folding class folds to the same value.** Two spellings of one value must
    /// share a tag number (TRD section 38.1.1.1 rule 4), which is impossible if
    /// the fold is not a function on the classes.
    #[test]
    fn every_case_folding_class_folds_to_one_value() {
        // Each tuple is one equivalence class, from the Unicode
        // `Simple_Case_Folding` table. A class whose members do not agree would
        // split one value across two numbers.
        let classes: &[&[char]] = &[
            &['S', 's', '\u{17f}'],
            &['K', 'k', '\u{212a}'],
            &['\u{3a3}', '\u{3c3}', '\u{3c2}'],
            &['\u{39c}', '\u{3bc}', '\u{b5}'],
            &['\u{c5}', '\u{e5}', '\u{212b}'],
            &['\u{df}', '\u{1e9e}'],
            &['\u{399}', '\u{3b9}', '\u{1fbe}', '\u{345}'],
            &['\u{1c88}', '\u{a64a}', '\u{a64b}'],
            &['\u{1e60}', '\u{1e61}', '\u{1e9b}'],
            &['\u{fb05}', '\u{fb06}'],
        ];
        for class in classes {
            let folded: Vec<String> = class
                .iter()
                .map(|c| simple_case_fold(&c.to_string()))
                .collect();
            assert!(
                folded.iter().all(|value| value == &folded[0]),
                "class {class:?} folded inconsistently: {folded:?}"
            );
        }
    }

    /// A character with no case partner is left alone, and a full (multi
    /// character) lowercase expansion is not performed: `İ` (U+0130) has no
    /// simple fold and must not become `i` + U+0307.
    #[test]
    fn simple_case_fold_does_not_perform_a_full_expansion() {
        assert_eq!(simple_case_fold("\u{130}"), "\u{130}");
        assert_eq!(simple_case_fold("\u{131}"), "\u{131}");
        // German sharp S: the full mapping expands to `ss`, the simple one does
        // not, so the folded length is unchanged.
        assert_eq!(simple_case_fold("Stra\u{df}e").chars().count(), 6);
    }

    /// The patch table is sorted, which `binary_search_by_key` requires. A
    /// mis-sorted entry would silently fail to fold and split a class.
    #[test]
    fn the_patch_table_is_sorted_and_has_no_duplicates() {
        for pair in CASE_FOLDING_PATCH.windows(2) {
            assert!(
                pair[0].0 < pair[1].0,
                "the patch table is out of order at {:?} / {:?}",
                pair[0],
                pair[1]
            );
        }
        let mut broken: Vec<String> = Vec::new();
        for (source, target) in CASE_FOLDING_PATCH {
            assert_ne!(source, target, "an identity mapping must not be listed");
            // A patch entry must agree with the rest of the fold: folding the
            // target must yield the target.
            if simple_case_fold(&target.to_string()) != target.to_string() {
                broken.push(format!("{source:?} -> {target:?}"));
            }
        }
        assert!(
            broken.is_empty(),
            "targets that are not fixed points: {broken:?}"
        );
    }

    /// Gap 5 fixture test: verify every C and S entry in Unicode CaseFolding.txt
    /// against `simple_case_fold`.
    ///
    /// The test reads `../docs/CaseFolding.txt` (relative
    /// to the crate root) and asserts that for every entry with status C (common)
    /// or S (simple), the source character and its target fold to the same value
    /// under `simple_case_fold` (the representative may
    /// differ from Unicode's). If the file is absent, the test is skipped with a message.
    #[test]
    fn case_folding_txt_matches_simple_case_fold() {
        let manifest_dir = env!("CARGO_MANIFEST_DIR");
        let path = Path::new(manifest_dir)
            .join("..")
            .join("docs")
            .join("CaseFolding.txt");
        if !path.exists() {
            eprintln!("Skipping: CaseFolding.txt not found at {} (place Unicode CaseFolding.txt at repo root/docs/ to run this test)", path.display());
            return;
        }

        let content = std::fs::read_to_string(path).expect("read CaseFolding.txt");
        let mut mismatches = Vec::new();

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            // Format: <code>; <status>; <mapping>; # <name>
            let parts: Vec<&str> = line.split(';').map(|s| s.trim()).collect();
            if parts.len() < 3 {
                continue;
            }
            let status = parts[1];
            if status != "C" && status != "S" {
                continue;
            }
            let source_code = u32::from_str_radix(parts[0], 16).expect("valid hex code");
            let source_char = char::from_u32(source_code).expect("valid char");
            // Mapping may be multiple code points for full folding (F), but for C and S
            // it should be a single code point.
            let target_code = u32::from_str_radix(parts[2].split_whitespace().next().unwrap(), 16)
                .expect("valid hex code");
            let target_char = char::from_u32(target_code).expect("valid char");

            // The numbering key (TRD section 38.1.1.1 rule 4) needs the fold to be a
            // function on the equivalence classes, not Unicode's exact
            // representative: source and target must fold to the same value.
            let folded_source = simple_case_fold(&source_char.to_string());
            let folded_target = simple_case_fold(&target_char.to_string());
            if folded_source != folded_target {
                mismatches.push(format!(
                    "U+{:04X} ({:?}) status {}: folds to {:?}, but its target {:?} folds to {:?}",
                    source_code, source_char, status, folded_source, target_char, folded_target
                ));
            }
        }

        if !mismatches.is_empty() {
            panic!(
                "{} CaseFolding.txt entries mismatch simple_case_fold:\n{}",
                mismatches.len(),
                mismatches.join("\n")
            );
        }
    }

    #[test]
    fn every_range_maps_to_the_characters_it_touches() {
        // Composed, combining, multi-byte and ASCII characters together.
        let normalized = normalize("ae\u{301}\u{1F600}b\u{e9}e\u{301}c");
        let chars: Vec<(usize, usize)> = normalized
            .text
            .char_indices()
            .map(|(at, c)| (at, at + c.len_utf8()))
            .collect();
        for start in 0..=normalized.text.len() + 1 {
            for end in start..=normalized.text.len() + 1 {
                let first = chars.iter().position(|&(_, stop)| stop > start);
                let last = chars.iter().rposition(|&(begin, _)| begin < end);
                let first = first.unwrap_or(chars.len() - 1);
                let last = last.unwrap_or(first).max(first);
                assert_eq!(
                    normalized.original_range(start, end),
                    (normalized.starts[first], normalized.ends[last]),
                    "{start}..{end}"
                );
            }
        }
    }
}
