//! HTML adapter (TRD section 33).
//!
//! HTML is parsed with `html5ever`, the parser the WHATWG specification is
//! written against. The requirement is explicit that HTML must not be
//! interpreted by scanning for angle brackets, and that is a security
//! requirement rather than a style preference: a hand-rolled scanner mis-reads
//! `<` inside an attribute value, an unclosed tag, a CDATA section, markup
//! inside a `<script>` body, and malformed nesting. In each case it can skip
//! text that a browser would render, so a value the user asked to remove would
//! survive in the output.
//!
//! Visible text, attribute values, comments and metadata are all searchable
//! locations, so a key embedded in a `<script>` block is still found.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter, UnsupportedContent};
use crate::models::DocumentLocation;

/// One searchable region of the source document.
#[derive(Debug, Clone)]
struct Run {
    /// Byte offset of the first byte of `content` in the source.
    start: usize,
    /// Byte offset just past the last byte of `content`.
    end: usize,
    content: String,
    kind: &'static str,
}

/// Adapter for `.html` and `.htm` files.
pub struct HtmlAdapter {
    path: PathBuf,
    text: String,
    sanitize_scripts: bool,
    sanitize_comments: bool,
    /// `(original start, length change)` of every run rewritten since open.
    /// A segment id is a start offset in the text as opened, so a later run
    /// is found by adding the changes made before it.
    shifts: Vec<(usize, isize)>,
}

impl HtmlAdapter {
    /// Build an adapter for `path`.
    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            text: String::new(),
            sanitize_scripts: false,
            sanitize_comments: false,
            shifts: Vec::new(),
        })
    }

    /// Ask for script and style bodies to be removed as well as redacted.
    ///
    /// Off by default: removing an element changes the document, which is a
    /// bigger step than replacing a value, so it is opt-in.
    pub fn with_script_sanitisation(mut self, enabled: bool) -> Self {
        self.sanitize_scripts = enabled;
        self
    }

    /// Ask for comment elements to be removed as well as redacted.
    pub fn with_comment_sanitisation(mut self, enabled: bool) -> Self {
        self.sanitize_comments = enabled;
        self
    }

    /// Parse the document and return every searchable region.
    ///
    /// Uses the `html5ever` tokeniser rather than a DOM, because the adapter
    /// needs each region's exact byte span in the source to replace it later.
    /// A DOM discards those positions.
    fn collect(text: &str) -> Vec<Run> {
        Self::collect_checked(text).0
    }

    /// The runs, and whether every span was located in the source.
    fn collect_checked(text: &str) -> (Vec<Run>, bool) {
        let sink = SpanSink::new(text);
        // `BufferQueue::push_back` uses interior mutability (tendril), so the
        // binding itself does not need to be mutable.
        let queue = BufferQueue::default();
        queue.push_back(text.into());

        let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
        let _ = tokenizer.feed(&queue);

        // `end` flushes the pending token, which is where a trailing text run
        // or an unterminated tag is reported.
        tokenizer.end();

        let located = !tokenizer.sink.desync.into_inner();
        let runs = tokenizer
            .sink
            .runs
            .into_inner()
            .into_iter()
            .filter(|run| !run.content.trim().is_empty())
            .collect();
        (runs, located)
    }
}

/// Records the source span of every token the tokeniser emits.
///
/// `TokenSink::process_token` takes `&self`, so the accumulated state lives
/// behind `RefCell`. The tokeniser is single-threaded, so this cannot be
/// observed from two places at once.
///
/// The sink holds the source text because token spans are recovered by reading
/// the original bytes, not by reconstructing them from the token. The tokeniser
/// does not report the original spelling of a tag, and a reconstruction would
/// have to guess whether an attribute was quoted, single-quoted or bare —
/// getting that wrong shifts every later offset and makes a replacement land on
/// the wrong bytes.
struct SpanSink<'a> {
    source: &'a str,
    runs: RefCell<Vec<Run>>,
    /// Byte offset of the next unconsumed byte in the source.
    offset: RefCell<usize>,
    in_raw_text: RefCell<bool>,
    /// The last run is a text node still open to the next character token:
    /// the tokeniser splits one node at every character reference.
    text_open: RefCell<bool>,
    /// A span could not be located in the source. The document is then
    /// refused, because a replacement could land on the wrong bytes (TRD 37.5).
    desync: RefCell<bool>,
}

