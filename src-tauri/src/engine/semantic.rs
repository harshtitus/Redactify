//! Semantic label derivation for redaction rules (PRD section 9.4).
//!
//! A rule's label is written into the document as `[REDACTED-<LABEL>-<NNNN>]`,
//! so it must say something about the *kind* of value without saying anything
//! about the value itself. This module turns a match pattern, plus the text of
//! the document it was found in, into ONE coarse category for the whole rule.
//!
//! The category is derived **once per rule, not once per occurrence**: two
//! occurrences of the same pattern must never receive different labels, or the
//! tags would differ for the same value and leak the difference.
//!
//! Four stages are tried in order, and the first confident one wins:
//!
//! 1. **WordNet supersense.** The pattern's head keyword is looked up in an
//!    embedded WordNet-derived lexicon. An entry with a single lexicographer
//!    file is confident; one that is spread across several is ambiguous and
//!    falls through.
//! 2. **Simplified Lesk.** The sentence holding the keyword's first occurrence
//!    is compared against the glosses of the ambiguous keyword, and the gloss
//!    sharing the most content words wins. A tie, or no shared word at all,
//!    falls through.
//! 3. **In-context POS vote.** Every occurrence of the keyword in the document
//!    is classified by the words around it (a determiner before it is a noun, a
//!    modal before it is an action, and so on) and the majority decides. A tie
//!    falls through.
//! 4. **Shape.** Punctuation-free shape cues — digits, capitals, endings such
//!    as `-tion` or `-ize` — decide as a last resort.
//!
//! If no stage is confident the function returns `None`, and the caller keeps
//! its own fallback.
//!
//! Everything is local and deterministic: the data is embedded at compile time
//! (`include_str!`), nothing touches the network, no document text is logged,
//! and the same input always produces the same label.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use rust_stemmers::{Algorithm, Stemmer};

/// WordNet-derived supersense lexicon: `lemma \t pos \t primary \t secondary`.
///
/// `secondary` is a comma-separated list of further lexicographer files the
/// lemma also belongs to, and is empty when the lemma has only one sense.
const SUPERSENSE_LEXICON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/engine/resources/supersense_lexicon.tsv"
));

/// WordNet-derived glosses: `lemma \t pos \t lexfile \t gloss`.
///
/// The gloss is the definition used by the Lesk stage.
const SUPERSENSE_GLOSSES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/engine/resources/supersense_glosses.tsv"
));

/// Lexicographer file names: `index \t name`, one per line.
const LEXNAMES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/engine/resources/lexnames.tsv"
));

/// The coarse labels a rule may carry. Eleven in total, so a tag stays short
/// and a suggestion can never grow without bound.
///
/// Deliberately generic. A specific label such as `TREATY-FUND-NAME` would name
/// the thing it is meant to hide, so every label here says only what KIND of
/// value was removed.
#[allow(dead_code)]
const VOCABULARY: [&str; 11] = [
    "DOC", "AMOUNT", "ORG", "PERSON", "PLACE", "TIME", "EVENT", "IDEA", "ACTION", "NOUN", "CODE",
];

