//! Candidate scanning over the document already open in the session.
//!
//! TRD 17 and 54.6 (DEV-1, owner decision D-86): no candidate value reaches
//! the frontend. The scan keeps each value in the session, keyed by a sealed
//! rule id, and returns only what a reviewer needs to decide: the kind, the
//! score and its reasons, the count, the value's length and up to
//! [`MAX_EXCERPTS`] context excerpts in which every candidate value is replaced
//! by [`MASK`]. Adding a candidate sends a rule with that id and an empty
//! pattern; `commands::rules` fills the pattern in from the session.
//!
//! The text around a value in an excerpt is the document's own text, as the
//! source preview shows it (DEV-28).
//!
//! The document path is read from the session, never from the caller: a
//! command that accepted a path would let the frontend ask the engine to
//! enumerate the contents of any file it could name.

use std::sync::atomic::Ordering;

use regex::{Regex, RegexBuilder};
use serde::Serialize;
use tauri::State;

use crate::commands::document::Session;
use crate::engine::candidates::{find_candidates, Candidate, CandidateKind, CandidateOptions};
use crate::error::{RedactifyError, Result};
use crate::formats::{select_adapter_with, FormatOptions};

/// The id prefix of a rule built from a candidate.
pub const CANDIDATE_RULE_PREFIX: &str = "candidate-";
/// Characters of context kept on each side of a value in an excerpt.
pub const EXCERPT_CHARS: usize = 40;
/// Excerpts returned per candidate.
pub const MAX_EXCERPTS: usize = 3;
/// The character that stands in for each character of a masked value.
pub const MASK: char = '\u{2022}';

/// A candidate as the frontend receives it: no value, no variants.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CandidateDto {
    pub index: u32,
    /// The sealed id to give the rule this candidate becomes.
    pub rule_id: String,
    pub kind: CandidateKind,
    pub score: f32,
    pub count: u32,
    pub reasons: Vec<&'static str>,
    pub suggested_label: &'static str,
    pub group: Option<String>,
    /// Length of the value in characters.
    pub value_length: usize,
    /// How many other surface forms were found.
    pub variant_count: usize,
    /// Context around the first occurrences, every candidate value masked.
    pub excerpts: Vec<String>,
}

/// Propose candidates from the open document.
///
/// `async` because the scan re-opens and parses the document, which for a large
/// DOCX or PDF takes long enough to block the main thread (UI spec section 30).
#[tauri::command(async)]
pub fn scan_candidates(
    options: CandidateOptions,
    session: State<'_, Session>,
) -> std::result::Result<Vec<CandidateDto>, crate::error::ErrorPayload> {
    scan_candidates_impl(options, &session).map_err(Into::into)
}

/// Propose candidates from the open document.
pub fn scan_candidates_impl(
    options: CandidateOptions,
    session: &Session,
) -> Result<Vec<CandidateDto>> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let path = {
        let guard = session
            .document
            .lock()
            .map_err(|_| RedactifyError::CommandNotPermitted)?;
        let document = guard.as_ref().ok_or(RedactifyError::InvalidDocument)?;
        crate::commands::validate_path(&document.path, allowed_root.as_deref())?
    };

    // OCR is off for a scan: text recognised inside a picture is not text the
    // engine can then find and replace reliably.
    let mut adapter = select_adapter_with(&path, FormatOptions::default(), false)?;
    adapter.open()?;

    let contents: Vec<String> = adapter
        .segments()
        .into_iter()
        .map(|segment| segment.content)
        .collect();
    let borrowed: Vec<&str> = contents.iter().map(String::as_str).collect();

    let found = find_candidates(&borrowed, &options);
    let scan = session.candidate_scans.fetch_add(1, Ordering::Relaxed);
    let masked = mask_segments(&contents, &found);

    let mut store = session
        .candidate_values
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    let dtos = found
        .into_iter()
        .map(|candidate| {
            let rule_id = format!("{CANDIDATE_RULE_PREFIX}{scan}-{}", candidate.index);
            let excerpts = excerpts_for(&candidate, &contents, &masked);
            store.insert(rule_id.clone(), candidate.value.clone());
            CandidateDto {
                index: candidate.index,
                rule_id,
                kind: candidate.kind,
                score: candidate.score,
                count: candidate.count,
                reasons: candidate.reasons,
                suggested_label: candidate.suggested_label,
                group: candidate.group,
                value_length: candidate.value.chars().count(),
                variant_count: candidate.variants.len(),
                excerpts,
            }
        })
        .collect();
    Ok(dtos)
}

/// A case-insensitive regex for the given surface forms, longest first.
pub(crate) fn terms_regex<'a>(terms: impl Iterator<Item = &'a String>) -> Option<Regex> {
    let mut terms: Vec<&String> = terms.filter(|term| !term.trim().is_empty()).collect();
    if terms.is_empty() {
        return None;
    }
    terms.sort_by_key(|term| std::cmp::Reverse(term.len()));
    terms.dedup();
    let alternation = terms
        .iter()
        .map(|term| regex::escape(term))
        .collect::<Vec<_>>()
        .join("|");
    RegexBuilder::new(&alternation)
        .case_insensitive(true)
        .size_limit(1 << 24)
        .build()
        .ok()
}