impl<'a> SpanSink<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            runs: RefCell::new(Vec::new()),
            offset: RefCell::new(0),
            in_raw_text: RefCell::new(false),
            text_open: RefCell::new(false),
            desync: RefCell::new(false),
        }
    }

    fn push(&self, run: Run) {
        self.runs.borrow_mut().push(run);
    }

    fn position(&self) -> usize {
        *self.offset.borrow()
    }

    fn advance_to(&self, position: usize) {
        *self.offset.borrow_mut() = position;
    }

    /// Skip the source text that decodes to `decoded`, starting at the
    /// current offset, and return its byte range.
    ///
    /// The decoded text is not the source: a character reference (`&amp;`) and
    /// a CRLF line ending are shorter once decoded, so the extent is found by
    /// walking the source alongside the decoded text (TRD 37.5).
    fn take_text_node(&self, decoded: &str, entities: bool) -> (usize, usize) {
        let start = self.position();
        let end = match source_extent(self.source, start, decoded, entities) {
            Some(end) => end,
            None => {
                *self.desync.borrow_mut() = true;
                (start + decoded.len()).min(self.source.len())
            }
        };
        self.advance_to(end);
        (start, end)
    }

    /// Skip a tag that starts at or after the current offset.
    ///
    /// Returns the tag's byte range, located by scanning the source for the
    /// closing `>`. Quoted attribute values are skipped so a `>` inside one
    /// does not end the tag early, which is the same rule the tokeniser uses.
    fn take_tag(&self) -> Option<(usize, usize)> {
        let bytes = self.source.as_bytes();
        let start = self.position();

        // A tag always begins with `<`, but the offset can sit on whitespace
        // the tokeniser skipped between tokens.
        let mut cursor = start;
        while cursor < bytes.len() && bytes[cursor] != b'<' {
            cursor += 1;
        }
        if cursor >= bytes.len() {
            return None;
        }

        let tag_start = cursor;
        cursor += 1;

        let mut quote: Option<u8> = None;
        while cursor < bytes.len() {
            let byte = bytes[cursor];
            match quote {
                Some(delimiter) => {
                    if byte == delimiter {
                        quote = None;
                    }
                }
                None => match byte {
                    b'"' | b'\'' => quote = Some(byte),
                    b'>' => {
                        let end = cursor + 1;
                        self.advance_to(end);
                        return Some((tag_start, end));
                    }
                    _ => {}
                },
            }
            cursor += 1;
        }

        // An unterminated tag runs to the end of the document.
        self.advance_to(bytes.len());
        Some((tag_start, bytes.len()))
    }
}

impl TokenSink for SpanSink<'_> {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        match token {
            Token::CharacterTokens(chunk) => {
                // A script or style body is not rendered, but it is still a
                // place a secret can hide, so it stays searchable. Its body is
                // raw text: character references are not decoded there.
                let raw = *self.in_raw_text.borrow();
                let kind = if raw { "script" } else { "text" };
                let content = chunk.to_string();
                let (start, end) = self.take_text_node(&content, !raw);

                // One text node arrives in several tokens, split at each
                // character reference; it is one searchable run.
                let mut runs = self.runs.borrow_mut();
                let joined = *self.text_open.borrow()
                    && runs
                        .last()
                        .is_some_and(|last| last.kind == kind && last.end == start);
                if joined {
                    let last = runs.last_mut().expect("checked above");
                    last.content.push_str(&content);
                    last.end = end;
                } else {
                    runs.push(Run {
                        start,
                        end,
                        content,
                        kind,
                    });
                }
                *self.text_open.borrow_mut() = true;
            }

            Token::TagToken(tag) => {
                *self.text_open.borrow_mut() = false;
                let Some((start, end)) = self.take_tag() else {
                    return TokenSinkResult::Continue;
                };

                self.record_attributes(&tag, start, end);
                self.track_raw_text(&tag);
            }

            Token::CommentToken(comment) => {
                *self.text_open.borrow_mut() = false;
                // The comment's body sits between `<!--` and `-->`. Both are
                // found by reading the source, so a comment containing `>` or a
                // stray `--` cannot shift the span.
                let start = self.position();
                let bytes = self.source.as_bytes();
                let body_start = start + 4;
                // F27: the body ends where its closing marker is, not after its
                // decoded length, which CRLF shortens.
                let (body_end, close) = comment_close(self.source, start);

                if body_start <= body_end && body_end <= bytes.len() {
                    let content = comment.to_string();
                    if !content.trim().is_empty() {
                        self.push(Run {
                            start: body_start,
                            end: body_end,
                            content,
                            kind: "comment",
                        });
                    }
                }

                self.advance_to(close);
            }

            Token::DoctypeToken(_) => {
                *self.text_open.borrow_mut() = false;
                // Located by reading the source, so a long public identifier
                // cannot shift the offsets that follow it.
                let start = self.position();
                let close = self.source[start..]
                    .find('>')
                    .map(|offset| start + offset + 1)
                    .unwrap_or(self.source.len());
                self.advance_to(close);
            }

            Token::NullCharacterToken => {
                *self.text_open.borrow_mut() = false;
                let position = self.position();
                self.advance_to(position + 1);
            }

            Token::ParseError(_) => {
                // A parse error does not consume input. The tokeniser recovers
                // and continues, which is what a browser does.
            }

            Token::EOFToken => {}
        }

        TokenSinkResult::Continue
    }
}