/// One coarse label per lexicographer file, parallel to `lexnames.tsv`.
///
/// WordNet's 45 files are grouped into the coarse vocabulary: documents, money,
/// organisations, people, places, times, events, ideas, actions, and a generic
/// noun bucket for what is left. The comment on each row is the lexicographer
/// file name from `lexnames.tsv`, which is the thing the mapping is really
/// about -- the numbers are just its position in the table, so the two files
/// must be regenerated together.
const COARSE_BY_LEXFILE: [&str; 45] = [
    "NOUN",   // 0  adj.all
    "NOUN",   // 1  adj.pert
    "NOUN",   // 2  adv.all
    "NOUN",   // 3  noun.Tops
    "EVENT",  // 4  noun.act
    "NOUN",   // 5  noun.animal
    "NOUN",   // 6  noun.artifact
    "NOUN",   // 7  noun.attribute
    "NOUN",   // 8  noun.body
    "IDEA",   // 9  noun.cognition
    "DOC",    // 10 noun.communication
    "EVENT",  // 11 noun.event
    "IDEA",   // 12 noun.feeling
    "NOUN",   // 13 noun.food
    "ORG",    // 14 noun.group
    "PLACE",  // 15 noun.location
    "IDEA",   // 16 noun.motive
    "NOUN",   // 17 noun.object
    "PERSON", // 18 noun.person
    "EVENT",  // 19 noun.phenomenon
    "NOUN",   // 20 noun.plant
    "AMOUNT", // 21 noun.possession
    "EVENT",  // 22 noun.process
    "AMOUNT", // 23 noun.quantity
    "NOUN",   // 24 noun.relation
    "NOUN",   // 25 noun.shape
    "NOUN",   // 26 noun.state
    "NOUN",   // 27 noun.substance
    "TIME",   // 28 noun.time
    "ACTION", // 29 verb.body
    "ACTION", // 30 verb.change
    "ACTION", // 31 verb.cognition
    "ACTION", // 32 verb.communication
    "ACTION", // 33 verb.competition
    "ACTION", // 34 verb.consumption
    "ACTION", // 35 verb.contact
    "ACTION", // 36 verb.creation
    "ACTION", // 37 verb.emotion
    "ACTION", // 38 verb.motion
    "ACTION", // 39 verb.perception
    "ACTION", // 40 verb.possession
    "ACTION", // 41 verb.social
    "ACTION", // 42 verb.stative
    "ACTION", // 43 verb.weather
    "NOUN",   // 44 adj.ppl
];

/// One sense of a lemma: the primary lexicographer file, and whether the lemma
/// also belongs to others.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sense {
    pos: char,
    primary: usize,
    secondary: Vec<usize>,
}

/// A gloss: the lexicographer file it belongs to, and its definition text.
#[derive(Debug, Clone)]
struct Gloss {
    lexfile: usize,
    text: &'static str,
}

/// The coarse label for a lexicographer file, or `None` for an index the
/// embedded `lexnames.tsv` does not define.
pub fn coarse_label_for_lexfile(lexfile: usize) -> Option<&'static str> {
    if lexname(lexfile).is_none() {
        return None;
    }
    COARSE_BY_LEXFILE.get(lexfile).copied()
}

/// The name of a lexicographer file, from the embedded `lexnames.tsv`.
fn lexname(lexfile: usize) -> Option<&'static str> {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        LEXNAMES
            .lines()
            .filter_map(|line| line.split('\t').nth(1))
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect()
    });
    names.get(lexfile).copied()
}

/// The embedded lexicon, parsed once on first use.
fn lexicon() -> &'static HashMap<&'static str, Vec<Sense>> {
    static TABLE: OnceLock<HashMap<&'static str, Vec<Sense>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table: HashMap<&'static str, Vec<Sense>> = HashMap::new();
        for line in SUPERSENSE_LEXICON.lines() {
            let mut fields = line.split('\t');
            let (Some(lemma), Some(pos), Some(primary)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let (Some(pos), Ok(primary)) = (pos.chars().next(), primary.parse::<usize>()) else {
                continue;
            };
            let secondary = fields
                .next()
                .unwrap_or("")
                .split(',')
                .filter_map(|value| value.trim().parse::<usize>().ok())
                .collect();
            table.entry(lemma).or_default().push(Sense {
                pos,
                primary,
                secondary,
            });
        }
        table
    })
}

/// The embedded glosses, grouped by lemma, parsed once on first use.
fn glosses() -> &'static HashMap<&'static str, Vec<Gloss>> {
    static TABLE: OnceLock<HashMap<&'static str, Vec<Gloss>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table: HashMap<&'static str, Vec<Gloss>> = HashMap::new();
        for line in SUPERSENSE_GLOSSES.lines() {
            let mut fields = line.splitn(4, '\t');
            let (Some(lemma), Some(_pos), Some(lexfile), Some(text)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Ok(lexfile) = lexfile.parse::<usize>() else {
                continue;
            };
            table
                .entry(lemma)
                .or_default()
                .push(Gloss { lexfile, text });
        }
        table
    })
}

