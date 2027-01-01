//! Markdown adapter (TRD section 28).
//!
//! Markdown processing distinguishes prose, fenced and inline code, link and
//! image targets, and YAML front matter. Code and URLs are left alone by
//! default: redacting inside a code fence usually breaks the document rather
//! than protecting it, and a URL is more often a destination than a secret.
//!
//! Both are opt-in through [`MarkdownOptions`], because the requirement is that
//! configuration decides whether they are included (TRD section 28).

use std::path::{Path, PathBuf};

use crate::error::{RedactifyError, Result};
use crate::formats::traits::{ContentSegment, DocumentAdapter};
use crate::models::DocumentLocation;

/// What the Markdown adapter searches.
///
/// Off by default: including these changes the meaning of the document
/// for a reader, so the choice belongs to the user.
#[derive(Debug, Clone, Copy, Default)]
pub struct MarkdownOptions {
    /// Search inside fenced (```) and inline (`code`) code.
    pub redact_code: bool,
    /// Search link and image targets, and bare URLs.
    pub redact_urls: bool,
    /// Search a leading YAML front-matter block.
    pub redact_front_matter: bool,
}

/// Adapter for `.md` and `.markdown` files.
pub struct MarkdownAdapter {
    path: PathBuf,
    lines: Vec<String>,
    options: MarkdownOptions,
    /// `(line, original offset, length change)` of every span rewritten since
    /// open, so a later span on the same line is still found by its id.
    shifts: Vec<(usize, usize, isize)>,
}

/// Where a run of text sits in the document, and what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Prose,
    /// A fenced block, an inline span, or an indented code block.
    Code,
    /// A link or image target, or a bare URL.
    Url,
    /// A leading YAML front-matter block.
    FrontMatter,
}

impl MarkdownAdapter {
    /// Build an adapter for `path`, using the default options.
    pub fn new(path: &Path) -> Result<Self> {
        Self::with_options(path, MarkdownOptions::default())
    }

