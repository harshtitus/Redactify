//! Document commands (TRD section 8).

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::{validate_output_path, validate_path};
use crate::error::{RedactifyError, Result};
use crate::formats::select_adapter;
use crate::models::MatchResult;

/// Session state shared across commands.
#[derive(Default)]
pub struct Session {
    /// The job registry: running and recently finished jobs (TRD 21).
    pub job_records: Mutex<std::collections::VecDeque<crate::commands::jobs::JobRecord>>,
    /// Where job progress is sent, set once at start-up (TRD 21).
    pub progress_sink: Mutex<Option<crate::commands::jobs::ProgressSink>>,
    /// The document currently open, if any.
    pub document: Mutex<Option<OpenDocument>>,
    /// Root the user authorised through the file picker.
    pub allowed_root: Mutex<Option<PathBuf>>,
    /// The active rule set.
    pub rules: Mutex<Vec<crate::models::RedactionRule>>,
    /// User-defined presets, keyed by name.
    pub custom_presets: Mutex<std::collections::HashMap<String, Vec<crate::models::RedactionRule>>>,
    /// Cancellation tokens for in-flight jobs, keyed by job id.
    pub jobs: Mutex<std::collections::HashMap<String, crate::engine::pipeline::CancelToken>>,
    /// The exact tags each redaction wrote, keyed by the absolute path of the
    /// output they describe.
    ///
    /// Verification needs this to tell a tag this tool wrote from residual
    /// content (TRD section 38.1.1.2). It is kept for irreversible jobs too,
    /// which have no recovery mapping but still need their tags recognised.
    /// Nothing here is sensitive: a tag names the kind of value, not the value.
    pub written_tags: Mutex<std::collections::HashMap<String, crate::verification::WrittenTags>>,
    /// Candidate values from `scan_candidates`, keyed by the sealed rule id the
    /// frontend was given (`candidate-<scan>-<index>`).
    ///
    /// TRD 17 and 54.6 (DEV-1): a candidate's text never crosses IPC. The
    /// frontend adds a candidate as a rule with this id and an empty pattern,
    /// and the rule commands fill the pattern in from here. Kept until the app
    /// exits, because an added rule outlives both the scan and the document.
    pub candidate_values: Mutex<std::collections::HashMap<String, String>>,
    /// Scan counter, so the ids of two scans never collide.
    pub candidate_scans: std::sync::atomic::AtomicU64,
    /// Job-scoped reference lists (DEF-3, TRD 59.6), keyed by name. Held
    /// for the open document only and cleared when a document opens or closes.
    pub reference_lists:
        Mutex<std::collections::HashMap<String, crate::commands::reference::ReferenceList>>,
    /// Evidence for the last scan's matches, keyed by match id (TRD 17.1, DEF-4).
    /// Replaced by each scan and cleared when a document opens
    /// or closes; holds no value (excerpts are masked).
    pub match_evidence: Mutex<std::collections::HashMap<String, crate::models::MatchEvidence>>,
    /// Boxes the user drew (TRD 80), keyed by the document's validated path.
    /// In memory only; cleared when a document opens or closes.
    pub manual_regions: Mutex<std::collections::HashMap<String, Vec<crate::models::Region>>>,
    /// The boxes each job applied, keyed by the absolute path of its output,
    /// so "Verify Redaction" re-runs the same box check (F34).
    pub written_regions: Mutex<std::collections::HashMap<String, Vec<crate::models::Region>>>,
    /// The redacted result the user is viewing (D-150): its extension and
    /// bytes. In memory only; cleared when a document opens or closes.
    pub redacted_preview: Mutex<Option<(u64, String, Vec<u8>)>>,
    /// Numbers each preview build, so a slower, older build never replaces a
    /// newer one and a page is drawn only from the build the screen asked for.
    pub preview_builds: std::sync::atomic::AtomicU64,
}

/// An open document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenDocument {
    pub path: String,
    pub filename: String,
    pub file_type: String,
    pub file_size: u64,
    pub segment_count: usize,
    pub page_count: u32,
    pub warnings: Vec<String>,
}

/// Preview content safe to send to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentPreview {
    pub filename: String,
    pub segments: Vec<PreviewSegment>,
}

/// One preview segment.
///
/// For the open source document, `content` is the segment's text with every
/// match of the active rules and every value `scan_candidates` holds replaced
/// by U+2022, one per character (TRD 17, 54.6; DEV-28). Text nothing has
/// detected is still plain. For any other path (a redacted output) `content`
/// is the file's text as written, so a value the redaction missed stays
/// visible to the reviewer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewSegment {
    pub segment_id: String,
    pub segment_type: String,
    /// 1-based position of this segment, so the UI can group by page.
    pub page: u32,
    pub content: String,
}