/// Each segment with every candidate form replaced by [`MASK`], one per
/// character, so character positions are the same as in the original.
fn mask_segments(contents: &[String], candidates: &[Candidate]) -> Vec<String> {
    let Some(all) =
        terms_regex(candidates.iter().flat_map(|candidate| {
            std::iter::once(&candidate.value).chain(candidate.variants.iter())
        }))
    else {
        return contents.to_vec();
    };
    contents
        .iter()
        .map(|segment| {
            all.replace_all(segment, |found: &regex::Captures<'_>| {
                MASK.to_string().repeat(found[0].chars().count())
            })
            .into_owned()
        })
        .collect()
}

/// Up to [`MAX_EXCERPTS`] windows of masked text around this candidate.
fn excerpts_for(candidate: &Candidate, contents: &[String], masked: &[String]) -> Vec<String> {
    let Some(own) = terms_regex(std::iter::once(&candidate.value).chain(candidate.variants.iter()))
    else {
        return Vec::new();
    };
    let mut excerpts = Vec::new();
    for (segment, masked_segment) in contents.iter().zip(masked) {
        for found in own.find_iter(segment) {
            if excerpts.len() == MAX_EXCERPTS {
                return excerpts;
            }
            let start = segment[..found.start()].chars().count();
            let length = found.as_str().chars().count();
            let from = start.saturating_sub(EXCERPT_CHARS);
            let to = start + length + EXCERPT_CHARS;
            let window: String = masked_segment.chars().skip(from).take(to - from).collect();
            let window = window.split_whitespace().collect::<Vec<_>>().join(" ");
            let lead = if from > 0 { "\u{2026}" } else { "" };
            let tail = if to < masked_segment.chars().count() {
                "\u{2026}"
            } else {
                ""
            };
            excerpts.push(format!("{lead}{window}{tail}"));
        }
    }
    excerpts
}