/// A lemma's entry for one part of speech, as `(primary lexfile, is ambiguous)`.
///
/// `is ambiguous` is true when the lemma also belongs to other lexicographer
/// files, which is what makes the supersense stage fall through to Lesk.
fn lexicon_entry(lemma: &str, pos: char) -> Option<(usize, bool)> {
    let senses = lexicon().get(lemma)?;
    let sense = senses.iter().find(|sense| sense.pos == pos)?;
    Some((sense.primary, !sense.secondary.is_empty()))
}

/// Stage 1: the WordNet supersense of a head keyword.
///
/// The noun entry is preferred to the verb entry. A single-lexfile entry is
/// confident and its coarse label is returned; an entry spread across several
/// lexicographer files is ambiguous, and an absent entry is unknown, so both
/// yield `None` for the caller to try the next stage.
fn supersense_label(keyword: &str) -> Option<String> {
    if keyword.is_empty() {
        return None;
    }
    // Stage 1a: try the keyword as provided (it is already lowercased by head_keyword).
    if let Some(result) = supersense_label_direct(keyword) {
        return Some(result);
    }
    // Stage 1b: try the keyword with a trailing 's' stripped (handles
    // plurals such as "proposals" → "proposal").
    if keyword.ends_with('s') {
        if let Some(result) = supersense_label_direct(&keyword[..keyword.len() - 1]) {
            return Some(result);
        }
    }
    // Stage 1c: try the stemmed form (as the spec requires).
    if let Some(result) = supersense_label_via_stem(keyword) {
        return Some(result);
    }
    None
}

/// Try the supersense stage using the keyword as‑provided (lowercased by
/// head_keyword). This covers the case where the lexicon contains base forms
/// such as "proposal" and the pattern is an inflected form such as "proposals".
fn supersense_label_direct(keyword: &str) -> Option<String> {
    lexicon_entry(keyword, 'n')
        .or_else(|| lexicon_entry(keyword, 'v'))
        .map(|(lexfile, ambiguous)| {
            if ambiguous {
                None
            } else {
                coarse_label_for_lexfile(lexfile).map(str::to_string)
            }
        })
        .flatten()
}

/// Try the supersense stage using the stemmed form of the keyword.
fn supersense_label_via_stem(keyword: &str) -> Option<String> {
    let stemmed = stem(keyword);
    lexicon_entry(&stemmed, 'n')
        .or_else(|| lexicon_entry(&stemmed, 'v'))
        .map(|(lexfile, ambiguous)| {
            if ambiguous {
                None
            } else {
                coarse_label_for_lexfile(lexfile).map(str::to_string)
            }
        })
        .flatten()
}

/// Stage 2: simplified Lesk over the glosses of an ambiguous keyword.
///
/// Each gloss is scored by how many content words it shares with `sentence`.
/// The best gloss's coarse label wins, but a tie between glosses of different
/// labels, or a top score of zero, is not a decision and yields `None`.
fn lesk_label(keyword: &str, sentence: &str) -> Option<String> {
    if keyword.is_empty() || sentence.is_empty() {
        return None;
    }
    let entries = glosses().get(keyword)?;
    let context = content_words(sentence);
    if context.is_empty() {
        return None;
    }

    let mut best_score = 0;
    let mut best_labels: HashSet<&'static str> = HashSet::new();
    for gloss in entries {
        let Some(label) = coarse_label_for_lexfile(gloss.lexfile) else {
            continue;
        };
        let score = content_words(gloss.text).intersection(&context).count();
        if score == 0 {
            continue;
        }
        if score > best_score {
            best_score = score;
            best_labels.clear();
            best_labels.insert(label);
        } else if score == best_score {
            best_labels.insert(label);
        }
    }

    if best_score == 0 || best_labels.len() != 1 {
        return None;
    }
    best_labels.into_iter().next().map(str::to_string)
}

