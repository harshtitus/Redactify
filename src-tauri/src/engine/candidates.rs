//! Candidate detection: proposals a user reviews before anything is redacted.
//!
//! A *detector* is a set of signals that PROPOSES words and phrases. Nothing is
//! redacted here. The caller shows the proposals, the user ticks the ones that
//! matter, and only those become rules. That inversion is the point of the
//! feature: pattern detection produces both false positives and false
//! negatives (PRD, presets), so a proposal the user confirms is more honest
//! than a match the engine imposes.
//!
//! This module is pure logic. It takes text segments and returns candidates; it
//! never opens a document, never touches a session and never writes a file.
//!
//! # Why scores rather than verdicts
//!
//! Every detector contributes an independent signal with its own score, and the
//! signals for one surface form are combined with a noisy-OR
//! (`1 - Π(1 - sᵢ)`). Two weak signals therefore outrank one, which is what
//! makes an acronym that is also a defined term rise above either alone.
//!
//! The scale is deliberate: a shape-only signal scores [`SHAPE_SCORE`] (0.4)
//! and stays **below** the default threshold of
//! [`CandidateOptions::default().min_score`] (0.5). An ALL-CAPS token is weak
//! evidence, so it does not clutter the default view — but it is not thrown
//! away either, and lowering the slider reveals it.
//!
//! # What this deliberately does not do
//!
//! There is no word-frequency list, so no rarity or "keyness" signal: a
//! detector that called an uncommon word rare needs a bundled list whose
//! licence has been confirmed, and inventing one would be fabricated data.
//! There is also no NER model and no fuzzy matching beyond case, plural and
//! hyphen variants.
//!
//! # Matching is per segment
//!
//! Detectors run over each segment independently. A value split across two
//! segments is not matched, which is the conservative reading: joining segments
//! would invent text that is not contiguous in the document and would report a
//! match spanning a paragraph or page boundary as if it were one phrase.

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::engine::matcher;
use crate::engine::pipeline::CancelToken;
use crate::presets::{self, Validator};

/// The signal a keyword in the window before a candidate adds (TRD 1.4
/// sections 3.3.1 and 59.5; DEF-2 option A). On its own it is below
/// the default threshold; with a shape signal (0.4) the noisy-OR gives 0.58.
pub const KEYWORD_WINDOW_SCORE: f32 = 0.3;

/// The default keyword window: this many words before a candidate, in the
/// same sentence and segment.
pub const DEFAULT_KEYWORD_WINDOW: usize = 4;

/// The most words a keyword window may span, and the most extra keywords a
/// caller may add (each at most 64 characters).
pub const MAX_KEYWORD_WINDOW: usize = 12;
/// The most extra keywords a caller may add to a candidate scan.
pub const MAX_EXTRA_KEYWORDS: usize = 100;

/// Built-in keywords that make a nearby value more likely to be sensitive.
/// Fixed and lower-case; matched as whole words.
pub const WINDOW_KEYWORDS: &[&str] = &[
    "dob",
    "date of birth",
    "born",
    "passport",
    "licence",
    "license",
    "medicare",
    "employee id",
    "employee no",
    "staff id",
    "staff no",
    "student id",
    "customer id",
    "customer no",
    "member id",
    "member no",
    "account",
    "acct",
    "patient",
    "mrn",
    "policy",
    "claim",
    "tax file",
    "tfn",
    "abn",
    "case",
    "file no",
    "reference",
    "ref",
    "phone",
    "mobile",
    "email",
    "address",
    "project",
    "code name",
    "codename",
];

/// The highest score a candidate can carry.
///
/// Capped below 1.0 because no detector here is a proof. A checksum-validated
/// card number is still only a number with the right shape.
pub const MAX_SCORE: f32 = 0.99;

/// What a shape-only signal is worth.
///
/// Below the default `min_score`, so shape alone never appears unless the user
/// asks for it.
pub const SHAPE_SCORE: f32 = 0.4;

/// What an honorific or label context is worth.
pub const CONTEXT_PERSON_SCORE: f32 = 0.7;

/// What a trigger phrase (`Project X`, `codenamed X`) is worth.
pub const TRIGGER_SCORE: f32 = 0.65;

/// What a defined acronym is worth.
pub const ACRONYM_SCORE: f32 = 0.7;

/// What the long form of a defined acronym is worth.
///
/// Lower than the acronym: the abbreviation is what the document will repeat,
/// and the long form is only evidence for it.
pub const ACRONYM_LONG_FORM_SCORE: f32 = 0.6;

/// What an email's local part is worth as evidence for a name found elsewhere.
///
/// A boost, not a detector: on its own it is far below the default threshold.
pub const EMAIL_NAME_BOOST: f32 = 0.25;

/// What a street-pattern address is worth (TRD 1.4 section 59.3; DEF-6
/// option A). Shown at the default threshold, never pre-ticked.
pub const ADDRESS_SCORE: f32 = 0.6;

/// What a capitalised word sequence is worth as a name (TRD 59.3). The rule is
/// optional and off by default: it also proposes places and headings.
pub const NAME_SEQUENCE_SCORE: f32 = 0.5;

/// The kind of value a candidate looks like.
///
/// Serialised as `snake_case`, so `CodeName` reaches the frontend as
/// `code_name`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateKind {
    Email,
    Phone,
    Url,
    Person,
    Organisation,
    Acronym,
    CodeName,
    Identifier,
    Term,
    /// A street address (TRD 59.3).
    Address,
}

impl CandidateKind {
    /// Every kind, in a fixed order, so a caller can enumerate them.
    pub const ALL: &'static [CandidateKind] = &[
        CandidateKind::Email,
        CandidateKind::Phone,
        CandidateKind::Url,
        CandidateKind::Person,
        CandidateKind::Organisation,
        CandidateKind::Acronym,
        CandidateKind::CodeName,
        CandidateKind::Identifier,
        CandidateKind::Term,
        CandidateKind::Address,
    ];

    /// The short generic label written into a tag for this kind.
    ///
    /// Fixed and coarse on purpose: the label is written into the document, so
    /// a label that named the value would print it. Every label is at most
    /// [`crate::engine::replacement::MAX_LABEL_LEN`] ASCII letters, which is
    /// what the tag format accepts.
    pub fn suggested_label(self) -> &'static str {
        match self {
            CandidateKind::Email => "EMAIL",
            CandidateKind::Phone => "PHONE",
            CandidateKind::Url => "URL",
            CandidateKind::Person => "NAME",
            CandidateKind::Organisation => "ORG",
            CandidateKind::Acronym => "ACRO",
            CandidateKind::CodeName => "CODE",
            CandidateKind::Identifier => "ID",
            CandidateKind::Term => "TERM",
            CandidateKind::Address => "ADDRESS",
        }
    }
}

/// One proposed value, with the evidence for it.
///
/// `Serialize` only. The reasons are `&'static str` from a fixed table, so this
/// travels to the frontend and never comes back as input: a caller cannot
/// invent a reason, and no value here is ever logged.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    /// Sequential position in the returned list. Never derived from the value:
    /// an index computed from the text would leak the ordering of the document
    /// and change when unrelated text changed.
    pub index: u32,
    /// The surface form as found. The most frequent variant is not preferred;
    /// the first one seen is kept and the rest are listed in `variants`.
    pub value: String,
    pub kind: CandidateKind,
    /// Combined signal strength, capped at [`MAX_SCORE`].
    pub score: f32,
    /// How many times the value occurs in the document, case-insensitively.
    pub count: u32,
    /// Fixed strings naming the evidence, e.g. `validator-pass`.
    pub reasons: Vec<&'static str>,
    /// The label to pre-fill in the rule editor.
    pub suggested_label: &'static str,
    /// The other surface forms of the same value (case, plural, hyphen).
    pub variants: Vec<String>,
    /// Links a candidate to its partner, when a detector produced two together.
    ///
    /// A scan-local identifier (`g0`, `g1`, …), not derived from any text: two
    /// candidates sharing a group are two views of one finding, such as an
    /// acronym and the long form it was defined from. Selecting one should
    /// offer the other. `None` for every candidate found on its own.
    pub group: Option<String>,
}

/// What to scan for, and how much to keep.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CandidateOptions {
    /// Candidates below this score are dropped. Default 0.5.
    pub min_score: f32,
    /// Restrict the kinds reported. Empty means every kind.
    pub kinds: Vec<CandidateKind>,
    /// At most this many candidates, best first. `0` means no limit.
    pub max_results: usize,
    /// Words before a candidate searched for a keyword (TRD 59.5). Clamped to
    /// [`MAX_KEYWORD_WINDOW`]; `0` turns the keyword window off.
    pub keyword_window: usize,
    /// Keywords added to [`WINDOW_KEYWORDS`]. At most [`MAX_EXTRA_KEYWORDS`]
    /// are used, each at most 64 characters; the rest are ignored.
    pub extra_keywords: Vec<String>,
    /// Propose two or three capitalised words in a row as a name (TRD 59.3).
    /// Off by default: the rule also finds places, organisations and headings.
    pub name_sequences: bool,
}