/// Open a document and return its metadata (PRD FR-001, FR-003).
///
/// `async` so opening a large document runs off the main thread and the UI
/// stays responsive (UI spec section 30: loading must not block the UI).
#[tauri::command(async)]
pub fn open_document(
    path: String,
    session: State<'_, Session>,
) -> std::result::Result<OpenDocument, crate::error::ErrorPayload> {
    open_document_impl(&path, &session).map_err(Into::into)
}

/// The service function behind the `open_document` command: it validates the
/// path against the session's authorised root, opens the document, records it
/// as the open one, and returns its metadata.
pub fn open_document_impl(path: &str, session: &Session) -> Result<OpenDocument> {
    crate::commands::redaction::drop_preview(session)?;
    // A new document is a new job: its reference lists start empty (TRD 59.6).
    crate::commands::reference::clear_all(session)?;
    session
        .match_evidence
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clear();
    crate::commands::regions::clear_all(session)?;
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let resolved = validate_path(path, allowed_root.as_deref())?;

    let mut adapter = select_adapter(&resolved)?;
    adapter.open()?;
    let segments = adapter.segments();
    let mut warnings = adapter.unsupported_content_messages();
    // DEV-7 (TRD 24): the content decides the format; a disagreeing extension is
    // reported, not ignored.
    if let Some(mismatch) = crate::formats::extension_mismatch_warning(&resolved)? {
        warnings.insert(0, mismatch);
    }

    let metadata = std::fs::metadata(&resolved)?;
    let document = OpenDocument {
        path: resolved.to_string_lossy().to_string(),
        filename: resolved
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_default(),
        file_type: adapter.format_name().to_string(),
        file_size: metadata.len(),
        segment_count: segments.len(),
        page_count: adapter.page_count().unwrap_or(0),
        warnings,
    };

    *session
        .document
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)? = Some(document.clone());

    Ok(document)
}

/// Clear the current document (PRD FR-002).
///
/// Recovery files are not deleted: the requirement says they are not removed
/// automatically.
impl Session {
    /// A session whose folder is already chosen (D-179), for callers that
    /// run in-process rather than over IPC: the examples and the tests.
    pub fn with_folder(folder: PathBuf) -> Self {
        let session = Self::default();
        if let Ok(mut root) = session.allowed_root.lock() {
            *root = Some(folder);
        }
        session
    }

    /// A session whose chosen folder is the system temp folder, where every
    /// test's files live.
    #[cfg(test)]
    pub fn in_temp() -> Self {
        Self::with_folder(std::env::temp_dir())
    }
}

/// Tauri command: let the user choose the folder every path must lie in
/// (D-179). The native dialog runs here, not in the webview, so the webview
/// cannot name a folder of its own. Returns the folder, or `None` when the
/// user cancels, which leaves the previous choice in place.
#[tauri::command]
pub async fn choose_work_folder(
    app: tauri::AppHandle,
    session: State<'_, Session>,
) -> std::result::Result<Option<String>, crate::error::ErrorPayload> {
    use tauri_plugin_dialog::DialogExt;
    let Some(picked) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let folder = picked
        .into_path()
        .map_err(|_| crate::error::ErrorPayload::from(RedactifyError::PathNotPermitted))?;
    set_work_folder_impl(&folder, &session).map_err(Into::into)
}

/// Record the chosen folder, resolved.
pub fn set_work_folder_impl(folder: &std::path::Path, session: &Session) -> Result<Option<String>> {
    let folder = dunce::canonicalize(folder).map_err(|_| RedactifyError::PathNotPermitted)?;
    if !folder.is_dir() {
        return Err(RedactifyError::PathNotPermitted);
    }
    *session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)? = Some(folder.clone());
    Ok(Some(folder.to_string_lossy().into_owned()))
}

/// Tauri command: the folder chosen this session, if any (D-179).
#[tauri::command]
pub fn get_work_folder(
    session: State<'_, Session>,
) -> std::result::Result<Option<String>, crate::error::ErrorPayload> {
    Ok(
        crate::commands::session_root(&session)?
            .map(|folder| folder.to_string_lossy().into_owned()),
    )
}

