//! The user's own words for the built-in presets (TRD 59.8).
//!
//! `<config>/presets/<preset id>.txt` holds one word or phrase per line. The
//! words are merged into that preset as whole-word, case-insensitive, literal
//! rules. A file holds words only: no pattern, no code, nothing to trust. A word
//! can only add redaction, so a bad file is skipped with a reason and never stops
//! the app or the rest of the preset.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A words file larger than this is skipped (as TRD 57 for a preset file).
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// More distinct words than this skips the file.
pub const MAX_WORDS: usize = 1000;
/// A longer word skips the file.
pub const MAX_WORD_CHARS: usize = 100;
/// A rule pattern is limited to 4096 characters (`MAX_PATTERN_LEN`); stay well under.
const MAX_PATTERN_CHARS: usize = 3500;

/// What a preset's words file contributed.
pub struct Extra {
    pub rules: Vec<Value>,
    pub words: usize,
    /// What the user needs to be told about the file. Never repeats a word.
    pub problem: Option<String>,
}

/// The folder the user keeps their words files in.
pub fn folder() -> Option<PathBuf> {
    crate::storage::config_dir()
        .ok()
        .map(|directory| directory.join("presets"))
}

/// The distinct words in a file's text, or the line and reason it is refused.
pub fn parse_words(text: &str) -> Result<Vec<String>, String> {
    let mut seen = std::collections::HashSet::new();
    let mut words = Vec::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let number = index + 1;
        let word = line.trim();
        if word.is_empty() || word.starts_with('#') {
            continue;
        }
        if word.chars().count() > MAX_WORD_CHARS {
            return Err(format!(
                "line {number}: a word is longer than {MAX_WORD_CHARS} characters."
            ));
        }
        if word.chars().any(char::is_control) {
            return Err(format!(
                "line {number}: a word contains a control character (such as a tab)."
            ));
        }
        if seen.insert(word.to_lowercase()) {
            words.push(word.to_string());
            if words.len() > MAX_WORDS {
                return Err(format!(
                    "line {number}: the file has more than {MAX_WORDS} words."
                ));
            }
        }
    }
    Ok(words)
}

/// The words of a file's bytes, or the reason it is refused.
fn decode(bytes: &[u8]) -> Result<Vec<String>, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        let line = bytes[..error.valid_up_to()]
            .iter()
            .filter(|&&byte| byte == b'\n')
            .count()
            + 1;
        format!("line {line}: the file is not UTF-8 text. Save it as UTF-8.")
    })?;
    parse_words(text)
}

/// The last good copy of every preset's words (TRD 59.8).
#[derive(Default, Serialize, Deserialize)]
struct Store {
    schema: u32,
    presets: BTreeMap<String, Vec<String>>,
}

fn store_path() -> Option<PathBuf> {
    crate::storage::config_dir()
        .ok()
        .map(|directory| directory.join("preset-words.json"))
}

/// A missing or damaged store is an empty one: it only ever backs up the files.
fn read_store() -> Store {
    store_path()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Write beside the store and rename over it, so a crash leaves the old copy.
fn save_words(preset_id: &str, words: &[String]) -> std::io::Result<()> {
    let path = store_path().ok_or(std::io::ErrorKind::NotFound)?;
    let mut store = read_store();
    store.schema = 1;
    store.presets.insert(preset_id.to_string(), words.to_vec());
    let text = serde_json::to_string_pretty(&store)?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(temporary, path)
}

/// The text of a words file: comment lines that show the format and what the
/// preset already finds, then any words.
fn file_text(preset_id: &str, words: &[String]) -> String {
    let presets = crate::presets::as_json();
    let preset = presets["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == preset_id);
    let name = preset.and_then(|p| p["name"].as_str()).unwrap_or(preset_id);
    let found: Vec<&str> = preset
        .and_then(|p| p["rules"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|rule| rule["name"].as_str())
        .collect();
    let mut text = format!(
        "# Your own words for the {name} preset. Write one word or phrase per line.\r\n\
         # one word or phrase per line; lines starting with # are ignored.\r\n\
         # Each matches as a whole word, ignoring case. Example (remove the # to use):\r\n\
         # Project Nightingale\r\n\
         #\r\n\
         # The {name} preset already finds: {found}.\r\n",
        found = found.join(", "),
    );
    for word in words {
        text.push_str(word);
        text.push_str("\r\n");
    }
    text
}

/// The words to use for a preset, and what the user needs to be told. The `.txt`
/// file wins when it reads cleanly (an emptied file removes the words). A broken
/// one leaves the saved copy in use; a missing one is recreated from it.
fn sync(preset_id: &str) -> (Vec<String>, Option<String>) {
    let Some(directory) = folder() else {
        return (Vec::new(), None);
    };
    let _ = std::fs::create_dir_all(&directory);
    let name = format!("{preset_id}.txt");
    let path = directory.join(&name);
    let saved = read_store().presets.remove(preset_id).unwrap_or_default();
    let keep = |reason: String| {
        let used = match saved.len() {
            0 => "There are no words saved earlier, so none of your words are used.".to_string(),
            count => format!("Using the {count} words saved earlier."),
        };
        (saved.clone(), Some(format!("{name} {reason} {used}")))
    };

    let bytes = match std::fs::metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let created = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut file| file.write_all(file_text(preset_id, &saved).as_bytes()));
            if saved.is_empty() {
                return (saved, None);
            }
            let outcome = match created {
                Ok(()) => "It was recreated from them.",
                Err(_) => "It could not be recreated.",
            };
            let count = saved.len();
            return (
                saved,
                Some(format!(
                    "{name} was missing. Using the {count} words saved earlier. {outcome}"
                )),
            );
        }
        Err(_) => return keep("could not be read.".to_string()),
        Ok(metadata) if metadata.len() > MAX_FILE_BYTES => {
            return keep("is larger than 1 MiB.".to_string())
        }
        Ok(_) => match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => return keep("could not be read.".to_string()),
        },
    };
    match decode(&bytes) {
        Err(reason) => keep(reason),
        Ok(words) => {
            let problem = (words != saved)
                .then(|| save_words(preset_id, &words).err())
                .flatten()
                .map(|_| {
                    format!("{name} was read, but a saved copy of its words could not be written.")
                });
            (words, problem)
        }
    }
}