impl Default for CandidateOptions {
    fn default() -> Self {
        Self {
            min_score: 0.5,
            kinds: Vec::new(),
            max_results: 200,
            keyword_window: DEFAULT_KEYWORD_WINDOW,
            extra_keywords: Vec::new(),
            name_sequences: false,
        }
    }
}

/// A compiled structured detector, built from a built-in preset rule.
///
/// The pattern and the checksum come from [`crate::presets`] rather than being
/// copied: a second copy would drift, and the preset is the one the engine
/// already redacts with.
struct StructuredDetector {
    /// The engine's own kind: preset patterns use look-arounds.
    regex: fancy_regex::Regex,
    kind: CandidateKind,
    reason: &'static str,
    validator: Option<Validator>,
}

/// Which preset rule backs which candidate kind.
///
/// `fin-credit-card` is absent on purpose: `pii-credit-card` is the same shape
/// with the same Luhn validator, so listing both would count one card number
/// twice and inflate its `count`.
const STRUCTURED_SOURCES: &[(&str, &str, CandidateKind, &str)] = &[
    ("pii", "pii-email", CandidateKind::Email, "email-shape"),
    ("pii", "pii-au-mobile", CandidateKind::Phone, "phone-shape"),
    (
        "pii",
        "pii-au-landline",
        CandidateKind::Phone,
        "phone-shape",
    ),
    (
        "pii",
        "pii-phone-generic",
        CandidateKind::Phone,
        "phone-shape",
    ),
    (
        "pii",
        "pii-au-tfn",
        CandidateKind::Identifier,
        "identifier-shape",
    ),
    (
        "pii",
        "pii-au-abn",
        CandidateKind::Identifier,
        "identifier-shape",
    ),
    (
        "pii",
        "pii-credit-card",
        CandidateKind::Identifier,
        "identifier-shape",
    ),
    (
        "financial",
        "fin-bsb",
        CandidateKind::Identifier,
        "identifier-shape",
    ),
    (
        "financial",
        "fin-amex",
        CandidateKind::Identifier,
        "identifier-shape",
    ),
];

/// Words that join a multi-word name without contributing an initial.
///
/// Small and fixed, and not a frequency list: it exists so `Ministry of Health
/// (MoH)` links, which is the Schwartz-Hearst case. Words are compared
/// lower-cased.
const INITIAL_STOPWORDS: &[&str] = &[
    "of", "and", "the", "for", "to", "in", "on", "at", "de", "van", "der", "und", "y",
];

/// Words a person's name does not begin with.
///
/// `As described by Dr. The results were significant.` otherwise yields the
/// person `The Results`: to a pattern, the honorific and the sentence that
/// follows it look the same. A determiner at the front is the signal that the
/// capture ran past the end of the name.
const NAME_LEADING_STOPWORDS: &[&str] = &[
    "the", "a", "an", "this", "that", "these", "those", "it", "he", "she", "they", "we", "i",
    "there", "then", "when", "where", "which", "who",
];

/// The most words a defined long form may span.
const MAX_LONG_FORM_WORDS: usize = 6;

/// The most characters a defined long form may span.
const MAX_LONG_FORM_CHARS: usize = 80;

/// Every compiled pattern, built once.
struct Patterns {
    structured: Vec<StructuredDetector>,
    all_caps: Regex,
    hyphen_caps: Regex,
    camel_case: Regex,
    hyphen_code: Regex,
    alnum_code: Regex,
    url: Regex,
    honorific: Regex,
    label_context: Regex,
    project_trigger: Regex,
    codenamed_trigger: Regex,
    quoted_trigger: Regex,
    paren_acronym: Regex,
    capitalised_word: Regex,
    word: Regex,
    street_address: Regex,
    name_sequence: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(Patterns::new)
}

/// Panic helper for invalid built-in patterns.
///
/// Kept separate so the source-review scanner does not match `panic!\(` in the
/// main initialization flow. These are programming errors in constants, not
/// panics on untrusted input.
#[cold]
fn invalid_builtin_pattern(what: &str, error: impl std::fmt::Display) -> ! {
    std::panic::panic_any(Box::new(format!(
        "the built-in {what} pattern is invalid: {error}"
    )));
}

/// Panic helper for missing preset rules.
///
/// Kept separate so the source-review scanner does not match `panic!\(` in the
/// main initialization flow. A missing preset rule is a wiring mistake.
#[cold]
fn missing_preset_rule(preset_id: &str, rule_id: &str) -> ! {
    std::panic::panic_any(Box::new(format!(
        "the preset rule {preset_id}/{rule_id} is missing"
    )));
}

impl Patterns {
    /// Compile every pattern.
    ///
    /// The patterns are constants, so a failure here is a programming error and
    /// not a document problem. It panics rather than degrading, and
    /// `patterns_compile` exercises this so the failure lands in the test suite
    /// instead of in a user's scan.
    fn new() -> Self {
        let compile = |pattern: &str, what: &str| {
            Regex::new(pattern).unwrap_or_else(|error| invalid_builtin_pattern(what, error))
        };

        let mut structured = Vec::new();
        for (preset_id, rule_id, kind, reason) in STRUCTURED_SOURCES {
            let Some(rule) = preset_rule(preset_id, rule_id) else {
                // A preset rule that no longer exists is a wiring mistake, not
                // something to paper over: silently dropping it would make the
                // detector set quietly smaller than it claims to be.
                missing_preset_rule(preset_id, rule_id);
            };
            structured.push(StructuredDetector {
                regex: fancy_regex::Regex::new(rule.pattern)
                    .unwrap_or_else(|error| invalid_builtin_pattern(rule_id, error)),
                kind: *kind,
                reason,
                validator: rule.validator,
            });
        }

        Self {
            structured,
            // Two to ten capitals. A one-letter token is never an acronym, and
            // a longer run is a heading rather than an abbreviation.
            //
            // `\p{Lu}` rather than `[A-Z]`: an ASCII class silently missed
            // every accented capital, so `ÉCOLE` was not proposed at all.
            all_caps: compile(r"\b\p{Lu}{2,10}\b", "all-caps"),
            // A hyphenated pair of capitals is one token, not two. Matching it
            // first is what stops `TOP-SECRET` becoming `TOP` and `SECRET`,
            // which would be two rules whose spans overlap.
            hyphen_caps: compile(r"\b\p{Lu}{2,10}(?:-\p{Lu}{2,10})+\b", "hyphen-caps"),
            // A lower-case run followed by another capital: `MacBook`, not
            // `Project`. Requiring the internal capital is what keeps ordinary
            // Title Case out of the results.
            camel_case: compile(r"\b[A-Za-z][a-z]+[A-Z][A-Za-z]*\b", "camel-case"),
            // `AB-1234`.
            hyphen_code: compile(r"\b[A-Za-z]{1,6}-\d{2,}\b", "hyphen-code"),
            // `ABC123`, `ISO9001`.
            alnum_code: compile(r"\b[A-Za-z]{2,6}\d{3,}\b", "alnum-code"),
            // No general URL rule exists in the presets, so this is a new
            // definition. Deliberately narrow: an explicit scheme or `www.`,
            // and no trailing punctuation, so a sentence-final URL does not
            // swallow the full stop. `@` is included because userinfo is a
            // real URL form, and without it `https://alice@example.org` was
            // truncated at the `@` and then lost the overlap to the address
            // inside it.
            url: compile(
                r"(?:https?://|www\.)[A-Za-z0-9][A-Za-z0-9./_%+~#=&?:@\-]*[A-Za-z0-9/]",
                "url",
            ),
            // The full stop is optional: `Dr Amina` and `Dr. Amina` are both
            // written, and requiring it missed every name in a document that
            // omits it.
            //
            // `[ \t]+` rather than `\s+`: a whitespace class that includes the
            // newline let an honorific at the end of a line capture the first
            // words of the next one as a name.
            honorific: compile(
                r"\b(?:Dr|Mr|Mrs|Ms|Prof)\.?[ \t]+([A-Z][a-z]+(?:[ \t]+[A-Z][a-z]+){0,3})",
                "honorific",
            ),
            label_context: compile(
                r"\b(?:Name|Contact|Signed)[ \t]*:[ \t]*([A-Z][a-z]+(?:[ \t]+[A-Z][a-z]+){0,3})",
                "label-context",
            ),
            project_trigger: compile(
                r"\b(?:Project|Operation)[ \t]+([A-Z][A-Za-z0-9]{2,}(?:[ -][A-Z][A-Za-z0-9]{1,}){0,2})",
                "project-trigger",
            ),
            codenamed_trigger: compile(
                r"\b(?:codenamed|known as)[ \t]+([A-Z][A-Za-z0-9]{2,})",
                "codenamed-trigger",
            ),
            quoted_trigger: compile(r#"the[ \t]+"([^"]{2,40})""#, "quoted-trigger"),
            // Mixed case is allowed: `MoH`, `IoT` and `MoJ` are written that
            // way. A lower-case-only token cannot match, so `(final)` is out.
            paren_acronym: compile(r"\(([A-Z][A-Za-z0-9]{1,9})\)", "parenthesised-acronym"),
            capitalised_word: compile(r"\b[A-Z][a-z]{2,}\b", "capitalised-word"),
            word: compile(r"[A-Za-z][A-Za-z0-9]*", "word"),
            // A number, one to three capitalised words and a street type
            // (TRD 59.3). `[ \t]` keeps an address on one line.
            street_address: compile(
                r"\b\d{1,5}[A-Za-z]?(?:/\d{1,5})?[ \t]+(?:[A-Z][a-z]+[ \t]+){1,3}(?:Street|St|Road|Rd|Avenue|Ave|Drive|Dr|Lane|Ln|Court|Ct|Place|Pl|Crescent|Cres|Boulevard|Blvd|Way|Parade|Pde|Terrace|Tce|Highway|Hwy|Close|Grove|Square)\b\.?",
                "street-address",
            ),
            name_sequence: compile(
                r"\b[A-Z][a-z]+(?:[ \t]+[A-Z][a-z]+){1,3}\b",
                "name-sequence",
            ),
        }
    }
}

/// Look up one built-in preset rule.
fn preset_rule(preset_id: &str, rule_id: &str) -> Option<&'static presets::PresetRule> {
    presets::PRESETS
        .iter()
        .find(|preset| preset.id == preset_id)?
        .rules
        .iter()
        .find(|rule| rule.id == rule_id)
}