    /// Build an adapter that searches the regions named in `options`.
    pub fn with_options(path: &Path, options: MarkdownOptions) -> Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            lines: Vec::new(),
            shifts: Vec::new(),
            options,
        })
    }

    /// The number of leading lines that form a YAML front-matter block.
    ///
    /// Front matter opens with `---` on the first line and closes with `---` or
    /// `...`. Only a block at the very start of the document counts, because
    /// `---` elsewhere is a thematic break or a setext heading.
    fn front_matter_end(&self) -> Option<usize> {
        if self.lines.first().map(|line| line.trim()) != Some("---") {
            return None;
        }

        for (index, line) in self.lines.iter().enumerate().skip(1) {
            let trimmed = line.trim();
            if trimmed == "---" || trimmed == "..." {
                return Some(index + 1);
            }
        }

        // No closing line: the `---` is a thematic break, not front matter
        // that would hide the whole document from the rules (F48).
        None
    }

    /// Classify each line, so the caller knows what may be searched.
    fn regions(&self) -> Vec<Region> {
        let front_matter = self.front_matter_end();
        let mut regions = Vec::with_capacity(self.lines.len());
        // The open fence's character and length (F43).
        let mut fence: Option<(u8, usize)> = None;
        let mut in_list = false;
        let mut after_blank = true;
        let mut in_indented_code = false;

        for (index, line) in self.lines.iter().enumerate() {
            if front_matter.is_some_and(|end| index < end) {
                regions.push(Region::FrontMatter);
                continue;
            }

            // CommonMark: only a fence of the same character, at least as
            // long and with nothing after it, closes the block (F43).
            match (fence, fence_of(line)) {
                (None, Some(open)) => fence = Some((open.0, open.1)),
                (Some((ch, len)), Some((c, l, rest_empty)))
                    if c == ch && l >= len && rest_empty =>
                {
                    fence = None;
                }
                (None, None) => {}
                (Some(_), _) => {
                    regions.push(Region::Code);
                    continue;
                }
            }
            if fence_of(line).is_some() {
                regions.push(Region::Code);
                continue;
            }

            // CommonMark: an indented code block cannot interrupt a paragraph
            // and does not exist inside a list item, whose indented lines are
            // the item's own content (F2).
            let blank = line.trim().is_empty();
            if is_indented_code(line) && !in_list && (after_blank || in_indented_code) {
                in_indented_code = true;
                regions.push(Region::Code);
                continue;
            }
            if !blank && !line.starts_with([' ', '\t']) {
                in_list = is_list_item(line);
            }
            after_blank = blank;
            in_indented_code = in_indented_code && blank;
            regions.push(Region::Prose);
        }

        regions
    }

    /// The searchable spans of one line, as `(start, end, region)`.
    ///
    /// A prose line is split around inline code spans and link targets, so a
    /// value inside `` `code` `` or `](target)` is not searched unless the
    /// matching option is on.
    ///
    /// Every offset used here is a byte index taken from `char_indices`, so a
    /// multi-byte character cannot put the cursor mid-character. Slicing a
    /// `&str` at a byte offset that is not a character boundary panics, and a
    /// document is free to contain any character.
    fn spans_of_line(&self, line: &str, region: Region) -> Vec<(usize, usize, Region)> {
        if region != Region::Prose {
            return vec![(0, line.len(), region)];
        }

        let bytes = line.as_bytes();
        let mut spans = Vec::new();
        let mut cursor = 0usize;
        let mut prose_start = 0usize;

        // Character boundaries, so every index below is a valid slice point.
        let boundaries: Vec<usize> = line.char_indices().map(|(index, _)| index).collect();

        while cursor < bytes.len() {
            // A marker only counts at a character boundary.
            if !boundaries.contains(&cursor) {
                cursor += 1;
                continue;
            }

            // An inline code span is delimited by a run of backticks.
            if bytes[cursor] == b'`' {
                let ticks = bytes[cursor..].iter().take_while(|b| **b == b'`').count();
                // CommonMark: closed only by a run of exactly as many
                // backticks, not by part of a longer run (F62).
                if let Some(close) = matching_run(&line[cursor + ticks..], ticks) {
                    let end = cursor + ticks + close + ticks;
                    if prose_start < cursor {
                        spans.push((prose_start, cursor, Region::Prose));
                    }
                    spans.push((cursor, end, Region::Code));
                    cursor = end;
                    prose_start = cursor;
                    continue;
                }
            }

            // A link or image target is the part inside the trailing `(...)`.
            if bytes[cursor] == b']' && bytes.get(cursor + 1) == Some(&b'(') {
                if let Some(close) = line[cursor + 2..].find(')') {
                    let end = cursor + 2 + close + 1;
                    if prose_start < cursor {
                        spans.push((prose_start, cursor, Region::Prose));
                    }
                    spans.push((cursor + 2, end - 1, Region::Url));
                    cursor = end;
                    prose_start = cursor;
                    continue;
                }
            }

            // A bare URL.
            if line[cursor..].starts_with("http://") || line[cursor..].starts_with("https://") {
                let end = line[cursor..]
                    .find(|character: char| character.is_whitespace() || character == ')')
                    .map(|offset| cursor + offset)
                    .unwrap_or(line.len());
                if prose_start < cursor {
                    spans.push((prose_start, cursor, Region::Prose));
                }
                spans.push((cursor, end, Region::Url));
                cursor = end;
                prose_start = cursor;
                continue;
            }

            // Advance to the next character, not the next byte.
            cursor += line[cursor..].chars().next().map_or(1, char::len_utf8);
        }

        if prose_start < line.len() {
            spans.push((prose_start, line.len(), Region::Prose));
        }

        spans
    }

    /// True when a region should be searched.
    fn is_searchable(&self, region: Region) -> bool {
        match region {
            Region::Prose => true,
            Region::Code => self.options.redact_code,
            Region::Url => self.options.redact_urls,
            Region::FrontMatter => self.options.redact_front_matter,
        }
    }
}

/// The offset of the first backtick run of exactly `ticks` in `text`.
fn matching_run(text: &str, ticks: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'`' {
            let run = bytes[index..].iter().take_while(|b| **b == b'`').count();
            if run == ticks {
                return Some(index);
            }
            index += run;
        } else {
            index += 1;
        }
    }
    None
}