/// Stage 3: majority vote over the in-context part of speech of every
/// occurrence of the keyword.
///
/// Each occurrence is classified by the word before it (and, for an
/// organisation, the word after it). Occurrences with no cue contribute
/// nothing. A tie, or no occurrence at all, yields `None`.
fn context_vote_label(keyword: &str, document: &str) -> Option<String> {
    if keyword.is_empty() || document.is_empty() {
        return None;
    }
    let tokens = words_of(document);

    let mut counts: [(&'static str, usize); 4] =
        [("NOUN", 0), ("ACTION", 0), ("TIME", 0), ("ORG", 0)];
    for (index, token) in tokens.iter().enumerate() {
        if token != keyword {
            continue;
        }
        let previous = index.checked_sub(1).map(|before| tokens[before].as_str());
        let next = tokens.get(index + 1).map(String::as_str);
        let Some(vote) = vote_for(previous, next, keyword) else {
            continue;
        };
        if let Some(slot) = counts.iter_mut().find(|(label, _)| *label == vote) {
            slot.1 += 1;
        }
    }

    let best = counts.iter().map(|(_, count)| *count).max().unwrap_or(0);
    if best == 0 {
        return None;
    }
    let mut winners = counts
        .iter()
        .filter(|(_, count)| *count == best)
        .map(|(label, _)| *label);
    let winner = winners.next()?;
    if winners.next().is_some() {
        return None;
    }
    Some(winner.to_string())
}

/// The vote one occurrence casts, or `None` when no cue applies.
fn vote_for(previous: Option<&str>, next: Option<&str>, keyword: &str) -> Option<&'static str> {
    if let Some(previous) = previous {
        if DETERMINERS.contains(&previous) {
            return Some("NOUN");
        }
        if MODALS.contains(&previous) {
            return Some("ACTION");
        }
        if is_month_or_day(previous) {
            return Some("TIME");
        }
        if PREPOSITIONS_OF_TIME.contains(&previous) && is_date_like(keyword) {
            return Some("TIME");
        }
        if HONORIFICS.contains(&previous) {
            return Some("ORG");
        }
    }
    if let Some(next) = next {
        if ORG_WORDS.contains(&next) {
            return Some("ORG");
        }
    }
    None
}

/// Stage 4: shape and ending heuristics, the last resort.
///
/// Every rule here is confident when it fires, so a hit ends the chain.
fn shape_label(keyword: &str) -> Option<String> {
    if keyword.is_empty() {
        return None;
    }

    // A digit anywhere is an identifier, not a word. This also covers the
    // all-caps-with-digits case below.
    if keyword.chars().any(|c| c.is_ascii_digit()) {
        return Some("CODE".to_string());
    }

    let letters = keyword.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let has_lower = keyword.chars().any(|c| c.is_ascii_lowercase());
    if letters >= 2 && !has_lower {
        return Some("ORG".to_string());
    }

    // A capitalised word, where a capital in mid-sentence means a proper noun.
    if keyword
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase())
        && has_lower
    {
        return Some("ORG".to_string());
    }

    let lower = keyword.to_lowercase();
    if ends_with_any(
        &lower,
        &[
            "tion", "sion", "ment", "ance", "ence", "ship", "hood", "ity", "ness",
        ],
    ) {
        return Some("NOUN".to_string());
    }
    if ends_with_any(&lower, &["ize", "ise", "ate", "ify"]) {
        return Some("ACTION".to_string());
    }
    if lower.ends_with("ly") && lower.chars().count() > 2 {
        return Some("ACTION".to_string());
    }
    if ends_with_any(&lower, &["ous", "ive", "able", "ible"]) {
        return Some("NOUN".to_string());
    }

    None
}

/// Whether `word` ends with one of `suffixes` and has something before it.
fn ends_with_any(word: &str, suffixes: &[&str]) -> bool {
    suffixes
        .iter()
        .any(|suffix| word.ends_with(suffix) && word.chars().count() > suffix.chars().count())
}