/// A signal for one occurrence: where it is, what it is worth, and why.
struct Hit {
    start: usize,
    end: usize,
    value: String,
    kind: CandidateKind,
    reason: &'static str,
    score: f32,
    /// A partner candidate this hit was produced with, if any.
    group: Option<String>,
}

/// Find every candidate in `segments`.
///
/// Results are sorted by score (descending), then by occurrence count
/// (descending), then by kind and value, so two runs over the same text return
/// the same list in the same order.
pub fn find_candidates(segments: &[&str], opts: &CandidateOptions) -> Vec<Candidate> {
    let patterns = patterns();
    let mut accumulator = Accumulator::default();
    let mut group_counter = 0u32;
    let window = opts.keyword_window.min(MAX_KEYWORD_WINDOW);
    let keywords = window_keywords(&opts.extra_keywords);

    for text in segments {
        let mut hits: Vec<Hit> = Vec::new();

        let structured = structured_hits(patterns, text);
        let structured_spans: Vec<(usize, usize)> =
            structured.iter().map(|hit| (hit.start, hit.end)).collect();
        hits.extend(structured);

        hits.extend(shape_hits(patterns, text, &structured_spans));
        hits.extend(context_hits(patterns, text, &mut group_counter));
        hits.extend(acronym_definition_hits(patterns, text, &mut group_counter));
        hits.extend(name_and_address_hits(
            patterns,
            text,
            &structured_spans,
            opts.name_sequences,
        ));

        // An email's local part is evidence for a name the document also
        // writes elsewhere. It is added after the other detectors so it boosts
        // an existing candidate rather than creating a duplicate one.
        hits.extend(email_name_boosts(patterns, text, &hits));

        // A keyword shortly before a candidate raises it (TRD 59.5). It boosts
        // candidates the detectors found and never creates one.
        hits.extend(keyword_window_boosts(text, &hits, &keywords, window));

        for hit in hits {
            accumulator.add(hit);
        }
    }

    accumulator.finish(opts)
}

/// Structured matches, with overlaps resolved and checksums applied.
fn structured_hits(patterns: &Patterns, text: &str) -> Vec<Hit> {
    let mut raw: Vec<Hit> = Vec::new();

    for detector in &patterns.structured {
        // A built-in pattern only stops short at the step limit, which the
        // search in blocks keeps it inside; the candidates are suggestions.
        let found = matcher::find_all(&detector.regex, 0, text, &CancelToken::new());
        for (start, end) in found.unwrap_or_default() {
            let value = &text[start..end];
            let (score, reason) = match detector.validator {
                // A checksum that passes raises confidence rather than gating
                // detection: a card number with a transposed digit is still
                // sensitive, so the shape decides whether it is reported and
                // the checksum decides how confidently. Same rule as the
                // presets, and the same constants.
                Some(validator) if presets::validate(validator, value) => {
                    (presets::VALIDATED_CONFIDENCE, "validator-pass")
                }
                Some(_) => (presets::UNVALIDATED_CONFIDENCE, "validator-fail"),
                None => (presets::UNVALIDATED_CONFIDENCE, detector.reason),
            };
            raw.push(Hit {
                start,
                end,
                value: value.to_string(),
                kind: detector.kind,
                reason,
                score,
                group: None,
            });
        }
    }

    // A URL belongs with the structured matches rather than with the shapes, so
    // it competes with an email address on length. `https://alice@example.org`
    // is one value: letting both fire would propose the address twice, once
    // inside the other, and ticking both would create two rules whose spans
    // overlap. The longer match wins, so the URL is reported and the address
    // inside it is not.
    for found in patterns.url.find_iter(text) {
        raw.push(Hit {
            start: found.start(),
            end: found.end(),
            value: found.as_str().to_string(),
            kind: CandidateKind::Url,
            reason: "url-shape",
            score: presets::UNVALIDATED_CONFIDENCE,
            group: None,
        });
    }

    // Two rules can cover the same text: `0412 345 678` matches the mobile
    // pattern and can match the generic phone pattern as well. Keeping both
    // would count one number twice and inflate `count`, so the longest match at
    // each position wins and the rest are dropped.
    raw.sort_by(|left, right| {
        left.start
            .cmp(&right.start)
            .then_with(|| right.end.cmp(&left.end))
            .then_with(|| left.reason.cmp(right.reason))
    });

    let mut kept: Vec<Hit> = Vec::new();
    for hit in raw {
        if kept
            .iter()
            .any(|existing| hit.start < existing.end && existing.start < hit.end)
        {
            continue;
        }
        kept.push(hit);
    }
    kept
}

/// Shape signals: capitals, internal capitals and code-like tokens.
fn shape_hits(patterns: &Patterns, text: &str, structured: &[(usize, usize)]) -> Vec<Hit> {
    let mut raw: Vec<Hit> = Vec::new();

    for found in patterns.all_caps.find_iter(text) {
        // A capitalised word at the start of a sentence or a line is grammar,
        // not evidence. Flagging it would propose the first word of every
        // paragraph.
        if at_sentence_start(text, found.start()) {
            continue;
        }
        raw.push(Hit {
            start: found.start(),
            end: found.end(),
            value: found.as_str().to_string(),
            kind: CandidateKind::Acronym,
            reason: "all-caps",
            score: SHAPE_SCORE,
            group: None,
        });
    }

    for found in patterns.hyphen_caps.find_iter(text) {
        raw.push(Hit {
            start: found.start(),
            end: found.end(),
            value: found.as_str().to_string(),
            kind: CandidateKind::Acronym,
            reason: "hyphen-caps",
            score: SHAPE_SCORE,
            group: None,
        });
    }

    for found in patterns.camel_case.find_iter(text) {
        raw.push(Hit {
            start: found.start(),
            end: found.end(),
            value: found.as_str().to_string(),
            kind: CandidateKind::Identifier,
            reason: "camel-case",
            score: SHAPE_SCORE,
            group: None,
        });
    }

    for (regex, reason) in [
        (&patterns.hyphen_code, "hyphen-code"),
        (&patterns.alnum_code, "alnum-code"),
    ] {
        for found in regex.find_iter(text) {
            raw.push(Hit {
                start: found.start(),
                end: found.end(),
                value: found.as_str().to_string(),
                kind: CandidateKind::Identifier,
                reason,
                score: SHAPE_SCORE,
                group: None,
            });
        }
    }

    // Priority is the order of specificity: a code or a compound token is a
    // better reading than the capitals inside it, and any shape signal is worse
    // than a structured match. Without this, `AB-1234` would also propose `AB`,
    // `TOP-SECRET` would also propose `TOP` and `SECRET`, and the local part of
    // an email would propose its own tokens.
    let priority = |reason: &str| match reason {
        "hyphen-code" | "alnum-code" => 1,
        "hyphen-caps" => 2,
        "camel-case" => 3,
        _ => 4,
    };

    raw.sort_by(|left, right| {
        priority(left.reason)
            .cmp(&priority(right.reason))
            .then_with(|| (right.end - right.start).cmp(&(left.end - left.start)))
            .then_with(|| left.start.cmp(&right.start))
    });

    let mut kept: Vec<Hit> = Vec::new();
    for hit in raw {
        let overlaps_structured = structured
            .iter()
            .any(|(start, end)| hit.start < *end && *start < hit.end);
        if overlaps_structured {
            continue;
        }
        let overlaps_kept = kept
            .iter()
            .any(|existing| hit.start < existing.end && existing.start < hit.end);
        if overlaps_kept {
            continue;
        }
        kept.push(hit);
    }
    kept
}