impl SpanSink<'_> {
    /// Record the value of every attribute that can carry user data.
    ///
    /// The value's position is found by searching the tag's own source text,
    /// so quoting style does not matter.
    fn record_attributes(&self, tag: &Tag, tag_start: usize, tag_end: usize) {
        let tag_source = &self.source[tag_start..tag_end];

        for attribute in &tag.attrs {
            let value = attribute.value.to_string();
            if value.trim().is_empty() {
                continue;
            }

            let name = attribute.name.local.to_string();

            // Locate `name` then the `=` then the value inside the tag source.
            // A value that cannot be located is not skipped silently: it
            // could hold a match, so the document is refused (TRD 37.5).
            let Some(name_at) = find_attribute_name(tag_source, &name) else {
                *self.desync.borrow_mut() = true;
                continue;
            };
            let after_name = name_at + name.len();
            let Some(eq_at) = tag_source[after_name..].find('=') else {
                *self.desync.borrow_mut() = true;
                continue;
            };
            let mut value_at = after_name + eq_at + 1;
            while value_at < tag_source.len()
                && tag_source.as_bytes()[value_at].is_ascii_whitespace()
            {
                value_at += 1;
            }

            // Step over an opening quote if the value is quoted.
            let quoted = matches!(
                tag_source.as_bytes().get(value_at),
                Some(b'"') | Some(b'\'')
            );
            if quoted {
                value_at += 1;
            }

            let Some(value_end) = source_extent(tag_source, value_at, &value, true) else {
                *self.desync.borrow_mut() = true;
                continue;
            };

            self.push(Run {
                start: tag_start + value_at,
                end: tag_start + value_end,
                content: value.clone(),
                kind: attribute_kind(&name),
            });
        }
    }

    /// Track whether the following character data is raw text.
    fn track_raw_text(&self, tag: &Tag) {
        // `Tag::name` is already the local name, so there is no `.local` step.
        let name: &str = tag.name.as_ref();
        let is_raw = name.eq_ignore_ascii_case("script") || name.eq_ignore_ascii_case("style");
        if !is_raw {
            return;
        }

        match tag.kind {
            TagKind::EndTag => *self.in_raw_text.borrow_mut() = false,
            TagKind::StartTag => *self.in_raw_text.borrow_mut() = true,
        }
    }
}