/// The value a sealed candidate rule id stands for, if the session holds it.
///
/// The rule store may suffix an id it has already seen (`-2`, `-3`), so a
/// sealed id followed by `-<digits>` resolves to the same value.
pub fn sealed_value(id: &str, session: &Session) -> Result<Option<String>> {
    if !id.starts_with(CANDIDATE_RULE_PREFIX) {
        return Ok(None);
    }
    let store = session
        .candidate_values
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    if let Some(value) = store.get(id) {
        return Ok(Some(value.clone()));
    }
    if let Some((base, suffix)) = id.rsplit_once('-') {
        if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
            if let Some(value) = store.get(base) {
                return Ok(Some(value.clone()));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::document::{close_document_impl, open_document_impl};

    /// Open a synthetic document so the scan has a session to read.
    ///
    /// Synthetic text only: no value from any real fixture appears here.
    fn open_synthetic(session: &Session, name: &str, body: &str) {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join(name);
        std::fs::write(&path, body).expect("the synthetic document is written");
        open_document_impl(&path.to_string_lossy(), session).expect("the document opens");
        // The directory is leaked on purpose: `open_document_impl` stores the
        // path in the session and the scan re-opens it, so the file has to
        // outlive this function. A temp dir that is dropped would make the
        // scan fail on a missing file rather than on the behaviour under test.
        std::mem::forget(directory);
    }

    #[test]
    fn scanning_with_no_document_open_is_refused() {
        let session = Session::default();
        let error = scan_candidates_impl(CandidateOptions::default(), &session)
            .expect_err("a scan with nothing open cannot run");
        assert_eq!(error.code(), "INVALID_DOCUMENT");
    }

    #[test]
    fn a_scan_reads_the_open_document_from_the_session() {
        let session = Session::default();
        open_synthetic(
            &session,
            "note.txt",
            "Write to ali.khan@example.org today. Project Aurora continues.",
        );

        let candidates =
            scan_candidates_impl(CandidateOptions::default(), &session).expect("the scan runs");

        // DEV-1: the DTO carries the kind and length, never the value.
        let shapes: Vec<(CandidateKind, usize)> = candidates
            .iter()
            .map(|candidate| (candidate.kind, candidate.value_length))
            .collect();
        assert!(
            shapes.contains(&(CandidateKind::Email, 20)),
            "the email must be proposed; got {shapes:?}"
        );
        assert!(
            shapes.contains(&(CandidateKind::CodeName, 6)),
            "the code name must be proposed; got {shapes:?}"
        );
        let store = session.candidate_values.lock().expect("the lock");
        let held: Vec<&str> = store.values().map(String::as_str).collect();
        assert!(held.contains(&"ali.khan@example.org"));
        assert!(held.contains(&"Aurora"));
    }

    #[test]
    fn dev1_no_candidate_value_is_serialised() {
        let session = Session::default();
        open_synthetic(
            &session,
            "note.txt",
            "Write to ali.khan@example.org today. Project Aurora continues.",
        );
        let candidates =
            scan_candidates_impl(CandidateOptions::default(), &session).expect("the scan runs");
        let json = serde_json::to_string(&candidates).expect("serialises");
        assert!(!json.contains("ali.khan"), "the email crossed IPC");
        assert!(!json.contains("Aurora"), "the code name crossed IPC");
        assert!(!json.contains("\"value\""), "a value field crossed IPC");
    }

    #[test]
    fn dev1_excerpts_mask_every_candidate_and_keep_context() {
        let session = Session::default();
        open_synthetic(
            &session,
            "note.txt",
            "Write to ali.khan@example.org today. Project Aurora continues.",
        );
        let candidates =
            scan_candidates_impl(CandidateOptions::default(), &session).expect("the scan runs");
        let email = candidates
            .iter()
            .find(|candidate| candidate.kind == CandidateKind::Email)
            .expect("the email is proposed");
        assert_eq!(email.excerpts.len(), 1);
        let excerpt = &email.excerpts[0];
        assert!(excerpt.contains("Write to"), "context is kept: {excerpt}");
        assert!(
            excerpt.contains(&MASK.to_string().repeat(20)),
            "the value is masked: {excerpt}"
        );
        assert!(
            !excerpt.contains("Aurora"),
            "another candidate in the window is masked too"
        );
    }

    #[test]
    fn dev1_two_scans_issue_distinct_sealed_ids() {
        let session = Session::default();
        open_synthetic(&session, "note.txt", "Write to ali.khan@example.org today.");
        let first = scan_candidates_impl(CandidateOptions::default(), &session).expect("scan");
        let second = scan_candidates_impl(CandidateOptions::default(), &session).expect("scan");
        assert_ne!(first[0].rule_id, second[0].rule_id);
        assert!(first[0].rule_id.starts_with(CANDIDATE_RULE_PREFIX));
        assert_eq!(
            sealed_value(&first[0].rule_id, &session)
                .expect("lock")
                .as_deref(),
            Some("ali.khan@example.org")
        );
        assert_eq!(
            sealed_value(&format!("{}-2", first[0].rule_id), &session)
                .expect("lock")
                .as_deref(),
            Some("ali.khan@example.org"),
            "a store-suffixed id resolves to the same value"
        );
        assert_eq!(
            sealed_value("candidate-999-0", &session).expect("lock"),
            None
        );
    }

    #[test]
    fn the_options_reach_the_engine() {
        let session = Session::default();
        open_synthetic(
            &session,
            "note.txt",
            "Write to ali.khan@example.org today. Project Aurora continues.",
        );

        let only_email = scan_candidates_impl(
            CandidateOptions {
                kinds: vec![CandidateKind::Email],
                ..CandidateOptions::default()
            },
            &session,
        )
        .expect("the scan runs");

        assert_eq!(only_email.len(), 1);
        assert_eq!(only_email[0].kind, CandidateKind::Email);
        assert_eq!(only_email[0].value_length, 20);
    }

    #[test]
    fn a_raised_threshold_can_return_nothing() {
        let session = Session::default();
        open_synthetic(&session, "note.txt", "Project Aurora continues.");

        let none = scan_candidates_impl(
            CandidateOptions {
                min_score: 0.99,
                ..CandidateOptions::default()
            },
            &session,
        )
        .expect("the scan runs");

        assert!(none.is_empty(), "nothing here is worth 0.99");
    }

    #[test]
    fn closing_the_document_makes_the_next_scan_refuse() {
        // The values live only in the frontend's component state, which the
        // interface clears when the document closes. The backend must agree:
        // once nothing is open there is nothing to scan, so a stale scan cannot
        // re-populate the list after the user has closed the document.
        let session = Session::default();
        open_synthetic(&session, "note.txt", "Write to ali.khan@example.org today.");
        assert!(!scan_candidates_impl(CandidateOptions::default(), &session)
            .expect("the first scan runs")
            .is_empty());

        close_document_impl(&session).expect("the document closes");

        let error = scan_candidates_impl(CandidateOptions::default(), &session)
            .expect_err("a scan after close cannot run");
        assert_eq!(error.code(), "INVALID_DOCUMENT");
    }

    #[test]
    fn a_scan_leaves_the_open_document_alone() {
        // Scanning is read-only. The session's document record must be
        // untouched, and the source file must not be rewritten.
        let session = Session::default();
        open_synthetic(&session, "note.txt", "Write to ali.khan@example.org today.");
        let before = {
            let guard = session.document.lock().expect("the lock");
            guard.as_ref().expect("a document is open").clone()
        };

        scan_candidates_impl(CandidateOptions::default(), &session).expect("the scan runs");

        let after = {
            let guard = session.document.lock().expect("the lock");
            guard.as_ref().expect("a document is still open").clone()
        };
        assert_eq!(before.path, after.path);
        assert_eq!(before.segment_count, after.segment_count);
        assert_eq!(before.file_size, after.file_size);
    }
}