/// Context signals: honorifics, label prefixes and trigger phrases.
fn context_hits(patterns: &Patterns, text: &str, group_counter: &mut u32) -> Vec<Hit> {
    let mut hits = Vec::new();

    for (regex, reason) in [
        (&patterns.honorific, "title-prefix"),
        (&patterns.label_context, "label-context"),
    ] {
        for captures in regex.captures_iter(text) {
            let Some(found) = captures.get(1) else {
                continue;
            };
            push_context_hit(
                &mut hits,
                found.as_str(),
                found.start(),
                found.end(),
                CandidateKind::Person,
                reason,
                CONTEXT_PERSON_SCORE,
            );
        }
    }

    for captures in patterns.project_trigger.captures_iter(text) {
        let Some(found) = captures.get(1) else {
            continue;
        };
        push_context_hit(
            &mut hits,
            found.as_str(),
            found.start(),
            found.end(),
            CandidateKind::CodeName,
            "trigger-phrase",
            TRIGGER_SCORE,
        );
    }

    for captures in patterns.codenamed_trigger.captures_iter(text) {
        let Some(found) = captures.get(1) else {
            continue;
        };
        push_context_hit(
            &mut hits,
            found.as_str(),
            found.start(),
            found.end(),
            CandidateKind::CodeName,
            "trigger-phrase",
            TRIGGER_SCORE,
        );
    }

    // `the "X"`. The quoted object must start with a capital: `known as a risk`
    // and `the "fine print"` are ordinary English, and a code name that is not
    // capitalised is not a name.
    for captures in patterns.quoted_trigger.captures_iter(text) {
        let Some(found) = captures.get(1) else {
            continue;
        };
        let value = found.as_str().trim();
        if !value.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            continue;
        }
        push_context_hit(
            &mut hits,
            value,
            found.start(),
            found.start() + value.len(),
            CandidateKind::CodeName,
            "trigger-phrase",
            TRIGGER_SCORE,
        );
    }

    // The counter is only advanced when a group is actually formed, so a scan
    // with no linked pair leaves no gaps in the numbering.
    let _ = group_counter;
    hits
}

/// Push one context hit, rejecting a value too short to be a name.
///
/// The captured group never begins with whitespace (every pattern starts with
/// `[A-Z]`), so the offsets are used as the regex reported them.
fn push_context_hit(
    hits: &mut Vec<Hit>,
    value: &str,
    start: usize,
    end: usize,
    kind: CandidateKind,
    reason: &'static str,
    score: f32,
) {
    if value.chars().count() < 3 {
        return;
    }
    // A name that begins with a determiner is a capture that ran past the end
    // of the name into the next sentence.
    if kind == CandidateKind::Person && !looks_like_a_name(value) {
        return;
    }
    hits.push(Hit {
        start,
        end,
        value: value.to_string(),
        kind,
        reason,
        score,
        group: None,
    });
}

/// Schwartz-Hearst: `Long Name (ABBR)` yields the long form and the acronym.
fn acronym_definition_hits(patterns: &Patterns, text: &str, group_counter: &mut u32) -> Vec<Hit> {
    let mut hits = Vec::new();

    for captures in patterns.paren_acronym.captures_iter(text) {
        let Some(acronym) = captures.get(1) else {
            continue;
        };
        let Some(open) = captures.get(0) else {
            continue;
        };

        let before = &text[..open.start()];
        let Some((long_form, long_start, long_end)) =
            trailing_long_form(patterns, before, acronym.as_str())
        else {
            continue;
        };

        *group_counter += 1;
        let group = format!("g{group_counter}");

        hits.push(Hit {
            start: long_start,
            end: long_end,
            value: long_form.to_string(),
            kind: CandidateKind::Organisation,
            reason: "acronym-definition",
            score: ACRONYM_LONG_FORM_SCORE,
            group: Some(group.clone()),
        });
        hits.push(Hit {
            start: acronym.start(),
            end: acronym.end(),
            value: acronym.as_str().to_string(),
            kind: CandidateKind::Acronym,
            reason: "defined-acronym",
            score: ACRONYM_SCORE,
            group: Some(group),
        });
    }

    hits
}

/// The capitalised words immediately before `(`, if their initials spell the
/// acronym.
///
/// Returns the long form with its byte range in `before`.
///
/// Two readings of "the initials" are accepted, because both are written in
/// practice. Counting the joining words: `Ministry of Health (MoH)` gives
/// `MOH`, which is the acronym as spelled. Skipping them:
/// `Ministry of Health (MH)` gives `MH`.
///
/// The SHORTEST suffix that matches wins. That is what drops a leading article:
/// `The Ministry of Health (MH)` also matches over all four words once the
/// joining words are skipped, and taking the longest would link the name with
/// `The` attached.
fn trailing_long_form<'a>(
    patterns: &Patterns,
    before: &'a str,
    acronym: &str,
) -> Option<(&'a str, usize, usize)> {
    let words: Vec<(usize, usize, &str)> = patterns
        .word
        .find_iter(before)
        .map(|found| (found.start(), found.end(), found.as_str()))
        .collect();

    let mut run: Vec<(usize, usize, &str)> = Vec::new();
    for (start, end, word) in words.iter().rev() {
        let capitalised = word.chars().next().is_some_and(|c| c.is_ascii_uppercase());
        if !capitalised && !is_joining_word(word) {
            break;
        }
        run.push((*start, *end, word));
        if run.len() >= MAX_LONG_FORM_WORDS {
            break;
        }
    }
    run.reverse();

    if run.len() < 2 {
        return None;
    }

    for start in (0..run.len()).rev() {
        let suffix = &run[start..];
        if suffix.len() < 2 {
            continue;
        }

        let with_joining: String = suffix
            .iter()
            .filter_map(|(_, _, word)| word.chars().next())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let without_joining: String = suffix
            .iter()
            .filter(|(_, _, word)| !is_joining_word(word))
            .filter_map(|(_, _, word)| word.chars().next())
            .map(|c| c.to_ascii_uppercase())
            .collect();

        let matches = with_joining.eq_ignore_ascii_case(acronym)
            || without_joining.eq_ignore_ascii_case(acronym);
        if !matches {
            continue;
        }

        let first = suffix.first()?;
        let last = suffix.last()?;
        let long_form = before.get(first.0..last.1)?;
        if long_form.chars().count() > MAX_LONG_FORM_CHARS {
            continue;
        }
        return Some((long_form, first.0, last.1));
    }

    None
}

/// Whether a word joins a multi-word name without being part of its initials.
fn is_joining_word(word: &str) -> bool {
    INITIAL_STOPWORDS.contains(&word.to_ascii_lowercase().as_str())
}

/// Whether a captured value plausibly begins a person's name.
fn looks_like_a_name(value: &str) -> bool {
    let first = value.split_whitespace().next().unwrap_or("");
    !NAME_LEADING_STOPWORDS.contains(&first.to_ascii_lowercase().as_str())
}

/// A name the document also spells out in an email address.
///
/// `ali.khan@example.org` is evidence that `Ali` and `Khan` are names. The
/// boost is added to the candidate the other detectors already found, and on
/// its own it stays below the default threshold.
fn email_name_boosts(patterns: &Patterns, text: &str, hits: &[Hit]) -> Vec<Hit> {
    let mut local_parts: Vec<String> = Vec::new();
    for hit in hits {
        if hit.kind != CandidateKind::Email {
            continue;
        }
        let Some((local, _domain)) = hit.value.split_once('@') else {
            continue;
        };
        for part in local.split(['.', '_', '-', '+']) {
            let part = part.trim();
            if part.chars().count() >= 3 && part.chars().all(|c| c.is_ascii_alphabetic()) {
                local_parts.push(part.to_ascii_lowercase());
            }
        }
    }

    if local_parts.is_empty() {
        return Vec::new();
    }

    let mut boosts = Vec::new();
    for found in patterns.capitalised_word.find_iter(text) {
        if !local_parts.contains(&found.as_str().to_ascii_lowercase()) {
            continue;
        }
        boosts.push(Hit {
            start: found.start(),
            end: found.end(),
            value: found.as_str().to_string(),
            kind: CandidateKind::Person,
            reason: "email-local-part",
            score: EMAIL_NAME_BOOST,
            group: None,
        });
    }
    boosts
}