/// Read a preset's words and build the rules for them.
pub fn load(preset_id: &str, category: &str) -> Extra {
    // `load_presets` may run twice at once; the store is one file.
    static STORE: Mutex<()> = Mutex::new(());
    let _guard = STORE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (words, problem) = sync(preset_id);

    let label = format!("{}-TERM", preset_id.to_uppercase());
    let rules = patterns_for(&words)
        .into_iter()
        .enumerate()
        .map(|(index, pattern)| {
            // A label that would reproduce a word is refused by rule validation,
            // which would refuse the whole rule set; drop the label instead.
            let label = (!crate::engine::replacement::label_discloses_pattern(&label, &pattern))
                .then(|| label.clone());
            json!({
                "id": format!("preset:{preset_id}:extra-words-{}", index + 1),
                "name": "Your own words",
                "pattern": pattern,
                "category": category,
                "label": label,
                "match_type": "regex",
            })
        })
        .collect();
    Extra {
        rules,
        words: words.len(),
        problem,
    }
}

/// F58: a word character as `\b` sees it (Unicode `\w`), which leaves out
/// `²`, `₂` and `½` although `is_alphanumeric` counts them.
fn is_word_char(c: char) -> bool {
    static WORD: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\w$").expect("a valid pattern"));
    WORD.is_match(c.encode_utf8(&mut [0; 4]))
}

/// Regex patterns matching the words as whole text, each within the pattern limit.
///
/// A boundary is added on a side only where the word has a word character at
/// that edge, as for a whole-word literal rule: `C++` ends in `+`, so no `\b`
/// follows it.
pub fn patterns_for(words: &[String]) -> Vec<String> {
    let mut patterns = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut length = 0;
    for word in words {
        let text = crate::engine::normalize::normalize(word).text;
        let escaped = regex::escape(&text);
        let start = if text.chars().next().is_some_and(is_word_char) {
            "\\b"
        } else {
            ""
        };
        let end = if text.chars().last().is_some_and(is_word_char) {
            "\\b"
        } else {
            ""
        };
        let alternative = format!("{start}{escaped}{end}");
        if length + alternative.len() > MAX_PATTERN_CHARS && !current.is_empty() {
            patterns.push(format!("(?:{})", current.join("|")));
            current.clear();
            length = 0;
        }
        length += alternative.len() + 1;
        current.push(alternative);
    }
    if !current.is_empty() {
        patterns.push(format!("(?:{})", current.join("|")));
    }
    patterns
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_trimmed_and_comments_blanks_and_repeats_dropped() {
        let words = parse_words("\u{feff}# note\n Alpha \n\nalpha\nBeta Gamma\r\n").unwrap();
        assert_eq!(words, ["Alpha", "Beta Gamma"]);
    }

    #[test]
    fn a_long_word_a_control_character_or_too_many_words_refuse_the_file() {
        assert!(parse_words(&"x".repeat(MAX_WORD_CHARS + 1)).is_err());
        assert!(parse_words(&"x".repeat(MAX_WORD_CHARS)).is_ok());
        assert!(parse_words("a\u{7}b").is_err());
        let many: String = (0..=MAX_WORDS).map(|n| format!("w{n}\n")).collect();
        assert!(parse_words(&many).unwrap_err().contains("1000"));
        let exact: String = (0..MAX_WORDS).map(|n| format!("w{n}\n")).collect();
        assert_eq!(parse_words(&exact).unwrap().len(), MAX_WORDS);
    }

    /// F58: `²`, `₂` and `½` are not word characters to the regex engine, so no
    /// `\b` may sit next to them.
    #[test]
    fn a_word_ending_in_a_number_sign_is_matched() {
        for (word, text) in [
            ("m²", "area m² here"),
            ("CO₂", "the CO₂ level"),
            ("½x", "a ½x b"),
        ] {
            let pattern = patterns_for(&[word.to_string()]).remove(0);
            let re = fancy_regex::Regex::new(&format!("(?im){pattern}")).unwrap();
            assert!(re.is_match(text).unwrap(), "{word}");
        }
    }

    #[test]
    fn patterns_are_literal_whole_word_and_within_the_limit() {
        let words: Vec<String> = ["cat", "C++", "a.b", "(x"]
            .iter()
            .map(|w| w.to_string())
            .collect();
        let pattern = patterns_for(&words).remove(0);
        let re = fancy_regex::Regex::new(&format!("(?im){pattern}")).unwrap();
        assert!(re.is_match("a CAT sat").unwrap());
        assert!(!re.is_match("concatenate").unwrap());
        assert!(re.is_match("uses c++ daily").unwrap());
        assert!(re.is_match("a.b").unwrap() && !re.is_match("axb").unwrap());
        assert!(re.is_match("see (x)").unwrap());

        let long: Vec<String> = (0..MAX_WORDS)
            .map(|n| format!("word-number-{n:04}-{}", "z".repeat(60)))
            .collect();
        let patterns = patterns_for(&long);
        assert!(patterns.len() > 1);
        assert!(patterns
            .iter()
            .all(|p| p.len() <= 4096 && fancy_regex::Regex::new(p).is_ok()));
    }
}