/// Encode decoded text for the place it is written back to. Script, style
/// and comment bodies are raw text and are written as they are.
fn encode_for(kind: &str, text: &str) -> String {
    let attribute = !matches!(kind, "text" | "script" | "comment");
    if matches!(kind, "script" | "comment") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\'' if attribute => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// The source byte offset where `decoded` ends when it is read from `start`,
/// or `None` when the source does not decode to it (TRD 37.5).
///
/// Follows the tokeniser's own decoding: character references (named from
/// `html5ever`'s table, decimal and hexadecimal) when `entities` is set, CRLF
/// and CR line endings normalised to LF, and NUL read as U+FFFD.
fn source_extent(source: &str, start: usize, decoded: &str, entities: bool) -> Option<usize> {
    let bytes = source.as_bytes();
    let wanted: Vec<char> = decoded.chars().collect();
    let mut position = start;
    let mut index = 0usize;
    while index < wanted.len() {
        let character = wanted[index];
        if entities && bytes.get(position) == Some(&b'&') {
            if let Some((length, consumed)) = reference_at(&source[position..], &wanted[index..]) {
                position += length;
                index += consumed;
                continue;
            }
        }
        if character == '\n' && source[position..].starts_with("\r\n") {
            position += 2;
        } else if character == '\n' && bytes.get(position) == Some(&b'\r') {
            position += 1;
        } else {
            let found = source.get(position..)?.chars().next()?;
            if found == character || (found == '\0' && character == '\u{FFFD}') {
                position += found.len_utf8();
            } else {
                return None;
            }
        }
        index += 1;
    }
    Some(position)
}

/// A character reference at the start of `source` that decodes to the start
/// of `wanted`: its source length and how many decoded characters it gave.
fn reference_at(source: &str, wanted: &[char]) -> Option<(usize, usize)> {
    let bytes = source.as_bytes();
    let first = *wanted.first()?;
    if bytes.get(1) == Some(&b'#') {
        let hex = matches!(bytes.get(2), Some(b'x') | Some(b'X'));
        let digits = if hex { 3 } else { 2 };
        let mut end = digits;
        while end < bytes.len()
            && if hex {
                bytes[end].is_ascii_hexdigit()
            } else {
                bytes[end].is_ascii_digit()
            }
        {
            end += 1;
        }
        if end == digits {
            return None;
        }
        let number = u32::from_str_radix(&source[digits..end], if hex { 16 } else { 10 }).ok();
        if bytes.get(end) == Some(&b';') {
            end += 1;
        }
        // An out-of-range or C1 number decodes to a replacement the
        // tokeniser chooses; any one character is accepted for it.
        let exact = number.and_then(char::from_u32) == Some(first);
        let replaced = number
            .is_none_or(|n| n == 0 || (0x80..=0x9F).contains(&n) || char::from_u32(n).is_none());
        return (exact || replaced).then_some((end, 1));
    }
    // Named: the longest name in the table, as the tokeniser matches it.
    let mut best = None;
    let mut end = 1usize;
    while end < bytes.len()
        && end <= 40
        && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b';')
    {
        end += 1;
        if let Some(&(one, two)) = html5ever::data::NAMED_ENTITIES.get(&source[1..end]) {
            if one != 0 {
                best = Some((end, one, two));
            }
        }
        if bytes[end - 1] == b';' {
            break;
        }
    }
    let (length, one, two) = best?;
    if char::from_u32(one)? != first {
        return None;
    }
    if two == 0 {
        return Some((length, 1));
    }
    (wanted.get(1) == char::from_u32(two).as_ref()).then_some((length, 2))
}

/// Find an attribute name inside a tag's source text.
///
/// The match must start at a name boundary, so `id` is not found inside
/// `data-id`.
fn find_attribute_name(tag_source: &str, name: &str) -> Option<usize> {
    // The tokeniser lowercases attribute names; the source may not.
    let lower = tag_source.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut from = 0usize;

    while let Some(offset) = lower[from..].find(name) {
        let at = from + offset;
        let boundary_before = at == 0 || !is_name_byte(bytes[at - 1]);
        let after = at + name.len();
        let boundary_after = after >= bytes.len() || !is_name_byte(bytes[after]);

        if boundary_before && boundary_after {
            return Some(at);
        }
        from = at + 1;
    }

    None
}

/// True for a byte that can appear inside an attribute name.
fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b':'
}

/// Classify an attribute so a match report can say where it was found.
fn attribute_kind(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "href" | "src" | "action" | "formaction" | "cite" | "data" | "poster" => "url",
        "content" | "value" | "title" | "alt" | "placeholder" | "label" => "metadata",
        _ => "attribute",
    }
}