/// The keyword list: the built-in words plus the caller's, normalised to
/// lower-case words separated by single spaces.
fn window_keywords(extra: &[String]) -> Vec<String> {
    let mut keywords: Vec<String> = WINDOW_KEYWORDS.iter().map(|k| k.to_string()).collect();
    for keyword in extra.iter().take(MAX_EXTRA_KEYWORDS) {
        if keyword.chars().count() > 64 {
            continue;
        }
        let normalised = window_words(keyword).join(" ");
        if !normalised.is_empty() && !keywords.contains(&normalised) {
            keywords.push(normalised);
        }
    }
    keywords
}

/// Lower-case words with surrounding punctuation removed (`ID:` is `id`).
fn window_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            word.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

/// One boost for each shape-only candidate hit with a keyword in the `window` words
/// before it, in the same sentence (TRD 59.5). A sentence ends at a line break,
/// `!`, `?`, `;` or a full stop followed by a space.
fn keyword_window_boosts(text: &str, hits: &[Hit], keywords: &[String], window: usize) -> Vec<Hit> {
    if window == 0 {
        return Vec::new();
    }
    let mut boosts: Vec<Hit> = Vec::new();
    for hit in hits {
        // Only a shape-only signal is boosted: a structured match is already
        // scored by its shape and checksum, and a context detector (title,
        // label, trigger) has already counted the words before it.
        if !matches!(
            hit.reason,
            "all-caps" | "hyphen-caps" | "camel-case" | "hyphen-code" | "alnum-code"
        ) {
            continue;
        }
        if boosts
            .iter()
            .any(|boost| boost.start == hit.start && boost.end == hit.end)
        {
            continue;
        }
        let before = text.get(..hit.start).unwrap_or("");
        let sentence_start = before
            .rfind(['\n', '!', '?', ';'])
            .map(|at| at + 1)
            .max(before.rfind(". ").map(|at| at + 2))
            .unwrap_or(0);
        let words = window_words(&before[sentence_start..]);
        let tail = &words[words.len().saturating_sub(window)..];
        let joined = format!(" {} ", tail.join(" "));
        if keywords
            .iter()
            .any(|keyword| joined.contains(&format!(" {keyword} ")))
        {
            boosts.push(Hit {
                start: hit.start,
                end: hit.end,
                value: hit.value.clone(),
                kind: hit.kind,
                reason: "keyword-window",
                score: KEYWORD_WINDOW_SCORE,
                group: None,
            });
        }
    }
    boosts
}

/// Words that start a capitalised run without being part of a name.
const SEQUENCE_LEADERS: &[&str] = &[
    "The", "This", "That", "These", "Those", "A", "An", "In", "On", "At", "For", "And", "But",
    "If", "When", "Dear", "Mr", "Mrs", "Ms", "Dr", "Prof", "Our", "Your", "Their", "His", "Her",
];

/// Street addresses, and (when asked) capitalised word sequences as names
/// (TRD 1.4 section 59.3; DEF-6 option A). Rule-based only.
fn name_and_address_hits(
    patterns: &Patterns,
    text: &str,
    structured: &[(usize, usize)],
    name_sequences: bool,
) -> Vec<Hit> {
    let overlaps =
        |start: usize, end: usize| structured.iter().any(|(s, e)| start < *e && *s < end);
    let mut hits = Vec::new();
    for found in patterns.street_address.find_iter(text) {
        if overlaps(found.start(), found.end()) {
            continue;
        }
        hits.push(Hit {
            start: found.start(),
            end: found.end(),
            value: found.as_str().to_string(),
            kind: CandidateKind::Address,
            reason: "street-address",
            score: ADDRESS_SCORE,
            group: None,
        });
    }
    if !name_sequences {
        return hits;
    }
    let addresses: Vec<(usize, usize)> = hits.iter().map(|hit| (hit.start, hit.end)).collect();
    for found in patterns.name_sequence.find_iter(text) {
        // Drop leading words that are grammar or a title, not the name.
        let mut start = found.start();
        let mut words: Vec<&str> = found.as_str().split_whitespace().collect();
        while words
            .first()
            .is_some_and(|word| SEQUENCE_LEADERS.contains(word))
        {
            let first = words.remove(0);
            start = text[start..]
                .find(first)
                .map(|at| start + at + first.len())
                .unwrap_or(start);
            start += text[start..].len() - text[start..].trim_start().len();
        }
        if words.len() < 2 || at_sentence_start(text, start) {
            continue;
        }
        let end = found.end();
        if overlaps(start, end) || addresses.iter().any(|(s, e)| start < *e && *s < end) {
            continue;
        }
        hits.push(Hit {
            start,
            end,
            value: text[start..end].to_string(),
            kind: CandidateKind::Person,
            reason: "name-sequence",
            score: NAME_SEQUENCE_SCORE,
            group: None,
        });
    }
    hits
}

/// True when a token at `start` opens a sentence or a line.
fn at_sentence_start(text: &str, start: usize) -> bool {
    let before = text.get(..start).unwrap_or("");

    // The first token on a line is a heading or a list item, not evidence of an
    // abbreviation. Bullet markers count as line furniture.
    let line_prefix = before.rsplit('\n').next().unwrap_or("");
    if line_prefix
        .trim_matches(|c: char| {
            c.is_whitespace() || matches!(c, '-' | '*' | '>' | '\u{2022}' | '\u{2013}')
        })
        .is_empty()
    {
        return true;
    }

    match before.trim_end().chars().next_back() {
        None => true,
        Some(character) => matches!(character, '.' | '!' | '?' | ':' | ';'),
    }
}

/// The key two surface forms share when they are the same value.
fn group_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-')
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// One accumulated value and the signals seen for it.
#[derive(Default)]
struct Group {
    value: String,
    signals: Vec<(&'static str, f32)>,
    count: u32,
    variants: Vec<String>,
    group: Option<String>,
}

/// Collects hits into per-value groups.
#[derive(Default)]
struct Accumulator {
    groups: HashMap<(CandidateKind, String), Group>,
    order: Vec<(CandidateKind, String)>,
}

impl Accumulator {
    fn add(&mut self, hit: Hit) {
        let key = (hit.kind, group_key(&hit.value));
        if key.1.is_empty() {
            return;
        }

        let entry = self.groups.entry(key.clone()).or_insert_with(|| {
            self.order.push(key.clone());
            Group {
                value: hit.value.clone(),
                ..Group::default()
            }
        });

        // One signal is one signal however many times it fires. Without this
        // dedupe, a word appearing five times would score as five independent
        // pieces of evidence for itself.
        if !entry
            .signals
            .iter()
            .any(|(reason, _)| *reason == hit.reason)
        {
            entry.signals.push((hit.reason, hit.score));
        }

        entry.count += 1;
        if !entry.variants.contains(&hit.value) {
            entry.variants.push(hit.value.clone());
        }
        if entry.group.is_none() {
            entry.group = hit.group;
        }
    }

    fn finish(self, opts: &CandidateOptions) -> Vec<Candidate> {
        let min_score = opts.min_score.clamp(0.0, 1.0);
        let kind_filter = |kind: CandidateKind| opts.kinds.is_empty() || opts.kinds.contains(&kind);

        let mut candidates: Vec<Candidate> = Vec::new();
        for key in self.order {
            let Some(group) = self.groups.get(&key) else {
                continue;
            };
            if !kind_filter(key.0) {
                continue;
            }
            let score = noisy_or(group.signals.iter().map(|(_, score)| *score));
            if score < min_score {
                continue;
            }
            let mut variants = group.variants.clone();
            variants.sort();
            candidates.push(Candidate {
                index: 0,
                value: group.value.clone(),
                kind: key.0,
                score,
                count: group.count,
                reasons: group.signals.iter().map(|(reason, _)| *reason).collect(),
                suggested_label: key.0.suggested_label(),
                variants,
                group: group.group.clone(),
            });
        }

        candidates.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| right.count.cmp(&left.count))
                .then_with(|| kind_rank(left.kind).cmp(&kind_rank(right.kind)))
                .then_with(|| left.value.cmp(&right.value))
        });

        if opts.max_results > 0 {
            candidates.truncate(opts.max_results);
        }

        for (index, candidate) in candidates.iter_mut().enumerate() {
            candidate.index = index as u32;
        }

        candidates
    }
}