/// A fence line's character, run length and whether nothing follows the run,
/// or `None` when the line is not a fence (CommonMark 4.5). Its info string,
/// if any, is code like the block it opens (F63).
fn fence_of(line: &str) -> Option<(u8, usize, bool)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let ch = *rest.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let run = rest.bytes().take_while(|b| *b == ch).count();
    let info = &rest[run..];
    if run < 3 || (ch == b'`' && info.contains('`')) {
        return None;
    }
    Some((ch, run, info.trim().is_empty()))
}

/// True when a line starts an unordered or ordered list item.
fn is_list_item(line: &str) -> bool {
    let trimmed = line.trim_start();
    if ["- ", "* ", "+ "]
        .iter()
        .any(|marker| trimmed.starts_with(marker))
    {
        return true;
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && (trimmed[digits..].starts_with(". ") || trimmed[digits..].starts_with(") "))
}

/// True when a line is indented enough to be code (four spaces or a tab);
/// `regions` decides whether the context makes it code.
fn is_indented_code(line: &str) -> bool {
    !line.trim().is_empty() && (line.starts_with("    ") || line.starts_with('\t'))
}

impl DocumentAdapter for MarkdownAdapter {
    fn format_name(&self) -> &'static str {
        "markdown"
    }

    fn open(&mut self) -> Result<()> {
        let text = std::fs::read_to_string(&self.path)?;
        self.lines = text.split('\n').map(|line| line.to_string()).collect();
        self.shifts.clear();
        Ok(())
    }

    fn segments(&self) -> Vec<ContentSegment> {
        let regions = self.regions();
        let mut segments = Vec::new();

        for (index, line) in self.lines.iter().enumerate() {
            let region = regions.get(index).copied().unwrap_or(Region::Prose);

            if line.trim().is_empty() {
                continue;
            }

            for (start, end, span_region) in self.spans_of_line(line, region) {
                if start >= end || !self.is_searchable(span_region) {
                    continue;
                }
                let content = &line[start..end];
                if content.trim().is_empty() {
                    continue;
                }

                segments.push(ContentSegment {
                    segment_id: format!("l{index}o{start}"),
                    content: content.to_string(),
                    location: DocumentLocation::TextOffset { start, end },
                    segment_type: format!("markdown_{}", region_name(span_region)),
                });
            }
        }

        segments
    }

    fn replace_segment(&mut self, segment_id: &str, new_content: &str) -> Result<()> {
        let rest = segment_id
            .strip_prefix('l')
            .ok_or(RedactifyError::InvalidDocument)?;
        let (line_index, offset) = rest
            .split_once('o')
            .ok_or(RedactifyError::InvalidDocument)?;
        let line_index: usize = line_index
            .parse()
            .map_err(|_| RedactifyError::InvalidDocument)?;
        let original: usize = offset
            .parse()
            .map_err(|_| RedactifyError::InvalidDocument)?;
        let moved: isize = self
            .shifts
            .iter()
            .filter(|(line, at, _)| *line == line_index && *at < original)
            .map(|(_, _, delta)| delta)
            .sum();
        let offset = original
            .checked_add_signed(moved)
            .ok_or(RedactifyError::InvalidDocument)?;

        // Re-derive the span rather than trusting a stored length, so a
        // replacement always lands on the region it names.
        let line = self
            .lines
            .get(line_index)
            .ok_or(RedactifyError::InvalidDocument)?
            .clone();
        let regions = self.regions();
        let region = regions.get(line_index).copied().unwrap_or(Region::Prose);

        let span = self
            .spans_of_line(&line, region)
            .into_iter()
            .find(|(start, _, _)| *start == offset)
            .ok_or(RedactifyError::InvalidDocument)?;
        let (start, end, _) = span;

        // The engine hands back the whole rewritten segment; it replaces the span.

        let mut rebuilt = String::with_capacity(line.len() + new_content.len());
        rebuilt.push_str(&line[..start]);
        rebuilt.push_str(new_content);
        rebuilt.push_str(&line[end..]);

        self.shifts.push((
            line_index,
            original,
            new_content.len() as isize - (end - start) as isize,
        ));
        self.lines[line_index] = rebuilt;
        Ok(())
    }

    fn sanitize_metadata(&mut self) -> Result<()> {
        Ok(())
    }

    /// Markdown carries no metadata beyond the document text (front matter is
    /// a segment), so enumerating zero metadata fields is complete (TRD
    /// section 69, input (2)).
    fn metadata_inspectable(&self) -> bool {
        true
    }

    /// Markdown is not a container format, so there are no decoded objects to
    /// scan.
    fn raw_content_inspectable(&self) -> bool {
        true
    }

    fn save(&self, destination: &Path) -> Result<()> {
        super::ensure_parent_dir(destination)?;
        std::fs::write(destination, self.lines.join("\n"))?;
        Ok(())
    }
}