/// Derive ONE coarse semantic label for a rule, or `None` when no stage can
/// decide.
///
/// The label is derived once for the whole rule, so every occurrence of the
/// pattern is tagged the same way. The two guards at the end are what make the
/// result safe to write into a document: a label that would repeat the pattern
/// is withheld, and a label longer than a tag accepts is truncated.
pub fn derive_semantic_label(pattern: &str, document_text: &str) -> Option<String> {
    let keyword = head_keyword(pattern);

    let label = supersense_label(&keyword)
        .or_else(|| lesk_label(&keyword, &sentence_with(&keyword, document_text)))
        .or_else(|| context_vote_label(&keyword, document_text))
        .or_else(|| shape_label(&keyword))?;

    // A label is written into the document, so one that reproduces the pattern
    // prints the value it is meant to hide.
    if crate::engine::replacement::label_discloses_pattern(&label, pattern) {
        return None;
    }

    // The fixed vocabulary never reaches the tag limit, so this is a guard
    // rather than a live path.
    let label: String = label
        .chars()
        .take(crate::engine::replacement::MAX_LABEL_LEN)
        .collect();
    debug_assert!(label.chars().count() <= crate::engine::replacement::MAX_LABEL_LEN);
    Some(label)
}

/// The head keyword of a pattern: lowercased, the last alphabetic token.
///
/// A pattern with no alphabetic token at all, such as `\d{4}`, keeps its
/// lowercased text so the shape stage can still recognise a digit.
fn head_keyword(pattern: &str) -> String {
    let lowered = pattern.to_lowercase();
    lowered
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|token| !token.is_empty())
        .next_back()
        .map(|s| s.to_string())
        .unwrap_or_else(|| lowered.trim().to_string())
}

/// The English stem of a word, so `proposals` and `proposal` share an entry.
fn stem(word: &str) -> String {
    static STEMMER: OnceLock<Stemmer> = OnceLock::new();
    let stemmer = STEMMER.get_or_init(|| Stemmer::create(Algorithm::English));
    stemmer.stem(word).to_string()
}

/// The sentence holding the keyword's first occurrence, capped at 40 words.
fn sentence_with(keyword: &str, document: &str) -> String {
    if keyword.is_empty() || document.is_empty() {
        return String::new();
    }
    let lowered = document.to_lowercase();
    let Some(start) = find_whole_word(&lowered, keyword) else {
        return String::new();
    };

    let bytes = lowered.as_bytes();
    let mut begin = 0;
    for index in (0..start).rev() {
        if matches!(bytes[index], b'.' | b'!' | b'?' | b'\n' | b'\r') {
            begin = index + 1;
            break;
        }
    }
    let mut end = lowered.len();
    for index in start..lowered.len() {
        if matches!(bytes[index], b'.' | b'!' | b'?' | b'\n' | b'\r') {
            end = index;
            break;
        }
    }

    word_window(lowered[begin..end].trim(), keyword, 40)
}

/// A window of at most `limit` words, centred on `keyword`.
fn word_window(sentence: &str, keyword: &str, limit: usize) -> String {
    let words: Vec<&str> = sentence.split_whitespace().collect();
    if words.len() <= limit {
        return words.join(" ");
    }
    let centre = words
        .iter()
        .position(|word| {
            word.trim_matches(|c: char| !c.is_alphanumeric())
                .eq_ignore_ascii_case(keyword)
        })
        .unwrap_or(0);
    let half = limit / 2;
    let start = centre.saturating_sub(half).min(words.len() - limit);
    words[start..start + limit].join(" ")
}

/// The byte offset of the first whole-word occurrence of `needle` in
/// `haystack`, or `None`. Both must already be lowercased.
fn find_whole_word(haystack: &str, needle: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(offset) = haystack[from..].find(needle) {
        let start = from + offset;
        let end = start + needle.len();
        let before = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            return Some(start);
        }
        from = start + needle.chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// The lowercased word tokens of a text, for the context vote.
fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The content words of a text: lowercased, longer than three characters, and
/// not a stopword.
fn content_words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| word.chars().count() > 3)
        .map(str::to_lowercase)
        .filter(|word| !is_stopword(word))
        .collect()
}