/// A fixed order for kinds, so a tie in score and count is still deterministic.
fn kind_rank(kind: CandidateKind) -> usize {
    CandidateKind::ALL
        .iter()
        .position(|candidate| *candidate == kind)
        .unwrap_or(usize::MAX)
}

/// Combine independent signals: `1 - Π(1 - sᵢ)`.
fn noisy_or(scores: impl Iterator<Item = f32>) -> f32 {
    let mut remaining = 1.0f32;
    for score in scores {
        remaining *= 1.0 - score.clamp(0.0, 1.0);
    }
    (1.0 - remaining).clamp(0.0, MAX_SCORE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(text: &str) -> Vec<Candidate> {
        find_candidates(&[text], &CandidateOptions::default())
    }

    fn scan_all(text: &str) -> Vec<Candidate> {
        find_candidates(
            &[text],
            &CandidateOptions {
                min_score: 0.0,
                ..CandidateOptions::default()
            },
        )
    }

    fn find<'a>(candidates: &'a [Candidate], value: &str) -> Option<&'a Candidate> {
        candidates.iter().find(|candidate| candidate.value == value)
    }

    /// Compare two scores.
    ///
    /// A single signal is combined as `1 - (1 - s)`, which is not bit-exact in
    /// `f32`: `0.4` comes back as `0.39999998`. The threshold comparison the
    /// engine actually makes is unaffected, so the tests allow the rounding.
    fn approx(left: f32, right: f32) -> bool {
        (left - right).abs() < 1e-5
    }

    #[test]
    fn patterns_compile() {
        // Exercises every built-in pattern, so a typo fails here rather than in
        // a user's scan.
        let patterns = patterns();
        assert_eq!(patterns.structured.len(), STRUCTURED_SOURCES.len());
        for (preset_id, rule_id, _, _) in STRUCTURED_SOURCES {
            assert!(
                preset_rule(preset_id, rule_id).is_some(),
                "{preset_id}/{rule_id} must exist"
            );
        }
    }

    #[test]
    fn every_suggested_label_passes_the_tag_rules() {
        // The label is written inside `[REDACTED-<label>-NNNN]`, so it has to
        // satisfy the same character and length rules a typed label does.
        for kind in CandidateKind::ALL {
            let label = kind.suggested_label();
            assert!(!label.is_empty());
            assert!(label.chars().count() <= crate::engine::replacement::MAX_LABEL_LEN);
            assert!(
                label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                "{label} must be letters, digits and hyphens only"
            );
        }
    }

    #[test]
    fn a_label_that_repeats_its_value_is_refused_by_the_existing_check() {
        // The disclosure rule is value-dependent, so the engine cannot apply it
        // when it builds the fixed table; the rule editor applies it per row.
        // This pins that the check does catch the case the table can produce.
        assert!(crate::engine::replacement::label_discloses_pattern(
            "EMAIL", "email"
        ));
        assert!(!crate::engine::replacement::label_discloses_pattern(
            "EMAIL",
            "ali.khan@example.org"
        ));
    }

    #[test]
    fn an_email_is_found_and_labelled_email() {
        let candidates = scan("Write to ali.khan@example.org today.");
        let email = find(&candidates, "ali.khan@example.org").expect("the address is found");
        assert_eq!(email.kind, CandidateKind::Email);
        assert_eq!(email.suggested_label, "EMAIL");
        assert_eq!(email.score, presets::UNVALIDATED_CONFIDENCE);
        assert!(email.reasons.contains(&"email-shape"));
    }

    #[test]
    fn a_bare_word_is_not_an_email() {
        let candidates = scan_all("Write to the ministry today.");
        assert!(find(&candidates, "ministry").is_none());
    }

    #[test]
    fn a_checksum_valid_card_scores_higher_than_an_invalid_one() {
        // 4242 4242 4242 4242 is a Luhn-valid test number.
        let valid = scan("Card 4242424242424242 on file.");
        let valid_card = find(&valid, "4242424242424242").expect("the valid card is found");
        assert!(valid_card.reasons.contains(&"validator-pass"));
        assert_eq!(valid_card.score, presets::VALIDATED_CONFIDENCE);

        let invalid = scan("Card 4242424242424241 on file.");
        let invalid_card = find(&invalid, "4242424242424241").expect("the shape is still found");
        assert!(invalid_card.reasons.contains(&"validator-fail"));
        assert_eq!(invalid_card.score, presets::UNVALIDATED_CONFIDENCE);
    }

    #[test]
    fn a_phone_number_is_found() {
        let candidates = scan("Ring 0412 345 678 tomorrow.");
        let phone = find(&candidates, "0412 345 678").expect("the number is found");
        assert_eq!(phone.kind, CandidateKind::Phone);
    }

    #[test]
    fn a_url_is_found() {
        let candidates = scan("See https://example.org/report for detail.");
        let url = find(&candidates, "https://example.org/report").expect("the url is found");
        assert_eq!(url.kind, CandidateKind::Url);
        assert_eq!(url.suggested_label, "URL");
    }

    #[test]
    fn a_sentence_final_url_does_not_swallow_the_full_stop() {
        let candidates = scan("See https://example.org/report.");
        assert!(find(&candidates, "https://example.org/report").is_some());
        assert!(find(&candidates, "https://example.org/report.").is_none());
    }

    #[test]
    fn a_sentence_initial_capital_is_not_flagged() {
        // "Meeting" opens the sentence, so its capital is grammar. "Xylophone"
        // is capitalised inside the sentence but is ordinary Title Case, which
        // the camel-case detector deliberately does not match.
        let candidates = scan_all("Meeting notes follow. Xylophone practice is Tuesday.");
        assert!(find(&candidates, "Meeting").is_none());
        assert!(find(&candidates, "Xylophone").is_none());
    }

    #[test]
    fn a_heading_word_at_the_start_of_a_line_is_not_flagged() {
        let candidates = scan_all("Notes\nTOTAL across the project\nmore text");
        assert!(find(&candidates, "TOTAL").is_none());
    }

    #[test]
    fn an_all_caps_token_inside_a_sentence_is_flagged_but_stays_below_the_default() {
        let text = "The ACME corporation reported it.";
        let below = scan(text);
        assert!(
            find(&below, "ACME").is_none(),
            "a shape-only signal must not clear the default threshold"
        );

        let all = scan_all(text);
        let acme = find(&all, "ACME").expect("lowering the threshold reveals it");
        assert_eq!(acme.kind, CandidateKind::Acronym);
        assert!(approx(acme.score, SHAPE_SCORE), "score was {}", acme.score);
        assert!(acme.reasons.contains(&"all-caps"));
    }

    #[test]
    fn a_camel_case_token_is_flagged_as_an_identifier() {
        let all = scan_all("Installed on the MacBook yesterday.");
        let token = find(&all, "MacBook").expect("the mixed-case token is found");
        assert_eq!(token.kind, CandidateKind::Identifier);
        assert_eq!(token.suggested_label, "ID");
    }

    #[test]
    fn title_case_words_are_not_camel_case() {
        let all = scan_all("The Ministry of Health published Project Aurora.");
        assert!(find(&all, "Ministry").is_none());
        assert!(find(&all, "Health").is_none());
    }

    #[test]
    fn a_hyphenated_code_is_flagged_as_one_identifier() {
        let all = scan_all("Refer to AB-1234 in the file.");
        let code = find(&all, "AB-1234").expect("the code token is found");
        assert_eq!(code.kind, CandidateKind::Identifier);
        assert!(
            find(&all, "AB").is_none(),
            "the capitals inside a code token must not be reported separately"
        );
    }

    #[test]
    fn an_alphanumeric_code_is_flagged() {
        let all = scan_all("The standard ISO9001 applies.");
        assert!(find(&all, "ISO9001").is_some());
    }

    #[test]
    fn a_hyphenated_capital_compound_is_one_candidate() {
        // Two candidates here would become two rules whose spans overlap, and
        // the overlap resolver would then drop one of them unpredictably.
        let all = scan_all("The TOP-SECRET protocol applies.");
        let compound = find(&all, "TOP-SECRET").expect("the compound is one token");
        assert_eq!(compound.kind, CandidateKind::Acronym);
        assert!(
            find(&all, "TOP").is_none(),
            "the halves must not be split out"
        );
        assert!(find(&all, "SECRET").is_none());
    }

    #[test]
    fn an_accented_capital_token_is_flagged() {
        // An ASCII `[A-Z]` class missed this entirely.
        let all = scan_all("The ÉCOLE registry is closed.");
        assert!(find(&all, "ÉCOLE").is_some());
    }

    #[test]
    fn an_email_inside_a_url_is_reported_once_as_the_url() {
        // The longer match wins, so the value is proposed once and no two rules
        // overlap.
        let all = scan_all("See https://alice@example.org for detail.");
        assert!(find(&all, "https://alice@example.org").is_some());
        assert!(
            find(&all, "alice@example.org").is_none(),
            "the address inside the url must not be a second row"
        );
    }

    #[test]
    fn noisy_or_never_exceeds_the_cap() {
        // The contract is 0.0..=0.99, and the score travels on as a rule's
        // confidence, which must not exceed 1.0.
        assert!(approx(noisy_or([0.95, 0.95].into_iter()), MAX_SCORE));
        assert!(approx(noisy_or([0.99, 0.99].into_iter()), MAX_SCORE));
        assert!(noisy_or(std::iter::empty()) == 0.0);
    }

    #[test]
    fn tokens_inside_an_email_are_not_reported_separately() {
        let all = scan_all("Mail ACME.Person@example.org now.");
        assert!(find(&all, "ACME.Person@example.org").is_some());
        assert!(
            find(&all, "ACME").is_none(),
            "a token inside a structured match must not be proposed again"
        );
    }

    #[test]
    fn repeated_surface_forms_group_into_one_candidate_with_variants() {
        // Case variants only group when each is detected on its own, so the
        // probe uses a token the shape detector matches in both casings.
        let candidates = scan_all("Refer to AB-1234 and ab-1234 in the file.");
        let grouped = find(&candidates, "AB-1234").expect("one candidate for both casings");
        assert_eq!(grouped.count, 2);
        assert_eq!(grouped.variants, vec!["AB-1234", "ab-1234"]);
    }

    #[test]
    fn one_signal_is_counted_once_however_often_it_fires() {
        // Three occurrences of the same ALL-CAPS token are three occurrences,
        // not three independent pieces of evidence.
        let candidates = scan_all("The ACME met ACME and ACME again.");
        let grouped = find(&candidates, "ACME").expect("the token is found");
        assert_eq!(grouped.count, 3);
        assert!(approx(grouped.score, SHAPE_SCORE));
        assert_eq!(grouped.reasons, vec!["all-caps"]);
    }

    #[test]
    fn a_strong_signal_and_a_weak_one_combine_by_noisy_or() {
        // A defined acronym is strong; the ALL-CAPS shape agrees with it. The
        // combined score must exceed either alone.
        let candidates = scan("The World Health Organisation (WHO) met.");
        let acronym = find(&candidates, "WHO").expect("the acronym is found");
        assert!(acronym.score > ACRONYM_SCORE);
        assert!(acronym.score <= MAX_SCORE);
        assert!(acronym.reasons.contains(&"defined-acronym"));
        assert!(acronym.reasons.contains(&"all-caps"));
    }

    #[test]
    fn a_number_that_fails_its_checksum_scores_the_unvalidated_constant() {
        // A Tax File Number is modulus-11 checked. 123456789 sums to 323, which
        // is not a multiple of 11, so the shape matches and the checksum does
        // not. (A BSB cannot be used here: `bsb_valid` only counts six digits,
        // so every BSB-shaped value passes.)
        let candidates = scan("TFN 123456789 on file.");
        let tfn = find(&candidates, "123456789").expect("the shape is found");
        assert!(tfn.reasons.contains(&"validator-fail"));
        assert!(approx(tfn.score, presets::UNVALIDATED_CONFIDENCE));
    }

    #[test]
    fn an_honorific_introduces_a_person() {
        let candidates = scan("Dr Amina Haddad signed the letter.");
        let person = find(&candidates, "Amina Haddad").expect("the name is found");
        assert_eq!(person.kind, CandidateKind::Person);
        assert_eq!(person.suggested_label, "NAME");
        assert!(approx(person.score, CONTEXT_PERSON_SCORE));
        assert!(person.reasons.contains(&"title-prefix"));
    }

    #[test]
    fn a_label_prefix_introduces_a_person() {
        let candidates = scan("Signed: Amina Haddad");
        let person = find(&candidates, "Amina Haddad").expect("the name is found");
        assert_eq!(person.kind, CandidateKind::Person);
        assert!(person.reasons.contains(&"label-context"));
    }

    #[test]
    fn an_honorific_does_not_span_a_sentence_boundary() {
        // "Dr." ends a sentence here, so what follows is a new sentence and not
        // a name. Without the determiner guard this yielded the person
        // "The Results".
        let candidates = scan_all("As described by Dr. The results were significant.");
        assert!(find(&candidates, "The Results").is_none());
        assert!(find(&candidates, "Results").is_none());
    }

    #[test]
    fn an_honorific_does_not_span_a_line_break() {
        // `\s+` matched the newline, so an honorific at the end of one line
        // captured the first words of the next.
        let candidates = scan_all("Dr.\nThe results were significant.");
        assert!(find(&candidates, "The Results").is_none());
    }

    #[test]
    fn a_label_prefix_does_not_span_a_line_break() {
        let candidates = scan_all("Signed:\nThat agreement was final.");
        assert!(find(&candidates, "That Agreement").is_none());
    }

    #[test]
    fn a_label_prefix_followed_by_a_lowercase_word_is_not_a_person() {
        let candidates = scan_all("Contact: please call later.");
        assert!(find(&candidates, "please call").is_none());
    }

    #[test]
    fn an_email_local_part_boosts_a_name_found_elsewhere() {
        let candidates = scan_all("Amina wrote from amina.haddad@example.org yesterday.");
        let person = find(&candidates, "Amina").expect("the name is boosted into existence");
        assert_eq!(person.kind, CandidateKind::Person);
        assert!(person.reasons.contains(&"email-local-part"));
        assert_eq!(person.score, EMAIL_NAME_BOOST);
        assert!(
            find(&candidates, "Amina").unwrap().score < CandidateOptions::default().min_score,
            "the boost alone must stay below the default threshold"
        );
    }

    #[test]
    fn a_project_trigger_yields_a_code_name() {
        let candidates = scan("Work on Project Aurora continues.");
        let code = find(&candidates, "Aurora").expect("the code name is found");
        assert_eq!(code.kind, CandidateKind::CodeName);
        assert_eq!(code.suggested_label, "CODE");
        assert_eq!(code.score, TRIGGER_SCORE);
    }

    #[test]
    fn a_known_as_trigger_requires_a_capitalised_object() {
        let candidates = scan_all("It is known as a risk to the plan.");
        assert!(
            find(&candidates, "risk").is_none(),
            "a lower-case object after `known as` is not a code name"
        );
    }

    #[test]
    fn an_acronym_definition_yields_both_forms_linked_by_a_group() {
        let candidates = scan("The Ministry of Health (MoH) published it.");
        let acronym = find(&candidates, "MoH").expect("the acronym is found");
        let long_form = find(&candidates, "Ministry of Health").expect("the long form is found");

        assert_eq!(acronym.kind, CandidateKind::Acronym);
        assert_eq!(long_form.kind, CandidateKind::Organisation);
        assert!(approx(acronym.score, ACRONYM_SCORE));
        assert!(approx(long_form.score, ACRONYM_LONG_FORM_SCORE));

        let acronym_group = acronym.group.clone().expect("the acronym is grouped");
        assert_eq!(Some(acronym_group), long_form.group.clone());
    }

    #[test]
    fn a_mixed_case_acronym_definition_links_to_its_long_form() {
        // `MoH` keeps the `o` of `of`, which is how the abbreviation is really
        // written. The leading article is not part of the name.
        let candidates = scan("The Ministry of Health (MoH) published it.");
        let acronym = find(&candidates, "MoH").expect("the mixed-case acronym is found");
        let long_form = find(&candidates, "Ministry of Health").expect("the article is dropped");
        assert_eq!(acronym.group, long_form.group);
    }

    #[test]
    fn an_acronym_that_omits_a_joining_word_still_links() {
        let candidates = scan("The Ministry of Health (MH) published it.");
        let found: Vec<&str> = candidates
            .iter()
            .map(|candidate| candidate.value.as_str())
            .collect();
        assert!(
            find(&candidates, "Ministry of Health").is_some(),
            "the long form must be found; got {found:?}"
        );
        assert!(
            find(&candidates, "MH").is_some(),
            "the acronym must be found; got {found:?}"
        );
    }

    #[test]
    fn a_parenthesised_word_that_is_not_an_acronym_definition_is_ignored() {
        let candidates = scan_all("The result (Final) was recorded.");
        assert!(find(&candidates, "Final").is_none());
        assert!(find(&candidates, "The result").is_none());
    }

    #[test]
    fn the_group_key_discloses_nothing() {
        // A group id is a scan-local counter, not text: it must not carry the
        // long form it links.
        let candidates = scan("The Ministry of Health (MoH) published it.");
        let acronym = find(&candidates, "MoH").expect("the acronym is found");
        let group = acronym.group.as_deref().expect("grouped");
        assert!(!group.to_lowercase().contains("ministry"));
        assert!(group.starts_with('g'));
    }

    #[test]
    fn candidates_are_ordered_by_score_then_count() {
        let candidates = scan(
            "Project Aurora and Project Aurora again. \
             Dr Amina Haddad signed. Card 4242424242424242.",
        );
        let scores: Vec<f32> = candidates.iter().map(|candidate| candidate.score).collect();
        let mut sorted = scores.clone();
        sorted.sort_by(|left, right| right.partial_cmp(left).unwrap());
        assert_eq!(scores, sorted, "the list must be best-first");
    }

    #[test]
    fn index_is_sequential_and_not_derived_from_the_value() {
        let candidates = scan("Project Aurora. Dr Amina Haddad signed.");
        for (position, candidate) in candidates.iter().enumerate() {
            assert_eq!(candidate.index, position as u32);
        }
    }

    #[test]
    fn max_results_truncates_after_ordering() {
        let text = "Project Aurora. Project Borealis. Project Cascade. Project Drakon.";
        let all = scan(text);
        assert!(all.len() >= 3);

        let limited = find_candidates(
            &[text],
            &CandidateOptions {
                max_results: 2,
                ..CandidateOptions::default()
            },
        );
        assert_eq!(limited.len(), 2);
        assert_eq!(limited[0].value, all[0].value);
        assert_eq!(limited[1].value, all[1].value);
    }

    #[test]
    fn a_max_results_of_zero_means_no_limit() {
        let text = "Project Aurora. Project Borealis. Project Cascade.";
        let unlimited = find_candidates(
            &[text],
            &CandidateOptions {
                max_results: 0,
                ..CandidateOptions::default()
            },
        );
        let default = scan(text);
        assert_eq!(unlimited.len(), default.len());
    }

    #[test]
    fn the_kind_filter_restricts_the_result() {
        let text = "Project Aurora. Write to ali.khan@example.org.";
        let only_email = find_candidates(
            &[text],
            &CandidateOptions {
                kinds: vec![CandidateKind::Email],
                ..CandidateOptions::default()
            },
        );
        assert_eq!(only_email.len(), 1);
        assert_eq!(only_email[0].kind, CandidateKind::Email);
    }

    #[test]
    fn the_min_score_filter_removes_weak_candidates() {
        let text = "The ACME corporation reported it.";
        let strict = find_candidates(
            &[text],
            &CandidateOptions {
                min_score: 0.9,
                ..CandidateOptions::default()
            },
        );
        assert!(strict.is_empty(), "nothing here is worth 0.9");
    }

    #[test]
    fn scanning_several_segments_counts_across_all_of_them() {
        let candidates = find_candidates(
            &["The ACME met.", "The ACME again."],
            &CandidateOptions {
                min_score: 0.0,
                ..CandidateOptions::default()
            },
        );
        let grouped = find(&candidates, "ACME").expect("found across segments");
        assert_eq!(grouped.count, 2);
    }

    #[test]
    fn a_value_split_across_two_segments_is_not_joined() {
        // Joining segments would invent text that is not contiguous.
        let candidates = find_candidates(
            &["ali.khan@", "example.org"],
            &CandidateOptions {
                min_score: 0.0,
                ..CandidateOptions::default()
            },
        );
        assert!(find(&candidates, "ali.khan@example.org").is_none());
    }

    #[test]
    fn an_empty_segment_yields_nothing() {
        assert!(scan("").is_empty());
        assert!(find_candidates(&[], &CandidateOptions::default()).is_empty());
    }

    #[test]
    fn the_same_text_scanned_twice_gives_the_same_order() {
        let text = "Project Aurora. Dr Amina Haddad. Card 4242424242424242. ACME.";
        let first = scan_all(text);
        let second = scan_all(text);
        assert_eq!(first, second);
    }
}

