//! Placeholder collision detection (TRD 1.3 section 40.5).
//!
//! Before an identifier is written, the document content is scanned for text
//! that already matches it. The scan covers every segment the adapter can
//! inspect; content the adapter cannot inspect is reported separately as
//! unsupported content, which the requirements name as part of the same
//! detection process.

/// Whether `content` already contains the proposed identifier.
#[cfg(test)] // housekeeping 2026-11-29: only tests call this
pub fn contains_identifier(content: &str, identifier: &str) -> bool {
    content.contains(identifier)
}

/// Identifier tokens for an EMPTY prefix (TRD 1.4 section 13.0.1, D-71), where
/// a tag reads `[SSN-0001]`.
///
/// With no prefix there is nothing to anchor on, and a bare `SSN-0001` is
/// indistinguishable from ordinary hyphenated text, so only the bracketed form
/// counts: `[`, one or more `separator`-separated segments of ASCII letters and
/// digits of which the LAST is digits only and at least one earlier segment is
/// present, then `]`.
fn bracketed_tokens_without_prefix(content: &str, separator: &str, max_len: usize) -> Vec<String> {
    let separator = separator.chars().next().expect("checked non-empty");
    let bytes = content.as_bytes();
    let mut tokens = Vec::new();
    let mut start = 0usize;
    while let Some(position) = content[start..].find('[') {
        let open = start + position;
        start = open + 1;
        let Some(close_offset) = content[open + 1..].find(']') else {
            break;
        };
        let close = open + 1 + close_offset;
        let inner = &content[open + 1..close];
        let segments: Vec<&str> = inner.split(separator).collect();
        let shaped = segments.len() >= 2
            && segments
                .iter()
                .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            && segments
                .last()
                .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()));
        let candidate = &content[open..=close];
        if shaped && candidate.len() <= max_len && bytes[open] == b'[' {
            tokens.push(candidate.to_string());
        }
    }
    tokens
}