/// Words carrying no topical meaning, so they must not score a gloss.
fn is_stopword(word: &str) -> bool {
    matches!(
        word,
        "that"
            | "this"
            | "these"
            | "those"
            | "there"
            | "then"
            | "than"
            | "they"
            | "them"
            | "their"
            | "with"
            | "from"
            | "when"
            | "were"
            | "have"
            | "has"
            | "had"
            | "will"
            | "would"
            | "should"
            | "could"
            | "might"
            | "must"
            | "shall"
            | "been"
            | "being"
            | "about"
            | "above"
            | "after"
            | "again"
            | "against"
            | "because"
            | "before"
            | "below"
            | "between"
            | "during"
            | "under"
            | "until"
            | "upon"
            | "within"
            | "without"
            | "into"
            | "onto"
            | "over"
            | "such"
            | "some"
            | "only"
            | "also"
            | "more"
            | "most"
            | "very"
            | "each"
            | "other"
            | "which"
            | "while"
            | "where"
            | "what"
            | "your"
            | "yours"
            | "ours"
    )
}

/// Whether a word is a month or day name.
fn is_month_or_day(word: &str) -> bool {
    MONTHS_AND_DAYS.contains(&word)
}

/// Whether a token looks like a date rather than a word.
fn is_date_like(token: &str) -> bool {
    token.chars().any(|c| c.is_ascii_digit()) || is_month_or_day(token)
}

/// Determiners that put a following word in a noun slot.
const DETERMINERS: [&str; 12] = [
    "the", "a", "an", "this", "that", "these", "those", "his", "her", "its", "our", "their",
];

/// Modals that put a following word in a verb slot.
const MODALS: [&str; 10] = [
    "to", "will", "would", "can", "could", "may", "might", "must", "shall", "should",
];

/// Prepositions that introduce a time phrase.
const PREPOSITIONS_OF_TIME: [&str; 3] = ["on", "in", "at"];

/// Titles that introduce a person's name, and so an organisation's name.
const HONORIFICS: [&str; 5] = ["mr", "mrs", "ms", "dr", "prof"];

/// Words that mark the token before them as part of an organisation name.
const ORG_WORDS: [&str; 8] = [
    "inc",
    "ltd",
    "llc",
    "corp",
    "company",
    "university",
    "ministry",
    "department",
];