/// A stable name for a region, used in the segment type.
fn region_name(region: Region) -> &'static str {
    match region {
        Region::Prose => "text",
        Region::Code => "code",
        Region::Url => "url",
        Region::FrontMatter => "front_matter",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build an adapter over `text` with the given options.
    fn adapter(text: &str, options: MarkdownOptions) -> MarkdownAdapter {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        std::fs::write(&path, text).unwrap();
        let mut adapter = MarkdownAdapter::with_options(&path, options).unwrap();
        adapter.open().unwrap();
        adapter
    }

    /// The searchable content of every segment, joined for easy assertions.
    fn content(text: &str, options: MarkdownOptions) -> String {
        adapter(text, options)
            .segments()
            .into_iter()
            .map(|segment| segment.content)
            .collect::<Vec<_>>()
            .join("\u{1}")
    }

    #[test]
    fn headings_survive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        std::fs::write(&path, "# Heading\nSSN: 123-45-6789\n").unwrap();

        let mut adapter = MarkdownAdapter::new(&path).unwrap();
        adapter.open().unwrap();
        let segments = adapter.segments();
        assert!(segments.iter().any(|s| s.content.contains("# Heading")));

        let out = dir.path().join("b.md");
        adapter.save(&out).unwrap();
        assert!(std::fs::read_to_string(&out).unwrap().contains("# Heading"));
    }

    #[test]
    fn prose_is_searched_by_default() {
        let text = "SSN: 123-45-6789\n";
        assert!(content(text, MarkdownOptions::default()).contains("123-45-6789"));
    }

    #[test]
    fn a_fenced_block_is_not_searched_by_default() {
        let text = "before\n```\nSSN: 123-45-6789\n```\nafter\n";
        let found = content(text, MarkdownOptions::default());

        assert!(found.contains("before"));
        assert!(found.contains("after"));
        assert!(!found.contains("123-45-6789"));
    }

    /// Two segments on one line (prose around inline code): rewriting the
    /// first must not leave the second's offset stale.
    #[test]
    fn two_segments_on_one_line_are_both_replaced() {
        let mut md = adapter("Ana Lima `c` Ana Lima\n", MarkdownOptions::default());
        // Taken once, before any write, as the pipeline does.
        let segments = md.segments();
        assert_eq!(segments.len(), 2);
        for segment in &segments {
            let replaced = segment.content.replace("Ana Lima", "[RDT-NAME-0001]");
            md.replace_segment(&segment.segment_id, &replaced)
                .expect("replaced");
        }
        assert_eq!(md.lines[0], "[RDT-NAME-0001] `c` [RDT-NAME-0001]");
    }

    /// F48: a `---` first line with no closing line is a thematic break, not
    /// front matter swallowing the whole document.
    #[test]
    fn an_unclosed_front_matter_is_prose() {
        let found = content("---\nSSN 123-45-6789\n", MarkdownOptions::default());
        assert!(found.contains("123-45-6789"));
    }

    /// F62: a span opened by one backtick closes only on a run of exactly one.
    #[test]
    fn inline_code_closes_only_on_a_matching_run() {
        let found = content("a `SSN 123-45-6789 ``` end\n", MarkdownOptions::default());
        assert!(
            found.contains("123-45-6789"),
            "prose after a longer run was hidden"
        );
    }

    /// F43: only a fence of the same character, at least as long, closes a
    /// block, so a `~~~` inside a backtick block is still code.
    #[test]
    fn a_mismatched_fence_does_not_close_the_block() {
        let text = "```\n~~~\nSSN 123-45-6789\n```\nafter 987-65-4321\n";
        let found = content(text, MarkdownOptions::default());
        assert!(!found.contains("123-45-6789"), "code was searched as prose");
        assert!(
            found.contains("987-65-4321"),
            "prose after the block skipped"
        );
    }

    /// F63: a fence line's info string is code, searched when code is.
    #[test]
    fn a_fence_info_string_is_searched_with_code() {
        let options = MarkdownOptions {
            redact_code: true,
            ..Default::default()
        };
        assert!(content("```secret-123\nx\n```\n", options).contains("secret-123"));
    }

    /// F2: an indented line inside a list or a paragraph is prose, not code.
    #[test]
    fn indented_list_and_paragraph_lines_are_searched() {
        let text =
            "- item\n    - SSN: 123-45-6789\npara\n    SSN: 987-65-4321\n\n    code 555-55-5555\n";
        let found = content(text, MarkdownOptions::default());
        assert!(found.contains("123-45-6789"), "nested list line skipped");
        assert!(
            found.contains("987-65-4321"),
            "paragraph continuation skipped"
        );
        let block = "para\n\n    code 555-55-5555\n";
        assert!(!content(block, MarkdownOptions::default()).contains("555-55-5555"));
    }

    #[test]
    fn a_fenced_block_is_searched_when_asked() {
        let text = "```\nSSN: 123-45-6789\n```\n";
        let options = MarkdownOptions {
            redact_code: true,
            ..Default::default()
        };

        assert!(content(text, options).contains("123-45-6789"));
    }

    #[test]
    fn inline_code_is_not_searched_by_default() {
        // The previous implementation only knew about fences, so a value in an
        // inline span was treated as prose and redacted unasked.
        let text = "Use `SSN: 123-45-6789` here\n";
        let found = content(text, MarkdownOptions::default());

        assert!(found.contains("Use"));
        assert!(found.contains("here"));
        assert!(!found.contains("123-45-6789"));
    }

    #[test]
    fn inline_code_is_searched_when_asked() {
        let text = "Use `SSN: 123-45-6789` here\n";
        let options = MarkdownOptions {
            redact_code: true,
            ..Default::default()
        };

        assert!(content(text, options).contains("123-45-6789"));
    }

    #[test]
    fn an_indented_block_is_treated_as_code() {
        let text = "prose\n\n    SSN: 123-45-6789\n";
        assert!(!content(text, MarkdownOptions::default()).contains("123-45-6789"));
    }

    #[test]
    fn a_link_target_is_not_searched_by_default() {
        let text = "[click](https://x.invalid/secret-token)\n";
        let found = content(text, MarkdownOptions::default());

        assert!(found.contains("click"));
        assert!(!found.contains("secret-token"));
    }

    #[test]
    fn a_link_target_is_searched_when_asked() {
        let text = "[click](https://x.invalid/secret-token)\n";
        let options = MarkdownOptions {
            redact_urls: true,
            ..Default::default()
        };

        assert!(content(text, options).contains("secret-token"));
    }

    #[test]
    fn an_image_path_is_not_searched_by_default() {
        let text = "![diagram](assets/secret-diagram.png)\n";
        assert!(!content(text, MarkdownOptions::default()).contains("secret-diagram"));
    }

    #[test]
    fn a_bare_url_is_not_searched_by_default() {
        let text = "See https://x.invalid/secret-token for details\n";
        let found = content(text, MarkdownOptions::default());

        assert!(found.contains("See"));
        assert!(!found.contains("secret-token"));
    }

    #[test]
    fn front_matter_is_not_searched_by_default() {
        let text = "---\napi_key: sk_test_ALPHA\n---\n# Body\n";
        let found = content(text, MarkdownOptions::default());

        assert!(found.contains("# Body"));
        assert!(!found.contains("sk_test_ALPHA"));
    }

    #[test]
    fn front_matter_is_searched_when_asked() {
        let text = "---\napi_key: sk_test_ALPHA\n---\n# Body\n";
        let options = MarkdownOptions {
            redact_front_matter: true,
            ..Default::default()
        };

        assert!(content(text, options).contains("sk_test_ALPHA"));
    }

    #[test]
    fn a_thematic_break_is_not_front_matter() {
        // `---` after the first line is a rule or a setext heading, not front
        // matter, so the body must still be searched.
        let text = "# Title\n\n---\n\nSSN: 123-45-6789\n";
        assert!(content(text, MarkdownOptions::default()).contains("123-45-6789"));
    }

    #[test]
    fn an_unterminated_fence_does_not_hide_the_body_before_it() {
        let text = "SSN: 123-45-6789\n```\nunclosed\n";
        assert!(content(text, MarkdownOptions::default()).contains("123-45-6789"));
    }

    #[test]
    fn a_replacement_lands_on_the_region_it_names() {
        let text = "Use `keep me` and SSN: 123-45-6789\n";
        let mut adapter = adapter(text, MarkdownOptions::default());

        let target = adapter
            .segments()
            .into_iter()
            .find(|segment| segment.content.contains("123-45-6789"))
            .expect("the prose must be searchable");

        // The engine hands back the segment with each match replaced in place,
        // so the replacement keeps the match's length.
        let replaced = target.content.replace("123-45-6789", "XXXXXXXXXXX");
        adapter
            .replace_segment(&target.segment_id, &replaced)
            .expect("replacement should succeed");

        // The inline code and the prose between the spans must be untouched.
        assert_eq!(adapter.lines[0], "Use `keep me` and SSN: XXXXXXXXXXX");
    }

    #[test]
    fn replacing_one_span_leaves_the_others_in_place() {
        let text = "first SSN: 123-45-6789 and second SSN: 987-65-4321\n";
        let mut adapter = adapter(text, MarkdownOptions::default());

        let target = adapter
            .segments()
            .into_iter()
            .find(|segment| segment.content.contains("123-45-6789"))
            .expect("the prose must be searchable");

        let replaced = target.content.replace("123-45-6789", "XXXXXXXXXXX");
        adapter
            .replace_segment(&target.segment_id, &replaced)
            .expect("replacement should succeed");

        assert!(adapter.lines[0].contains("XXXXXXXXXXX"));
        assert!(
            adapter.lines[0].contains("987-65-4321"),
            "the second value must survive, got {:?}",
            adapter.lines[0]
        );
        assert!(
            adapter.lines[0].contains("first SSN:"),
            "the label must survive, got {:?}",
            adapter.lines[0]
        );
    }

    #[test]
    fn prose_between_two_matches_is_preserved() {
        // A whole-segment overwrite would discard the text between the matches,
        // which is the prose the document is made of.
        let text = "alpha 123-45-6789 beta 987-65-4321 gamma\n";
        let mut adapter = adapter(text, MarkdownOptions::default());

        let target = adapter.segments().into_iter().next().expect("a segment");
        let replaced = target
            .content
            .replace("123-45-6789", "XXXXXXXXXXX")
            .replace("987-65-4321", "YYYYYYYYYYY");

        adapter
            .replace_segment(&target.segment_id, &replaced)
            .expect("replacement should succeed");

        assert_eq!(adapter.lines[0], "alpha XXXXXXXXXXX beta YYYYYYYYYYY gamma");
    }

    #[test]
    fn a_multibyte_character_does_not_panic_the_scanner() {
        // Slicing a `&str` at a byte offset that is not a character boundary
        // panics, and a document may contain any character.
        let text = "café — SSN: 123-45-6789 — 日本語\n";
        let found = content(text, MarkdownOptions::default());

        assert!(found.contains("123-45-6789"));
    }

    #[test]
    fn a_multibyte_character_before_a_code_span_does_not_panic() {
        let text = "— `code` and SSN: 123-45-6789\n";
        let found = content(text, MarkdownOptions::default());

        assert!(found.contains("123-45-6789"));
        assert!(!found.contains("code"));
    }

    #[test]
    fn a_multibyte_character_in_a_url_does_not_panic() {
        let text = "[lien](https://x.invalid/café-secret) tail\n";
        let options = MarkdownOptions {
            redact_urls: true,
            ..Default::default()
        };

        assert!(content(text, options).contains("café-secret"));
    }
}