#[tauri::command]
pub fn close_document(
    session: State<'_, Session>,
) -> std::result::Result<(), crate::error::ErrorPayload> {
    close_document_impl(&session).map_err(Into::into)
}

/// Clear the current document (PRD FR-002).
pub fn close_document_impl(session: &Session) -> Result<()> {
    crate::commands::redaction::drop_preview(session)?;
    crate::commands::reference::clear_all(session)?;
    session
        .match_evidence
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clear();
    crate::commands::regions::clear_all(session)?;
    let mut guard = session
        .document
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    *guard = None;
    Ok(())
}

/// Return metadata for a document without opening a session (PRD FR-003).
///
/// `async` for the same reason as `open_document`: analysis parses the whole
/// document, so it must not block the main thread (UI spec section 30).
#[tauri::command(async)]
pub fn analyse_document(
    path: String,
    session: State<'_, Session>,
) -> std::result::Result<OpenDocument, crate::error::ErrorPayload> {
    analyse_document_impl(&path, &session).map_err(Into::into)
}

/// Return metadata for a document without opening a session (PRD FR-003).
pub fn analyse_document_impl(path: &str, session: &Session) -> Result<OpenDocument> {
    open_document_impl(path, session)
}

/// Return the document's segments for the preview (PRD section 9.5).
///
/// `path` selects what is previewed. `None` is the open document -- the source,
/// so a user can see what *would* be removed before committing. `Some` re-opens
/// that file, which is how the redacted output is previewed after a run; its
/// text already holds the tags in place of the values.
///
/// The source preview necessarily carries the document's own text, because a
/// preview that cannot show the document is not a preview. The frontend holds it
/// in memory for the session only, never persists it, and replaces it with the
/// redacted output once a run completes, so the removed values stop being
/// displayed at the point they stop being recoverable.
#[tauri::command(async)]
pub fn get_document_preview(
    path: Option<String>,
    session: State<'_, Session>,
) -> std::result::Result<DocumentPreview, crate::error::ErrorPayload> {
    get_document_preview_impl(path.as_deref(), &session).map_err(Into::into)
}