impl DocumentAdapter for HtmlAdapter {
    fn format_name(&self) -> &'static str {
        "html"
    }

    fn open(&mut self) -> Result<()> {
        self.text = std::fs::read_to_string(&self.path)?;
        self.shifts.clear();
        let lower = self.text.to_ascii_lowercase();
        if !lower.contains("<html") && !lower.contains("<!doctype") && !lower.contains("<body") {
            return Err(RedactifyError::CorruptedDocument);
        }
        // A span that cannot be located would make a replacement land on the
        // wrong bytes and leave part of a value behind (TRD 37.5): fail closed.
        if !Self::collect_checked(&self.text).1 {
            return Err(RedactifyError::CorruptedDocument);
        }
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        Self::collect(&self.text)
            .into_iter()
            .map(|run| ContentSegment {
                segment_id: format!("h{}", run.start),
                content: run.content,
                location: DocumentLocation::TextOffset {
                    start: run.start,
                    end: run.end,
                },
                segment_type: format!("html_{}", run.kind),
            })
            .collect()
    }

    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        let start: usize = segment_id
            .strip_prefix('h')
            .and_then(|value| value.parse().ok())
            .ok_or(RedactifyError::InvalidDocument)?;
        let original = start;
        let moved: isize = self
            .shifts
            .iter()
            .filter(|(at, _)| *at < original)
            .map(|(_, delta)| delta)
            .sum();
        let start = start
            .checked_add_signed(moved)
            .ok_or(RedactifyError::InvalidDocument)?;

        // Re-locate the run by its start offset. The end offset is taken from
        // the freshly parsed document rather than from a stored length, so a
        // replacement never lands on a stale span.
        let run = Self::collect(&self.text)
            .into_iter()
            .find(|run| run.start == start)
            .ok_or(RedactifyError::InvalidDocument)?;

        if run.end > self.text.len() || run.start > run.end {
            return Err(RedactifyError::InvalidDocument);
        }

        // The run's content is decoded text; it is written back encoded, so a
        // `<` or `&` in it (an original value a restore puts back, or text
        // that was a character reference) cannot become markup (TRD 37.5).
        let mut encoded = encode_for(run.kind, new_content);
        // The tokeniser read CRLF as LF; a run that used CRLF keeps it.
        if self.text[run.start..run.end].contains("\r\n") && !encoded.contains('\r') {
            encoded = encoded.replace('\n', "\r\n");
        }
        let mut rebuilt = String::with_capacity(self.text.len());
        rebuilt.push_str(&self.text[..run.start]);
        rebuilt.push_str(&encoded);
        rebuilt.push_str(&self.text[run.end..]);
        self.shifts.push((
            original,
            encoded.len() as isize - (run.end - run.start) as isize,
        ));
        self.text = rebuilt;
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        if self.sanitize_comments {
            self.text = remove_comments(&self.text);
        }
        if self.sanitize_scripts {
            for tag in ["script", "style"] {
                loop {
                    let lower = self.text.to_ascii_lowercase();
                    let Some(open) = lower.find(&format!("<{tag}")) else {
                        break;
                    };
                    let Some(close) = lower[open..].find(&format!("</{tag}>")) else {
                        break;
                    };
                    self.text
                        .replace_range(open..open + close + tag.len() + 3, "");
                }
            }
        }
        Ok(())
    }

    /// The document-level attributes no text node carries: `<meta>` values
    /// survive sanitisation and are a real place a value hides when the body
    /// text is clean (TRD section 69, input (2)). `<title>` is a text node and
    /// is already covered by the segments.
    fn metadata_fields(&self) -> Vec<String> {
        let mut values = Vec::new();
        let lower = self.text.to_ascii_lowercase();
        let mut cursor = 0usize;
        while let Some(found) = lower[cursor..].find("<meta") {
            let tag_start = cursor + found;
            let Some(tag_end) = lower[tag_start..].find('>') else {
                break;
            };
            let tag = &self.text[tag_start..tag_start + tag_end];
            for attribute in ["content=", "value="] {
                let Some(position) = tag.to_ascii_lowercase().find(attribute) else {
                    continue;
                };
                let after = &tag[position + attribute.len()..];
                let quote = after.chars().next();
                let (open, close) = match quote {
                    Some('"') => ('"', '"'),
                    Some('\'') => ('\'', '\''),
                    _ => ('\0', '\0'),
                };
                let value = if open == '\0' {
                    after.split_whitespace().next().unwrap_or("")
                } else {
                    after
                        .strip_prefix(open)
                        .and_then(|rest| rest.find(close).map(|end| &rest[..end]))
                        .unwrap_or("")
                };
                if !value.is_empty() {
                    values.push(value.to_string());
                }
            }
            cursor = tag_start + tag_end + 1;
        }
        values
    }

    fn metadata_inspectable(&self) -> bool {
        true
    }

    /// HTML is not a container format: every byte of text the file holds is
    /// part of the parsed document the segments already cover.
    fn raw_content_inspectable(&self) -> bool {
        true
    }

    /// C30: the parser drops a repeated attribute and never yields attribute
    /// names, so the whole file text is searched as well.
    fn raw_container_bytes(&self) -> Result<Vec<Vec<u8>>> {
        Ok(vec![self.text.as_bytes().to_vec()])
    }

    fn save(&self, destination: &Path) -> Result<()> {
        super::ensure_parent_dir(destination)?;
        std::fs::write(destination, &self.text)?;
        Ok(())
    }

    fn unsupported_content(&self) -> Vec<UnsupportedContent> {
        let mut warnings = Vec::new();
        if !self.sanitize_scripts && self.text.to_ascii_lowercase().contains("<script") {
            warnings.push(UnsupportedContent::one(
                "The document contains script elements. Their text was scanned for matches, \
                 but the elements themselves were retained.",
            ));
        }
        warnings
    }
}