/// Every token in the content shaped like an identifier with the given prefix
/// and separator, whether or not the mapping knows it.
///
/// Used in two directions: the generator pre-reserves these so it never
/// reuses a sequence number the document already contains, and the
/// reconciliation engine uses the same shape to find unknown identifiers in a
/// returned document.
///
/// A token is `prefix`, then one or more `separator`-separated segments of
/// ASCII letters and digits, ending in a digits-only sequence segment. The
/// shape is deliberately looser than a fresh identifier — a truncated
/// sequence still qualifies — but it ends at the sequence, so hyphenated
/// prose that merely continues an identifier is not swallowed by it.
pub fn identifier_tokens(
    content: &str,
    prefix: &str,
    separator: &str,
    max_len: usize,
) -> Vec<String> {
    let needle = format!("{prefix}{separator}");
    if separator.is_empty() || max_len == 0 {
        return Vec::new();
    }
    if prefix.is_empty() {
        return bracketed_tokens_without_prefix(content, separator, max_len);
    }
    let separator = separator.chars().next().expect("checked non-empty");
    let mut tokens = Vec::new();
    let bytes = content.as_bytes();
    let mut start = 0usize;
    while let Some(position) = content[start..].find(&needle) {
        let begin = start + position;
        // The match must start at a token boundary: the character before it
        // must not continue an identifier-ish run.
        let previous = if begin == 0 {
            None
        } else {
            Some(bytes[begin - 1])
        };
        let boundary_before = !matches!(
            previous,
            Some(byte) if byte.is_ascii_alphanumeric() || byte as char == separator
        );
        if !boundary_before {
            start = begin + needle.len();
            continue;
        }

        // Parse segments after the prefix; stop at the end of the last
        // digits-only segment.
        let mut segment_start = begin + needle.len();
        let mut index = segment_start;
        let mut last_sequence_end: Option<usize> = None;
        loop {
            if index >= bytes.len() || !bytes[index].is_ascii_alphanumeric() {
                let segment = &content[segment_start..index];
                if segment.is_empty() {
                    break;
                }
                if segment.chars().all(|c| c.is_ascii_digit()) {
                    last_sequence_end = Some(index);
                }
                if index < bytes.len() && bytes[index] as char == separator {
                    segment_start = index + 1;
                    index += 1;
                    continue;
                }
                break;
            }
            index += 1;
        }

        if let Some(sequence_end) = last_sequence_end {
            // A letter or digit directly after the sequence means the run
            // continues into something else (an embedded word, say): not a
            // standalone identifier.
            let boundary_after =
                sequence_end == bytes.len() || !(bytes[sequence_end].is_ascii_alphanumeric());
            let candidate = &content[begin..sequence_end];
            if boundary_after && candidate.len() <= max_len && !candidate.ends_with(separator) {
                // A token wrapped in brackets is reported WITH them, because
                // the bracketed form is the identifier new jobs write (TRD 1.4
                // section 40.2) and reconciliation compares tokens with the
                // stored identifiers exactly. A bare token, as older recovery
                // files hold, is reported as it stands.
                let bracketed = begin > 0
                    && bytes[begin - 1] == b'['
                    && sequence_end < bytes.len()
                    && bytes[sequence_end] == b']';
                if bracketed && candidate.len() + 2 <= max_len {
                    tokens.push(content[begin - 1..=sequence_end].to_string());
                } else {
                    tokens.push(candidate.to_string());
                }
            }
            start = sequence_end.max(begin + needle.len());
        } else {
            start = begin + needle.len();
        }
    }
    tokens.sort();
    tokens.dedup();
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_an_existing_identifier() {
        assert!(contains_identifier(
            "contact RDT-PERSON-0001 today",
            "RDT-PERSON-0001"
        ));
        assert!(!contains_identifier("nothing here", "RDT-PERSON-0001"));
    }

    #[test]
    fn the_document_tokens_are_found() {
        let tokens = identifier_tokens(
            "A RDT-PERSON-0001 and RDT-ORG-0002, plus XDT-ORG-003.",
            "RDT",
            "-",
            64,
        );
        assert_eq!(tokens, vec!["RDT-ORG-0002", "RDT-PERSON-0001"]);
    }

    /// A bracketed identifier (TRD 1.4 section 40.2) is reported with its
    /// brackets, so it compares equal to the stored placeholder; a bare one
    /// from an older recovery file is reported bare; a single bracket does not
    /// make a token bracketed.
    #[test]
    fn bracketed_tokens_keep_their_brackets_and_bare_ones_stay_bare() {
        let mut tokens = identifier_tokens(
            "A [RDT-PERSON-0001] and RDT-ORG-0002 and [RDT-ADDRESS-0003 end",
            "RDT",
            "-",
            64,
        );
        tokens.sort();
        assert_eq!(
            tokens,
            vec!["RDT-ADDRESS-0003", "RDT-ORG-0002", "[RDT-PERSON-0001]"]
        );
    }

    #[test]
    fn a_truncated_sequence_is_still_a_token() {
        let tokens = identifier_tokens("see RDT-PERSON-01", "RDT", "-", 64);
        assert_eq!(tokens, vec!["RDT-PERSON-01"]);
    }

    /// Hyphenated prose that continues an identifier must not swallow the
    /// identifier: the token ends at the sequence.
    #[test]
    fn prose_after_a_sequence_is_not_part_of_the_token() {
        let tokens = identifier_tokens("RDT-PERSON-0001-is-ready", "RDT", "-", 64);
        assert_eq!(tokens, vec!["RDT-PERSON-0001"]);
    }

    /// A category label that itself contains the separator, such as a preset
    /// label of `AU-MOBILE`, is one identifier.
    #[test]
    fn a_multi_part_category_is_one_token() {
        let tokens = identifier_tokens("RDT-AU-MOBILE-004 and RDT-CARD-NO-002", "RDT", "-", 64);
        assert_eq!(tokens, vec!["RDT-AU-MOBILE-004", "RDT-CARD-NO-002"]);
    }

    #[test]
    fn an_embedded_occurrence_inside_a_word_is_not_a_token() {
        let tokens = identifier_tokens("wordRDT-PERSON-0001 tail", "RDT", "-", 64);
        assert!(tokens.is_empty());
    }

    #[test]
    fn duplicates_are_reported_once() {
        let tokens = identifier_tokens("RDT-ORG-0001 RDT-ORG-0001", "RDT", "-", 64);
        assert_eq!(tokens, vec!["RDT-ORG-0001"]);
    }

    #[test]
    fn a_prefix_without_a_sequence_is_not_a_token() {
        let tokens = identifier_tokens("the RDT-PERSON plan", "RDT", "-", 64);
        assert!(tokens.is_empty());
    }
}