/// Month and day names, so `on Tuesday` and `in March` read as time.
const MONTHS_AND_DAYS: [&str; 31] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "jan",
    "feb",
    "mar",
    "apr",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The coarse vocabulary a derived label must belong to.
    fn in_vocabulary(label: &str) -> bool {
        VOCABULARY.contains(&label)
    }

    #[test]
    fn the_vocabulary_holds_eleven_labels() {
        assert_eq!(VOCABULARY.len(), 11);
        assert_eq!(VOCABULARY.iter().collect::<HashSet<_>>().len(), 11);
    }

    #[test]
    fn every_coarse_label_fits_within_the_tag_limit() {
        // The fixed vocabulary never reaches the limit, which is what makes the
        // truncation in `derive_semantic_label` a guard rather than a live path.
        for label in VOCABULARY {
            assert!(
                label.chars().count() <= crate::engine::replacement::MAX_LABEL_LEN,
                "{label} is longer than a tag accepts"
            );
        }
    }

    #[test]
    fn the_supersense_stage_accepts_an_unambiguous_entry() {
        // `proposal` is noun.communication and belongs to no other file.
        assert_eq!(supersense_label("proposal"), Some("DOC".to_string()));
        assert_eq!(supersense_label("code"), Some("DOC".to_string()));
    }

    #[test]
    fn the_supersense_stage_falls_through_for_an_ambiguous_entry() {
        // Each of these belongs to a second lexicographer file, so the stage
        // cannot decide and must hand over to Lesk.
        assert_eq!(supersense_label("total"), None);
        assert_eq!(supersense_label("guideline"), None);
        assert_eq!(supersense_label("contract"), None);
        assert_eq!(supersense_label("payment"), None);
    }

    #[test]
    fn the_supersense_stage_reports_the_lexicon_entries_it_reads() {
        // The placeholder words, checked against the generated TSV directly:
        // `guideline` has a secondary lexfile (9), so it is ambiguous.
        assert_eq!(lexicon_entry("proposal", 'n'), Some((10, false)));
        assert_eq!(lexicon_entry("total", 'n'), Some((6, true)));
        assert_eq!(lexicon_entry("guideline", 'n'), Some((10, true)));
        assert_eq!(lexicon_entry("contract", 'n'), Some((10, true)));
        assert_eq!(lexicon_entry("payment", 'n'), Some((21, true)));

        // The head keyword is the lowercased last alphabetic token, without stemming.
    }

    #[test]
    fn a_supersense_label_is_always_in_the_vocabulary() {
        for word in [
            "proposal",
            "total",
            "guideline",
            "contract",
            "payment",
            "code",
            "person",
            "time",
            "redact",
        ] {
            if let Some(label) = supersense_label(word) {
                assert!(in_vocabulary(&label), "{word} gave {label}");
            }
        }
    }

    #[test]
    fn the_lesk_stage_picks_the_gloss_that_shares_content_words() {
        // `total` is ambiguous: noun.artifact ("the whole amount") against
        // noun.cognition ("a quantity obtained by the addition ..."). The
        // sentence shares `amount`, so noun.artifact wins, and noun.artifact is
        // not one of the files with a label of its own, so it reads NOUN.
        assert_eq!(
            lesk_label("total", "The total amount was wrong."),
            Some("NOUN".to_string())
        );

        // `payment` is ambiguous: noun.act ("the act of paying money") against
        // noun.possession ("a sum of money paid ..."). Three shared words
        // against one, so noun.act wins, and noun.act reads EVENT.
        assert_eq!(
            lesk_label("payment", "the act of paying money"),
            Some("EVENT".to_string())
        );
    }

    #[test]
    fn the_lesk_stage_falls_through_when_no_gloss_scores() {
        assert_eq!(lesk_label("contract", "Zzzz qqqq"), None);
    }

    #[test]
    fn the_lesk_stage_falls_through_on_a_tie() {
        // noun.artifact scores `amount`, noun.cognition and verb.stative score
        // `quantity`, so three different labels tie at one and nothing decides.
        assert_eq!(lesk_label("total", "amount quantity"), None);
    }

    #[test]
    fn the_context_vote_reads_a_determiner_as_a_noun() {
        assert_eq!(
            context_vote_label("contract", "the contract was signed"),
            Some("NOUN".to_string())
        );
    }

    #[test]
    fn the_context_vote_reads_a_modal_as_an_action() {
        assert_eq!(
            context_vote_label("sign", "they will sign the contract"),
            Some("ACTION".to_string())
        );
    }

    #[test]
    fn the_context_vote_reads_a_company_word_as_an_organisation() {
        assert_eq!(
            context_vote_label("acme", "Acme Inc"),
            Some("ORG".to_string())
        );
    }

    #[test]
    fn the_context_vote_falls_through_without_an_occurrence() {
        assert_eq!(context_vote_label("contract", "nothing here at all"), None);
    }

    #[test]
    fn the_context_vote_falls_through_on_a_tie() {
        // One determiner vote and one modal vote, so no majority exists.
        assert_eq!(context_vote_label("sign", "the sign will sign"), None);
    }

    #[test]
    fn the_shape_stage_reads_digits_as_code() {
        assert_eq!(shape_label("abc123"), Some("CODE".to_string()));
        assert_eq!(shape_label("1234"), Some("CODE".to_string()));
        assert_eq!(shape_label("A1B2"), Some("CODE".to_string()));
    }

    #[test]
    fn the_shape_stage_reads_capitals_as_organisations() {
        assert_eq!(shape_label("INC"), Some("ORG".to_string()));
        assert_eq!(shape_label("Inc"), Some("ORG".to_string()));
    }

    #[test]
    fn the_shape_stage_reads_endings() {
        assert_eq!(shape_label("information"), Some("NOUN".to_string()));
        assert_eq!(shape_label("agreement"), Some("NOUN".to_string()));
        assert_eq!(shape_label("organize"), Some("ACTION".to_string()));
        assert_eq!(shape_label("quickly"), Some("ACTION".to_string()));
        assert_eq!(shape_label("dangerous"), Some("NOUN".to_string()));
    }

    #[test]
    fn the_shape_stage_declines_a_plain_unknown_word() {
        assert_eq!(shape_label("xqzkv"), None);
    }

    #[test]
    fn derive_semantic_label_returns_a_vocabulary_label_for_a_placeholder_word() {
        let label = derive_semantic_label("proposals", "The proposals were reviewed.");
        assert_eq!(label, Some("DOC".to_string()));
        assert!(in_vocabulary(label.as_deref().unwrap()));
    }

    #[test]
    fn derive_semantic_label_withholds_a_label_that_discloses_the_pattern() {
        // The shape stage reads the `-tion` ending as NOUN, and the pattern
        // contains that word, so writing the label would print part of the
        // value it hides. The guard must withhold it.
        assert!(crate::engine::replacement::label_discloses_pattern(
            "NOUN", "nountion"
        ));
        assert_eq!(derive_semantic_label("nountion", ""), None);

        // The same ending on a pattern that does not contain the label is kept.
        assert_eq!(
            derive_semantic_label("information", ""),
            Some("NOUN".to_string())
        );
    }

    #[test]
    fn derive_semantic_label_never_returns_a_label_matching_the_pattern() {
        assert_ne!(
            derive_semantic_label("doc", "The doc was signed."),
            Some("DOC".to_string())
        );
        assert_eq!(
            derive_semantic_label("doc", "The doc was signed."),
            Some("NOUN".to_string())
        );
    }

    #[test]
    fn derive_semantic_label_returns_none_for_an_unknown_word() {
        assert_eq!(derive_semantic_label("xqzkv", ""), None);
    }

    #[test]
    fn derive_semantic_label_is_deterministic() {
        let first = derive_semantic_label("proposals", "The proposals were reviewed.");
        let second = derive_semantic_label("proposals", "The proposals were reviewed.");
        assert_eq!(first, second);
    }

    #[test]
    fn coarse_label_for_lexfile_covers_every_lexname() {
        assert_eq!(lexname(10), Some("noun.communication"));
        assert_eq!(lexname(18), Some("noun.person"));
        assert_eq!(lexname(44), Some("adj.ppl"));
        assert_eq!(lexname(45), None);
        assert_eq!(COARSE_BY_LEXFILE.len(), 45);
        for lexfile in 0..45 {
            assert!(
                coarse_label_for_lexfile(lexfile).is_some(),
                "lexfile {lexfile} has no coarse label"
            );
        }
        assert_eq!(coarse_label_for_lexfile(45), None);
    }

    #[test]
    fn coarse_label_for_lexfile_maps_known_files() {
        assert_eq!(coarse_label_for_lexfile(10), Some("DOC"));
        assert_eq!(coarse_label_for_lexfile(14), Some("ORG"));
        assert_eq!(coarse_label_for_lexfile(18), Some("PERSON"));
        assert_eq!(coarse_label_for_lexfile(21), Some("AMOUNT"));
        assert_eq!(coarse_label_for_lexfile(28), Some("TIME"));
    }

    #[test]
    fn every_coarse_label_is_in_the_vocabulary() {
        for label in COARSE_BY_LEXFILE {
            assert!(in_vocabulary(label), "{label} is outside the vocabulary");
        }
    }
}