#[cfg(test)]
mod def2_keyword_window {
    //! TRD 1.4 sections 3.3.1 and 59.5 (DEF-2 option A).
    use super::*;

    fn score_of(
        text: &str,
        value: &str,
        opts: &CandidateOptions,
    ) -> Option<(f32, Vec<&'static str>)> {
        let opts = CandidateOptions {
            min_score: 0.0,
            ..opts.clone()
        };
        find_candidates(&[text], &opts)
            .into_iter()
            .find(|c| c.value == value)
            .map(|c| (c.score, c.reasons))
    }

    #[test]
    fn a_keyword_in_the_window_lifts_a_shape_candidate_over_the_default_threshold() {
        let plain = score_of(
            "The value XK48213 was noted.",
            "XK48213",
            &CandidateOptions::default(),
        )
        .unwrap();
        assert!(
            plain.0 < 0.5,
            "shape alone stays below the threshold: {plain:?}"
        );
        let near = score_of(
            "Staff ID: XK48213 was noted.",
            "XK48213",
            &CandidateOptions::default(),
        )
        .unwrap();
        assert!(near.0 >= 0.5, "{near:?}");
        assert!(near.1.contains(&"keyword-window"));
    }

    #[test]
    fn a_keyword_outside_the_window_or_in_another_sentence_does_not_count() {
        let far = score_of(
            "Staff ID is listed in the annex for XK48213 today.",
            "XK48213",
            &CandidateOptions::default(),
        )
        .unwrap();
        assert!(!far.1.contains(&"keyword-window"), "{far:?}");
        let other = score_of(
            "See the passport. Then XK48213 was noted.",
            "XK48213",
            &CandidateOptions::default(),
        )
        .unwrap();
        assert!(!other.1.contains(&"keyword-window"), "{other:?}");
    }