/// Where the comment opened by the `<!--` at `open` ends: the start of its
/// closing `-->` or `--!>`, and the byte after it. `<!-->` and `<!--->` close
/// at once, and an unclosed comment runs to the end (WHATWG HTML §13.2.5.43).
fn comment_close(text: &str, open: usize) -> (usize, usize) {
    let body = open + 4;
    if text[body.min(text.len())..].starts_with('>') {
        return (body, body + 1);
    }
    if text[body.min(text.len())..].starts_with("->") {
        return (body, body + 2);
    }
    let rest = &text[body.min(text.len())..];
    let plain = rest.find("-->").map(|at| (at, 3));
    let bang = rest.find("--!>").map(|at| (at, 4));
    match (plain, bang) {
        (Some(a), Some(b)) => {
            let (at, len) = if a.0 <= b.0 { a } else { b };
            (body + at, body + at + len)
        }
        (Some((at, len)), None) | (None, Some((at, len))) => (body + at, body + at + len),
        (None, None) => (text.len(), text.len()),
    }
}

/// `text` without its comments. A `-->` outside a comment is prose and stays.
fn remove_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(offset) = text[from..].find("<!--") {
        let open = from + offset;
        out.push_str(&text[from..open]);
        from = comment_close(text, open).1;
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_text_and_attributes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.html");
        std::fs::write(
            &path,
            "<html><body><p>SSN: 123-45-6789</p><div data-secret=\"key123\">x</div></body></html>",
        )
        .unwrap();

        let mut adapter = HtmlAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let segments = adapter.segments();
        assert!(segments.iter().any(|s| s.content.contains("123-45-6789")));
        assert!(segments.iter().any(|s| s.content == "key123"));
    }

    #[test]
    fn structure_survives_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.html");
        std::fs::write(
            &path,
            "<html><body><h1>Welcome</h1><p>SSN: 123-45-6789</p></body></html>",
        )
        .unwrap();

        let mut adapter = HtmlAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let target = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains("123-45-6789"))
            .unwrap();
        adapter
            .replace_segment(&target.segment_id, "\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}")
            .unwrap();

        let out = dir.path().join("b.html");
        adapter.save(&out).unwrap();
        let written = std::fs::read_to_string(&out).unwrap();
        assert!(written.contains("<h1>Welcome</h1>"));
        assert!(!written.contains("123-45-6789"));
    }

    /// DEF-15 (TRD 37.5): an entity in a text run must neither shift the run's
    /// span nor be written back decoded, or markup changes and text is lost.
    #[test]
    fn an_entity_in_a_text_run_survives_replacement_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.html");
        std::fs::write(
            &path,
            "<html><body><p>A &amp; B &lt;i&gt; SSN 123-45-6789</p><p>tail</p></body></html>",
        )
        .unwrap();
        let mut adapter = HtmlAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let target = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains("123-45-6789"))
            .unwrap();
        let replaced = target.content.replace("123-45-6789", "[RDT-SSN-0001]");
        adapter
            .replace_segment(&target.segment_id, &replaced)
            .unwrap();
        let out = dir.path().join("b.html");
        adapter.save(&out).unwrap();
        let written = std::fs::read_to_string(&out).unwrap();
        assert_eq!(
            written,
            "<html><body><p>A &amp; B &lt;i&gt; SSN [RDT-SSN-0001]</p><p>tail</p></body></html>"
        );
    }

    fn replace_in(html: &str, find: &str, with: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.html");
        std::fs::write(&path, html).unwrap();
        let mut adapter = HtmlAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let target = adapter
            .segments()
            .into_iter()
            .find(|s| s.content.contains(find))
            .unwrap();
        adapter
            .replace_segment(&target.segment_id, &target.content.replace(find, with))
            .unwrap();
        let out = dir.path().join("b.html");
        adapter.save(&out).unwrap();
        std::fs::read_to_string(&out).unwrap()
    }

    /// TRD 37.5: CRLF is read as LF by the tokeniser; the span must still cover
    /// the whole value.
    #[test]
    fn crlf_line_endings_do_not_shift_a_span() {
        let out = replace_in(
            "<html><body><p>one\r\ntwo\r\nSSN 123-45-6789</p></body></html>",
            "123-45-6789",
            "[RDT-SSN-0001]",
        );
        assert_eq!(
            out,
            "<html><body><p>one\r\ntwo\r\nSSN [RDT-SSN-0001]</p></body></html>"
        );
    }

    /// TRD 37.5: an upper-case attribute name is found (the tokeniser lowercases
    /// it), and an entity inside the value does not shift its span.
    #[test]
    fn an_upper_case_attribute_with_an_entity_is_replaced_exactly() {
        let out = replace_in(
            "<html><body><div DATA-SECRET=\"a&amp;b key123\">x</div></body></html>",
            "key123",
            "[RDT-KEY-0001]",
        );
        assert_eq!(
            out,
            "<html><body><div DATA-SECRET=\"a&amp;b [RDT-KEY-0001]\">x</div></body></html>"
        );
    }

    /// TRD 37.5: a restored value is written encoded, so it cannot become markup.
    #[test]
    fn a_restored_value_with_markup_characters_is_encoded() {
        let out = replace_in(
            "<html><body><p>Hi [RDT-NAME-0001]</p></body></html>",
            "[RDT-NAME-0001]",
            "<b>A & B</b>",
        );
        assert_eq!(
            out,
            "<html><body><p>Hi &lt;b&gt;A &amp; B&lt;/b&gt;</p></body></html>"
        );
        let reopened = content_of(&out);
        assert!(
            reopened.contains("Hi <b>A & B</b>"),
            "the decoded text is the value"
        );
    }

    /// Collect the searchable content of a document held in memory.
    fn content_of(html: &str) -> String {
        HtmlAdapter::collect(html)
            .into_iter()
            .map(|run| run.content)
            .collect::<Vec<_>>()
            .join("\u{1}")
    }

    #[test]
    fn a_greater_than_sign_inside_an_attribute_does_not_hide_the_text() {
        // A scanner that looks for the next `>` ends the tag early here, so the
        // rest of the document is read as markup and the secret is skipped.
        let html = r#"<html><body><p title="a > b">SSN: 123-45-6789</p></body></html>"#;
        let content = content_of(html);

        assert!(
            content.contains("123-45-6789"),
            "text after a `>` inside an attribute must still be found"
        );
    }

    #[test]
    fn a_less_than_sign_in_text_does_not_hide_later_text() {
        // A browser renders `5 < 10` as text. A scanner treats `<` as a tag
        // start and swallows the following content.
        let html = "<html><body><p>5 < 10 and SSN: 123-45-6789</p></body></html>";
        let content = content_of(html);

        assert!(
            content.contains("123-45-6789"),
            "text after a stray `<` must still be found"
        );
    }

    #[test]
    fn markup_inside_a_script_body_is_treated_as_text() {
        // The script body is raw text. A scanner that tokenises every `<` will
        // treat `<` inside the script as a tag and lose the assignment.
        let html = r#"<html><body><script>var t = "a < b"; var key = "sk_test_ALPHA";</script></body></html>"#;
        let content = content_of(html);

        assert!(
            content.contains("sk_test_ALPHA"),
            "a value inside a script body must still be found"
        );
    }

    #[test]
    fn an_unclosed_tag_does_not_swallow_the_rest_of_the_document() {
        // Malformed input must not cause the tail of the document to vanish.
        let html = "<html><body><p>SSN: 123-45-6789<div>tail</body></html>";
        let content = content_of(html);

        assert!(content.contains("123-45-6789"));
    }

    #[test]
    fn an_unquoted_attribute_value_is_found() {
        // `<input value=secret>` is valid HTML. A scanner looking only for
        // `name="value"` misses it entirely.
        let html = "<html><body><input value=sk_test_UNQUOTED></body></html>";
        let content = content_of(html);

        assert!(
            content.contains("sk_test_UNQUOTED"),
            "an unquoted attribute value must be found"
        );
    }

    #[test]
    fn a_single_quoted_attribute_value_is_found() {
        let html = "<html><body><a href='https://x.invalid/secret-token'>x</a></body></html>";
        let content = content_of(html);

        assert!(content.contains("secret-token"));
    }

    #[test]
    fn a_comment_body_is_found() {
        let html = "<html><body><!-- SSN: 123-45-6789 --><p>x</p></body></html>";
        let content = content_of(html);

        assert!(content.contains("123-45-6789"));
    }

    /// F27: in a CRLF file the span must cover the whole comment body, not its
    /// shorter decoded length.
    #[test]
    fn a_crlf_comment_span_covers_the_whole_body() {
        let html = "<html><body><!-- a\r\nb\r\nSSN 123-45-6789 --><p>x</p></body></html>";
        let runs = HtmlAdapter::collect(html);
        let run = runs
            .iter()
            .find(|run| run.kind == "comment")
            .expect("comment run");
        assert_eq!(&html[run.start..run.end], " a\r\nb\r\nSSN 123-45-6789 ");
    }

    /// F10: every comment goes, even after a stray `-->` in prose or one that
    /// ends with `--!>`.
    #[test]
    fn every_comment_is_removed() {
        let html = "<p>a --> b</p><!-- one --><p>c</p><!-- two --!><p>d</p><!-->e";
        assert_eq!(remove_comments(html), "<p>a --> b</p><p>c</p><p>d</p>e");
    }

    #[test]
    fn a_cdata_section_does_not_swallow_the_document() {
        let html = "<html><body><![CDATA[ not markup ]]>SSN: 123-45-6789</body></html>";
        let content = content_of(html);

        assert!(content.contains("123-45-6789"));
    }

    #[test]
    fn a_self_closing_tag_is_measured_correctly() {
        // If the `/` is not counted, every offset after this tag is wrong and a
        // replacement lands on the wrong bytes.
        let html = "<html><body><img src=\"a.png\" /><p>SSN: 123-45-6789</p></body></html>";
        let runs = HtmlAdapter::collect(html);
        let run = runs
            .iter()
            .find(|run| run.content.contains("123-45-6789"))
            .expect("the text must be found");

        assert_eq!(&html[run.start..run.end], "SSN: 123-45-6789");
    }

    #[test]
    fn every_run_span_indexes_its_own_text() {
        // The whole replacement mechanism depends on this holding for every
        // run, including the ones after a doctype, a comment and a script.
        let html = concat!(
            "<!DOCTYPE html>\n",
            "<html lang=\"en\">\n",
            "<head><title>Report</title><!-- note --></head>\n",
            "<body><script>var x = 1;</script>\n",
            "<p class=\"a\">SSN: 123-45-6789</p>\n",
            "<img src=\"a.png\" />\n",
            "</body></html>\n"
        );

        for run in HtmlAdapter::collect(html) {
            assert!(
                run.end <= html.len() && run.start <= run.end,
                "span {:?}..{:?} is outside the document",
                run.start,
                run.end
            );
            assert_eq!(
                &html[run.start..run.end],
                run.content,
                "the span must index exactly the recorded content"
            );
        }
    }

    #[test]
    fn a_doctype_does_not_shift_later_offsets() {
        let with_doctype = "<!DOCTYPE html><html><body><p>SSN: 123-45-6789</p></body></html>";
        let run = HtmlAdapter::collect(with_doctype)
            .into_iter()
            .find(|run| run.content.contains("123-45-6789"))
            .expect("the text must be found");

        assert_eq!(&with_doctype[run.start..run.end], "SSN: 123-45-6789");
    }
}