/// Return the document's segments for the preview (PRD section 9.5).
pub fn get_document_preview_impl(path: Option<&str>, session: &Session) -> Result<DocumentPreview> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let open_path = session
        .document
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .as_ref()
        .map(|document| PathBuf::from(&document.path));

    let (resolved, filename) = match path {
        Some(candidate) => {
            let resolved = validate_path(candidate, allowed_root.as_deref())?;
            let filename = resolved
                .file_name()
                .map(|value| value.to_string_lossy().to_string())
                .unwrap_or_default();
            (resolved, filename)
        }
        None => {
            let guard = session
                .document
                .lock()
                .map_err(|_| RedactifyError::CommandNotPermitted)?;
            let document = guard.as_ref().ok_or(RedactifyError::InvalidDocument)?;
            (PathBuf::from(&document.path), document.filename.clone())
        }
    };

    let is_source = open_path.is_some_and(|open| same_file(&open, &resolved));

    let mut adapter = select_adapter(&resolved)?;
    adapter.open()?;

    let rules;
    let masking = if is_source {
        rules = crate::commands::reference::active_rules(session)?;
        Some(PreviewMask::new(&rules, session)?)
    } else {
        None
    };

    let joined = adapter.joined_views();
    let segments = adapter
        .segments()
        .into_iter()
        .enumerate()
        .map(|(index, segment)| {
            let content = match &masking {
                Some(mask) => mask.apply(&segment.content, joined.get(&segment.segment_id))?,
                None => segment.content,
            };
            Ok(PreviewSegment {
                segment_id: segment.segment_id,
                segment_type: segment.segment_type,
                page: (index + 1) as u32,
                content,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(DocumentPreview { filename, segments })
}

/// The open Word document's own bytes, base64, so the screen can draw it with
/// its layout (D-150). This carries every value in the file: it takes no path,
/// and the screen asks only while Original is selected.
#[tauri::command(async)]
pub fn read_original_docx(
    session: State<'_, Session>,
) -> std::result::Result<String, crate::error::ErrorPayload> {
    read_original_docx_impl(&session).map_err(Into::into)
}

/// The bytes of the open document, refused unless it is a Word file.
pub fn read_original_docx_impl(session: &Session) -> Result<String> {
    let document = session
        .document
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone()
        .ok_or(RedactifyError::InvalidDocument)?;
    if document.file_type != "docx" {
        return Err(RedactifyError::UnsupportedFileType);
    }
    use base64::Engine;
    Ok(base64::engine::general_purpose::STANDARD.encode(std::fs::read(&document.path)?))
}

/// Whether two paths name the same file, canonically when both exist.
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// What the source preview hides: matches of the active rules and every
/// value a candidate scan holds (DEV-28, TRD 54.6).
struct PreviewMask<'a> {
    /// Compiled once for the whole preview, not once per segment.
    rules: crate::engine::matcher::CompiledRules<'a>,
    candidates: Option<regex::Regex>,
}

impl<'a> PreviewMask<'a> {
    fn new(rules: &'a [crate::models::RedactionRule], session: &Session) -> Result<Self> {
        let values: Vec<String> = session
            .candidate_values
            .lock()
            .map_err(|_| RedactifyError::CommandNotPermitted)?
            .values()
            .cloned()
            .collect();
        Ok(Self {
            rules: crate::engine::matcher::CompiledRules::new(rules),
            candidates: crate::commands::candidates::terms_regex(values.iter()),
        })
    }

    /// The text with every detected span replaced by U+2022, one per character.
    /// `joined` is the segment's text without the breaks between pieces (F38).
    fn apply(
        &self,
        text: &str,
        joined: Option<&crate::engine::matcher::JoinedView>,
    ) -> Result<String> {
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let cancel = crate::engine::pipeline::CancelToken::new();
        for found in
            crate::engine::matcher::find_matches_joined(text, joined, &self.rules, &cancel)?
        {
            spans.push((found.start, found.end));
        }
        if let Some(candidates) = &self.candidates {
            spans.extend(
                candidates
                    .find_iter(text)
                    .map(|found| (found.start(), found.end())),
            );
            // A value drawn as back-to-back pieces is found in the joined text
            // and mapped back onto the pieces (F38).
            if let Some(view) = joined {
                for found in candidates.find_iter(&view.text) {
                    let Some(last) = view.text[..found.end()].chars().next_back() else {
                        continue;
                    };
                    let start = view.map[found.start()];
                    let end = view.map[found.end() - last.len_utf8()] + last.len_utf8();
                    spans.push((start, end));
                }
            }
        }
        spans.sort_unstable();
        let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
        for (start, end) in spans {
            match runs.last_mut() {
                Some(run) if start < run.end => run.end = run.end.max(end),
                _ if end > start => runs.push(start..end),
                _ => {}
            }
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for run in runs {
            out.push_str(&text[at..run.start]);
            out.extend(std::iter::repeat_n(
                '\u{2022}',
                text[run.clone()].chars().count(),
            ));
            at = run.end;
        }
        out.push_str(&text[at..]);
        Ok(out)
    }
}

/// Resolve an output path for a redacted document (PRD FR-004).
pub fn resolve_output(path: &str, session: &Session) -> Result<PathBuf> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    validate_output_path(path, allowed_root.as_deref())
}

/// A match, re-exported for the command layer.
pub type CommandMatch = MatchResult;

#[cfg(test)]
mod dev28_masked_preview {
    //! TRD 17 / 54.6 (DEV-28): the source preview hides every detected
    //! value; a redacted output's preview is shown as written.
    use super::*;
    use crate::models::{MatchType, RedactionRule, RuleCategory};

    const BODY: &str = "Write to ali.khan@example.org today. Project Aurora continues.";

    fn open(body: &str) -> (Session, tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("note.txt");
        std::fs::write(&path, body).expect("written");
        let session = Session::in_temp();
        open_document_impl(&path.to_string_lossy(), &session).expect("opens");
        (session, directory, path)
    }

    fn literal(id: &str, pattern: &str) -> RedactionRule {
        RedactionRule {
            id: id.to_string(),
            name: id.to_string(),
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
        }
    }

    fn text(preview: &DocumentPreview) -> String {
        preview
            .segments
            .iter()
            .map(|s| s.content.as_str())
            .collect()
    }

    #[test]
    fn an_active_rule_is_masked_in_the_source_preview() {
        let (session, _dir, _) = open(BODY);
        *session.rules.lock().expect("lock") = vec![literal("r", "Aurora")];
        let shown = text(&get_document_preview_impl(None, &session).expect("preview"));
        assert!(!shown.contains("Aurora"), "{shown}");
        assert!(
            shown.contains("Project \u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022} continues"),
            "{shown}"
        );
        assert!(
            shown.contains("ali.khan@example.org"),
            "undetected text is still plain"
        );
    }

    #[test]
    fn a_scanned_candidate_is_masked_and_so_is_an_explicit_source_path() {
        let (session, _dir, path) = open(BODY);
        crate::commands::candidates::scan_candidates_impl(Default::default(), &session)
            .expect("scan");
        let by_path =
            get_document_preview_impl(Some(&path.to_string_lossy()), &session).expect("preview");
        let shown = text(&by_path);
        assert!(!shown.contains("ali.khan@example.org"), "{shown}");
        assert!(!shown.contains("Aurora"), "{shown}");
        assert!(shown.contains("Write to"), "context stays readable");
    }

    #[test]
    fn a_preview_with_nothing_detected_is_unchanged() {
        let (session, _dir, _) = open(BODY);
        assert_eq!(
            text(&get_document_preview_impl(None, &session).expect("preview")),
            BODY
        );
    }

    /// F38 (D-184): a value a PDF draws as two pieces is masked too.
    #[test]
    fn a_value_drawn_as_two_pdf_pieces_is_masked() {
        use lopdf::{dictionary, Document, Object, Stream};
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("note.pdf");
        let mut d = Document::with_version("1.7");
        let pages = d.new_object_id();
        let font = d.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier",
            "Encoding" => "WinAnsiEncoding",
        });
        let content = d.add_object(Stream::new(
            dictionary! {},
            b"BT /F1 12 Tf 1 0 0 1 40 750 Tm (Ja) Tj (ne) Tj ( Doe) Tj ET".to_vec(),
        ));
        let page = d.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => content,
        });
        d.objects.insert(
            pages,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            }),
        );
        let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        d.trailer.set("Root", catalog);
        d.save(&path).expect("saved");
        let session = Session::in_temp();
        open_document_impl(&path.to_string_lossy(), &session).expect("opens");
        *session.rules.lock().expect("lock") = vec![literal("r", "Jane")];
        let shown = text(&get_document_preview_impl(None, &session).expect("preview"));
        assert!(!shown.contains("Ja") && !shown.contains("ne "), "{shown}");
        assert!(shown.contains("Doe"), "{shown}");

        // The same value held by a candidate scan, with no rule.
        session.rules.lock().expect("lock").clear();
        session
            .candidate_values
            .lock()
            .expect("lock")
            .insert("c1".into(), "Jane".into());
        let shown = text(&get_document_preview_impl(None, &session).expect("preview"));
        assert!(!shown.contains("Ja") && !shown.contains("ne "), "{shown}");
        assert!(shown.contains("Doe"), "{shown}");
    }

    #[test]
    fn overlapping_matches_are_masked_once() {
        let (session, _dir, _) = open(BODY);
        *session.rules.lock().expect("lock") = vec![
            literal("a", "Project Aur"),
            RedactionRule {
                match_type: MatchType::Regex,
                ..literal("b", "ct Aurora")
            },
        ];
        let shown = text(&get_document_preview_impl(None, &session).expect("preview"));
        assert!(
            shown.contains(&format!(" {} continues", "\u{2022}".repeat(14))),
            "{shown}"
        );
    }

    #[test]
    fn original_docx_is_the_open_file() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("note.docx");
        crate::formats::test_support::write_docx(
            &path,
            crate::formats::test_support::MINIMAL_DOCUMENT,
            &[],
        );
        let session = Session::in_temp();
        open_document_impl(&path.to_string_lossy(), &session).expect("opens");
        use base64::Engine;
        let sent = base64::engine::general_purpose::STANDARD
            .decode(read_original_docx_impl(&session).expect("bytes"))
            .expect("base64");
        assert_eq!(sent, std::fs::read(&path).expect("read"));
    }

    #[test]
    fn original_docx_refuses_other_formats_and_no_document() {
        assert!(read_original_docx_impl(&Session::in_temp()).is_err());
        let (session, _dir, _) = open(BODY);
        assert!(matches!(
            read_original_docx_impl(&session),
            Err(RedactifyError::UnsupportedFileType)
        ));
    }

    #[test]
    fn another_file_is_shown_as_written() {
        let (session, dir, _) = open(BODY);
        *session.rules.lock().expect("lock") = vec![literal("r", "Aurora")];
        let other = dir.path().join("out.txt");
        std::fs::write(&other, "Aurora survived.").expect("written");
        let shown = text(
            &get_document_preview_impl(Some(&other.to_string_lossy()), &session).expect("preview"),
        );
        assert_eq!(
            shown, "Aurora survived.",
            "a residual in an output must stay visible"
        );
    }
}