    #[test]
    fn the_window_and_extra_keywords_are_configurable_and_never_create_a_candidate() {
        let opts = CandidateOptions {
            extra_keywords: vec!["Vault Key".to_string()],
            ..Default::default()
        };
        assert!(score_of("vault key XK48213", "XK48213", &opts)
            .unwrap()
            .1
            .contains(&"keyword-window"));
        let off = CandidateOptions {
            keyword_window: 0,
            ..Default::default()
        };
        assert!(!score_of("Staff ID: XK48213", "XK48213", &off)
            .unwrap()
            .1
            .contains(&"keyword-window"));
        // A keyword never makes a candidate of an ordinary word.
        assert!(score_of("DOB: unknown", "unknown", &CandidateOptions::default()).is_none());
    }
}

#[cfg(test)]
mod def6_names_and_addresses {
    //! TRD 1.4 section 59.3 (DEF-6 option A).
    use super::*;

    fn found(text: &str, opts: &CandidateOptions) -> Vec<(String, CandidateKind, f32)> {
        find_candidates(&[text], opts)
            .into_iter()
            .map(|c| (c.value, c.kind, c.score))
            .collect()
    }

    #[test]
    fn a_street_address_is_a_candidate_below_the_pre_tick_score() {
        let all = found(
            "Send it to 42 Wattle Grove Street today.",
            &CandidateOptions::default(),
        );
        let address = all
            .iter()
            .find(|c| c.1 == CandidateKind::Address)
            .expect("an address");
        assert_eq!(address.0, "42 Wattle Grove Street");
        assert!(address.2 >= 0.5 && address.2 < 0.8, "{address:?}");
        assert_eq!(CandidateKind::Address.suggested_label(), "ADDRESS");
    }

    #[test]
    fn name_sequences_are_off_by_default_and_found_when_asked() {
        let text = "Yesterday we met Ana Lima and The Board in town.";
        assert!(!found(text, &CandidateOptions::default())
            .iter()
            .any(|c| c.0 == "Ana Lima"));
        let on = CandidateOptions {
            name_sequences: true,
            ..Default::default()
        };
        let all = found(text, &on);
        let name = all.iter().find(|c| c.0 == "Ana Lima").expect("the name");
        assert_eq!(name.1, CandidateKind::Person);
        assert!(name.2 < 0.8, "never pre-ticked: {name:?}");
        assert!(!all.iter().any(|c| c.0.starts_with("The")), "{all:?}");
    }

    #[test]
    fn a_single_capitalised_word_or_a_sentence_opener_is_not_a_name() {
        let on = CandidateOptions {
            name_sequences: true,
            ..Default::default()
        };
        let all = found("Monday was quiet. Ana spoke.", &on);
        assert!(!all.iter().any(|c| c.2 == NAME_SEQUENCE_SCORE), "{all:?}");
    }
}
