//! Redaction commands (TRD section 8).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::document::{resolve_output, PreviewSegment, Session};
use crate::commands::validate_path;
use crate::engine::pipeline::{run_pipeline, PipelineOptions};
use crate::engine::replacement::ReplacementMode;
use crate::error::{RedactifyError, Result};
use crate::formats::regions::PagePreview;
use crate::models::{MatchResult, RedactionMode, VerificationReport};
use base64::Engine;

/// Request payload for a redaction (TRD section 9).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionRequest {
    pub document_id: String,
    pub mode: RedactionMode,
    pub replacement_tag: String,
    pub output_path: String,
    pub password: Option<crate::crypto::Secret>,
    /// What a search covers for each format.
    ///
    /// Optional so an older caller that does not send it still works, and so a
    /// missing value falls back to the conservative default rather than
    /// failing the job.
    #[serde(default)]
    pub format_options: crate::formats::FormatOptions,
    /// How each match is replaced (TRD section 38.1).
    ///
    /// Optional, and deliberately so: when it is absent the caller is an older
    /// build that only knows about `replacement_tag`, so the tag is used as a
    /// fixed replacement. That keeps the previous behaviour byte for byte.
    /// `replacement_tag` is ignored when this is present, because two sources
    /// of truth for the same decision would let them disagree.
    ///
    /// The labelled prefix travels inside the mode (TRD section 38.1) rather
    /// than in a field of its own, so there is exactly one place the tag's
    /// shape is decided.
    #[serde(default)]
    pub replacement_mode: Option<ReplacementMode>,
    /// The single OCR switch (TRD §56). Comes from the settings; a missing
    /// value must mean on, matching `Settings::default()`.
    #[serde(default = "default_ocr_enabled")]
    pub ocr_enabled: bool,
    /// The placeholder identifier configuration for an AI-assisted job
    /// (TRD 1.4 section 40.2). Optional; a missing value falls back to the
    /// default format. Ignored outside the AI-assisted mode.
    #[serde(default)]
    pub placeholder_config: Option<crate::placeholder::PlaceholderConfig>,
    /// Residual-risk warnings (TRD 1.4 section 59.7). A missing value means
    /// on, matching the settings default.
    #[serde(default = "default_ocr_enabled")]
    pub residual_warnings_enabled: bool,
    /// How many times a surviving person-like value must appear before W1
    /// flags it (TRD 1.4 section 59.7). A missing value means 2.
    #[serde(default = "default_person_threshold")]
    pub residual_name_threshold: usize,
}

fn default_ocr_enabled() -> bool {
    true
}

fn default_person_threshold() -> usize {
    2
}

impl RedactionRequest {
    /// The replacement mode to run with, resolving the legacy tag field.
    ///
    /// The resolution is format-aware, because TRD sections 38.1 and 64 say a
    /// PDF job "continues to use `blank` unless the user overrides it". A PDF
    /// rewrites matched bytes in place, so a fixed tag of a different length
    /// would disturb the layout; blanking preserves it. An explicit choice
    /// always wins.
    pub fn resolved_replacement_mode(&self) -> ReplacementMode {
        if let Some(mode) = &self.replacement_mode {
            return mode.clone();
        }
        if self.is_pdf() {
            return ReplacementMode::Blank { fill: ' ' };
        }
        ReplacementMode::Fixed {
            value: self.replacement_tag.clone(),
        }
    }

    /// Whether the document is a PDF, by extension.
    ///
    /// Extension only, deliberately: this decides a layout-preserving default,
    /// and reading the file to sniff a signature would duplicate work the
    /// pipeline already does and could disagree with it.
    fn is_pdf(&self) -> bool {
        std::path::Path::new(&self.document_id)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    }
}

/// Response payload (TRD section 9).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionResponse {
    pub job_id: String,
    pub match_count: usize,
    pub warning_count: usize,
    pub status: String,
    pub verification: Option<VerificationReport>,
    /// The placeholders this job generated, as frontend-safe summaries
    /// (TRD 1.4 section 41.4). Empty outside the AI-assisted mode.
    #[serde(default)]
    pub placeholders: Vec<crate::placeholder::PlaceholderSummary>,
}

/// A scan result, safe to display (PRD section 8.2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanResult {
    pub job_id: String,
    pub matches: Vec<MatchResult>,
    pub warnings: Vec<String>,
}

/// Scan a document and report matches without writing anything (PRD FR-009).
///
/// `async` so the work runs off the main thread: a synchronous command blocks
/// the event loop, and `cancel_job` could then never be delivered while the
/// scan it is meant to cancel is still running (TRD section 22).
#[tauri::command(async)]
pub fn scan_document(
    path: String,
    job_id: String,
    session: State<'_, Session>,
) -> std::result::Result<ScanResult, crate::error::ErrorPayload> {
    scan_document_impl(&path, &job_id, &session).map_err(Into::into)
}

/// Find matches in the open document without writing anything (PRD FR-009).
pub fn scan_document_impl(path: &str, job_id: &str, session: &Session) -> Result<ScanResult> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let resolved = validate_path(path, allowed_root.as_deref())?;

    // The same input-size ceiling `apply_redactions` enforces through the
    // pipeline. A scan reads every segment into memory, so without this check
    // a hostile oversized file could exhaust memory before any redaction was
    // requested.
    let metadata = std::fs::metadata(&resolved)?;
    if metadata.len() > crate::engine::pipeline::PipelineOptions::default().max_file_bytes {
        return Err(RedactifyError::ResourceLimitExceeded);
    }

    let (cancel, job) = crate::commands::JobGuard::register(
        session,
        job_id,
        crate::commands::jobs::JobOperation::Scan,
    )?;

    cancel.check()?;

    // Session rules plus job-scoped reference-list rules (DEF-3, TRD 10.1).
    let rules = crate::commands::reference::active_rules(session)?;

    let mut adapter = crate::formats::select_adapter(&resolved)?;
    adapter.set_cancel_token(&cancel);
    adapter.open()?;

    let mut matches = Vec::new();
    let mut evidence = std::collections::HashMap::new();
    let segments = adapter.segments();
    let joined = adapter.joined_views();
    cancel.set_total(segments.len() as u64);
    let compiled = crate::engine::matcher::CompiledRules::new(&rules);
    for segment in segments {
        cancel.check()?;
        let spans = crate::engine::matcher::find_matches_joined(
            &segment.content,
            joined.get(&segment.segment_id),
            &compiled,
            &cancel,
        )?;
        cancel.advance();
        let resolved_spans = crate::engine::overlap::resolve_overlaps(spans, &segment.content);
        let masked = mask_spans(&segment.content, &resolved_spans);
        // Where the current span lies in `masked`, carried along the spans (they
        // are in order): counting from the start for each one is quadratic.
        let (mut masked_at, mut content_at) = (0, 0);
        for (index, span) in resolved_spans.iter().enumerate() {
            let masked_start = masked_at + (span.start - content_at);
            let masked_end = masked_start
                + '\u{2022}'.len_utf8() * segment.content[span.start..span.end].chars().count();
            (masked_at, content_at) = (masked_end, span.end);
            let match_id = format!("{}-{index}", segment.segment_id);
            let rule = rules.iter().find(|rule| rule.id == span.rule_id);
            // TRD 17.1 (DEF-4): a preset rule with a validator takes
            // its confidence from the validator, as in the Python reference.
            // A custom rule's own `validator` field works the same way.
            let validator = crate::presets::validator_for_rule_id(&span.rule_id).or_else(|| {
                rule.and_then(|rule| rule.validator.as_deref())
                    .and_then(crate::presets::validator_from_name)
            });
            let passed = validator.map(|v| crate::presets::validate(v, &span.text));
            let confidence = match passed {
                Some(true) => crate::presets::VALIDATED_CONFIDENCE,
                Some(false) => crate::presets::UNVALIDATED_CONFIDENCE,
                None => span.confidence,
            };
            let pattern_kind = match span.match_type {
                crate::models::MatchType::Literal => "literal",
                crate::models::MatchType::Phrase => "phrase",
                crate::models::MatchType::Regex => "regex",
                crate::models::MatchType::Preset => "preset",
            };
            evidence.insert(
                match_id.clone(),
                crate::models::MatchEvidence {
                    match_id: match_id.clone(),
                    rule_id: span.rule_id.clone(),
                    pattern_kind: pattern_kind.to_string(),
                    pattern: match span.match_type {
                        crate::models::MatchType::Regex | crate::models::MatchType::Preset => {
                            rule.map(|rule| rule.pattern.clone())
                        }
                        _ => None,
                    },
                    validator: validator.map(|v| crate::presets::validator_name(v).to_string()),
                    validator_passed: passed,
                    context_excerpt: excerpt_around(&masked, masked_start, masked_end),
                    ocr_confidence: None,
                },
            );
            matches.push(MatchResult {
                match_id,
                rule_id: span.rule_id.clone(),
                // TRD section 12: the adapter names the exact run a match came
                // from when it can; otherwise the segment's own location.
                location: adapter
                    .location_for_offset(&segment.segment_id, span.start)
                    .unwrap_or_else(|| segment.location.clone()),
                replacement: String::new(),
                confidence: Some(confidence),
                preset_id: span
                    .rule_id
                    .strip_prefix("preset:")
                    .and_then(|rest| rest.split(':').next())
                    .map(str::to_string),
                category: rule.map(|rule| rule.category),
                rule_version: rule.and_then(|rule| rule.rule_version),
                confidence_band: Some(crate::models::confidence_band(confidence).to_string()),
                confidence_kind: Some(
                    if validator.is_some() {
                        "validator"
                    } else {
                        "rule"
                    }
                    .to_string(),
                ),
            });
        }
    }
    *session
        .match_evidence
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)? = evidence;

    job.complete();
    Ok(ScanResult {
        job_id: job_id.to_string(),
        matches,
        warnings: adapter.unsupported_content_messages(),
    })
}

/// The segment with every span replaced by U+2022, one per character, so
/// character positions are unchanged.
fn mask_spans(content: &str, spans: &[crate::engine::matcher::MatchSpan]) -> String {
    let mut out = String::with_capacity(content.len());
    let mut at = 0;
    let mut sorted: Vec<(usize, usize)> = spans.iter().map(|s| (s.start, s.end)).collect();
    sorted.sort_unstable();
    for (start, end) in sorted {
        let start = start.max(at);
        if end <= start {
            continue;
        }
        out.push_str(&content[at..start]);
        out.extend(std::iter::repeat_n(
            '\u{2022}',
            content[start..end].chars().count(),
        ));
        at = end;
    }
    out.push_str(&content[at..]);
    out
}

/// At most 40 characters of masked context each side of `masked[start..end]`.
fn excerpt_around(masked: &str, start: usize, end: usize) -> String {
    const SIDE: usize = 40;
    let from = masked[..start]
        .char_indices()
        .rev()
        .nth(SIDE - 1)
        .map_or(0, |(at, _)| at);
    let to = masked[end..]
        .char_indices()
        .nth(SIDE)
        .map_or(masked.len(), |(at, _)| end + at);
    masked[from..to]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Evidence for one match of the last scan (TRD 17.1, DEF-4).
#[tauri::command]
pub fn get_match_evidence(
    match_id: String,
    session: State<'_, Session>,
) -> std::result::Result<crate::models::MatchEvidence, crate::error::ErrorPayload> {
    get_match_evidence_impl(&match_id, &session).map_err(Into::into)
}

/// Evidence for one match of the last scan (TRD 17.1).
pub fn get_match_evidence_impl(
    match_id: &str,
    session: &Session,
) -> Result<crate::models::MatchEvidence> {
    session
        .match_evidence
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .get(match_id)
        .cloned()
        .ok_or_else(|| {
            RedactifyError::InvalidRule(
                "No evidence for that match; scan the document again.".to_string(),
            )
        })
}

/// The pipeline settings a job and its print preview share, so a preview cannot
/// differ from the export. Recovery settings are the caller's to add.
fn job_options(
    request: &RedactionRequest,
    input: &std::path::Path,
    regions: Vec<crate::models::Region>,
    session: &Session,
) -> Result<PipelineOptions> {
    let reversible = request.mode != RedactionMode::Irreversible;
    // DEV-11 / DEV-12: one syntax, one identity policy and one label
    // chain. The configuration is locked to the built-in one; only the prefix
    // varies, and it must be the labelled job's own prefix. Validated in Rust;
    // the frontend is never trusted (TRD 1.4 section 38.2, 76 constraint 16).
    let job_prefix = match &request.replacement_mode {
        Some(ReplacementMode::Labelled { prefix }) => prefix.clone(),
        _ => crate::placeholder::PlaceholderConfig::default().prefix,
    };
    let placeholder_config = crate::placeholder::validation::locked_config(
        &request.placeholder_config.clone().unwrap_or_else(|| {
            crate::placeholder::PlaceholderConfig {
                prefix: job_prefix.clone(),
                ..Default::default()
            }
        }),
        &job_prefix,
    )?;
    let mode = request.resolved_replacement_mode();
    // A tag prefix is a setting, not a rule, and TRD section 13.0.1 names
    // `InvalidSettings` for a bad one.
    crate::engine::replacement::validate_label_prefix(crate::engine::replacement::prefix_of(
        &mode,
    ))?;
    Ok(PipelineOptions {
        replacement_mode: mode,
        reversible,
        // TRD 37.5 (DEV-15): only a rated format is rehydration-capable.
        rehydration_capable: reversible
            && matches!(
                request.replacement_mode,
                Some(ReplacementMode::Labelled { .. })
            )
            && crate::restoration::is_rehydration_rated(input),
        placeholder_config,
        password: None,
        sanitise_metadata: true,
        allowed_root: None,
        max_file_bytes: 512 * 1024 * 1024,
        format_options: request.format_options.clone(),
        ocr_enabled: request.ocr_enabled,
        residual: crate::engine::residual::ResidualRiskOptions {
            enabled: request.residual_warnings_enabled,
            person_threshold: request.residual_name_threshold.max(1),
            ocr_confidence_floor: 0.80,
        },
        reference_values: crate::commands::reference::reference_values(session)?,
        regions,
    })
}

/// The finished document, as the export would write it (D-150).
#[derive(Debug, serde::Serialize)]
pub struct RedactedPreview {
    /// Which build this is; `render_redacted_page` must name it.
    pub generation: u64,
    /// `pages` (PDF, image: draw with `render_redacted_page`), `docx` or `text`.
    pub kind: &'static str,
    pub docx_base64: Option<String>,
    pub segments: Vec<PreviewSegment>,
}

/// Redact the open document into a private folder and hold the result for
/// viewing. Nothing is exported, no recovery file is written and no password is
/// used. `async` because it does the work of a full job.
#[tauri::command(async)]
pub fn build_redacted_preview(
    request: RedactionRequest,
    session: State<'_, Session>,
) -> std::result::Result<RedactedPreview, crate::error::ErrorPayload> {
    build_redacted_preview_impl(request, &session).map_err(Into::into)
}

/// Redact into a temporary folder, read the result and delete the folder.
pub fn build_redacted_preview_impl(
    mut request: RedactionRequest,
    session: &Session,
) -> Result<RedactedPreview> {
    let generation = session
        .preview_builds
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        + 1;
    drop_preview(session)?;
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    let input = validate_path(&request.document_id, allowed_root.as_deref())?;
    let rules = crate::commands::reference::active_rules(session)?;
    let regions = crate::commands::regions::regions_for(&input, session)?;
    if rules.is_empty() && regions.is_empty() {
        return Err(RedactifyError::InvalidRule(
            "At least one enabled rule is required before redacting.".to_string(),
        ));
    }
    // The extension the export would have decides the output format.
    let extension = std::path::Path::new(&request.output_path)
        .extension()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric()))
        .ok_or(RedactifyError::UnsupportedFileType)?
        .to_ascii_lowercase();
    // The job runs as the export would, numbering included; only the recovery
    // file is left out, so no password is used.
    request.password = None;
    let options = job_options(&request, &input, regions, session)?;
    let folder = tempfile::tempdir()?;
    let output = folder.path().join(format!("preview.{extension}"));
    // shortcut: not registered as a job, so it cannot be cancelled; the screen
    // drops a result it no longer wants. Register it if previews get slow.
    run_pipeline(
        &input,
        &output,
        &rules,
        &options,
        &crate::engine::pipeline::CancelToken::new(),
    )?;
    let bytes = std::fs::read(&output)?;

    let mut preview = RedactedPreview {
        generation,
        kind: "text",
        docx_base64: None,
        segments: Vec::new(),
    };
    match extension.as_str() {
        "pdf" | "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "gif" => preview.kind = "pages",
        "docx" => {
            preview.kind = "docx";
            preview.docx_base64 = Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
        }
        _ => {
            let mut adapter = crate::formats::select_adapter(&output)?;
            adapter.open()?;
            preview.segments = adapter
                .segments()
                .into_iter()
                .enumerate()
                .map(|(index, segment)| PreviewSegment {
                    segment_id: segment.segment_id,
                    segment_type: segment.segment_type,
                    page: (index + 1) as u32,
                    content: segment.content,
                })
                .collect();
        }
    }
    let mut held = session
        .redacted_preview
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    // A newer build has started since this one: its result is the one to keep.
    if session
        .preview_builds
        .load(std::sync::atomic::Ordering::SeqCst)
        == generation
    {
        *held = Some((generation, extension, bytes));
    }
    Ok(preview)
}

/// Forget the held preview.
pub fn drop_preview(session: &Session) -> Result<()> {
    *session
        .redacted_preview
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)? = None;
    Ok(())
}

/// One page of the held preview as a PNG.
#[tauri::command(async)]
pub fn render_redacted_page(
    generation: u64,
    page: u32,
    max_width_px: u32,
    session: State<'_, Session>,
) -> std::result::Result<PagePreview, crate::error::ErrorPayload> {
    render_redacted_page_impl(generation, page, max_width_px, &session).map_err(Into::into)
}

/// Draw one page of the held preview. The file exists only while it is drawn.
pub fn render_redacted_page_impl(
    generation: u64,
    page: u32,
    max_width_px: u32,
    session: &Session,
) -> Result<PagePreview> {
    let (held, extension, bytes) = session
        .redacted_preview
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone()
        .ok_or(RedactifyError::InvalidDocument)?;
    if held != generation {
        return Err(RedactifyError::InvalidDocument);
    }
    let folder = tempfile::tempdir()?;
    let path = folder.path().join(format!("preview.{extension}"));
    std::fs::write(&path, bytes)?;
    crate::formats::regions::render_preview(&path, page, max_width_px)
}

/// Apply the active rules and write the redacted document (PRD section 8.1).
///
/// `async` so the work runs off the main thread, or `cancel_job` could never be
/// delivered while the job it cancels is still running (TRD section 22).
#[tauri::command(async)]
pub fn apply_redactions(
    request: RedactionRequest,
    job_id: String,
    session: State<'_, Session>,
) -> std::result::Result<RedactionResponse, crate::error::ErrorPayload> {
    apply_redactions_impl(request, &job_id, &session).map_err(Into::into)
}

/// Apply the active rules and any drawn boxes, write the redacted document and
/// verify it (PRD section 8.1).
pub fn apply_redactions_impl(
    request: RedactionRequest,
    job_id: &str,
    session: &Session,
) -> Result<RedactionResponse> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let input = validate_path(&request.document_id, allowed_root.as_deref())?;
    let output: PathBuf = resolve_output(&request.output_path, session)?;

    if input == output {
        // Redacting a document into itself would overwrite the only copy of
        // the original with its own redaction. There is no configuration in
        // which that is what a user wants from this tool.
        return Err(RedactifyError::PathNotPermitted);
    }

    // Session rules plus job-scoped reference-list rules (DEF-3, TRD 10.1).
    let rules = crate::commands::reference::active_rules(session)?;

    // Boxes the user drew for this document (TRD 80). A box is something to
    // do, so a job with boxes and no rules is not an empty job.
    let regions = crate::commands::regions::regions_for(&input, session)?;

    if rules.is_empty() && regions.is_empty() {
        // Redacting with no rules would silently produce a copy, which the
        // user could mistake for a sanitised document.
        return Err(RedactifyError::InvalidRule(
            "At least one enabled rule is required before redacting.".to_string(),
        ));
    }

    // A reversible job writes a recovery container.
    // When the replacement mode is `labelled` and the format is rehydration-rated,
    // the container supports rehydration (restoring approved values into an
    // AI-modified document). Other reversible jobs restore strictly only (exact
    // hash match required).
    let reversible = request.mode != RedactionMode::Irreversible;
    let labelled_reversible = reversible
        && matches!(
            request.replacement_mode,
            Some(ReplacementMode::Labelled { .. })
        );
    // TRD 37.5 (DEV-15): only a rated format is rehydration-capable. A
    // labelled reversible job in another format writes a standard container
    // (strict restore only) and says so in its warnings.
    let rehydration_capable =
        labelled_reversible && crate::restoration::is_rehydration_rated(&input);
    // Settings are checked before the password, so a bad prefix is reported first.
    let job_regions = regions.clone();
    let shared = job_options(&request, &input, regions, session)?;
    if reversible && request.password.as_deref().unwrap_or("").is_empty() {
        // Not `EncryptionError`: nothing has been encrypted yet, and the user
        // can fix this by supplying a password. The two cases need different
        // messages or the UI can only say "Encryption failed."
        return Err(RedactifyError::PasswordRequired);
    }

    // A reversible PDF job supports any mode (TRD section 38.1.2 and 64).
    // A variable-length tag changes the line geometry (TRD section 29.1), and
    // restoration searches for the tag to put the value back -- which cannot
    // put the geometry back. However, the user's explicit choice always wins,
    // and the mode is persisted per-job.

    let options = PipelineOptions {
        password: request.password.clone(),
        allowed_root,
        ..shared
    };

    let (cancel, job) = crate::commands::JobGuard::register(
        session,
        job_id,
        crate::commands::jobs::JobOperation::Redact,
    )?;

    cancel.check()?;

    let mut outcome = run_pipeline(&input, &output, &rules, &options, &cancel)?;
    if labelled_reversible && !rehydration_capable {
        // TRD 37.5 (DEV-15): said where the user reads the job's outcome.
        let notice = "This format is not rated for rehydration, so this job is not \
                      rehydration-capable: the recovery file restores the exact redacted \
                      document only."
            .to_string();
        if let Some(report) = outcome.verification.as_mut() {
            report
                .warnings
                .push(crate::models::VerificationWarning::notice(notice.clone()));
        }
        outcome.warnings.push(notice);
    }

    // Remember the exact tags this run wrote. Verification uses them to tell a
    // tag this tool wrote from residual content, without guessing from a
    // prefix (TRD section 38.1.1.2). Recorded for irreversible jobs too, which
    // have no recovery mapping but still need their tags recognised.
    session
        .written_tags
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .insert(
            output.to_string_lossy().to_string(),
            outcome.written_tag_record.clone(),
        );
    // F34: so "Verify Redaction" re-runs the drawn-box check on this output.
    session
        .written_regions
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .insert(output.to_string_lossy().to_string(), job_regions);

    // Write the job's own container next to the output. The mapping is not
    // kept in the session (TRD 53, DEV-3): it is dropped, and its values
    // wiped, when `outcome` goes out of scope. "Save Recovery File" copies this
    // container instead of rebuilding one.
    if let Some(mapping) = &outcome.recovery_mapping {
        let container = crate::recovery::job_container_path(&output);
        if let Err(error) = crate::recovery::create_recovery_file(
            &container,
            mapping,
            request.password.as_deref().unwrap_or_default(),
        ) {
            // TRD 22 (DEV-4): a reversible job whose container could not
            // be written has no way back, so its output is not left behind as
            // if the job had succeeded.
            let _ = std::fs::remove_file(&output);
            return Err(error);
        }
    }

    job.complete();
    Ok(RedactionResponse {
        job_id: job_id.to_string(),
        match_count: outcome.matches.len(),
        warning_count: outcome.warnings.len(),
        status: "Completed".to_string(),
        verification: outcome.verification,
        placeholders: outcome.placeholders,
    })
}

/// Cancel an in-flight job (TRD section 22).
#[tauri::command]
pub fn cancel_job(
    job_id: String,
    session: State<'_, Session>,
) -> std::result::Result<bool, crate::error::ErrorPayload> {
    cancel_job_impl(&job_id, &session).map_err(Into::into)
}

/// Cancel an in-flight job (TRD section 22).
pub fn cancel_job_impl(job_id: &str, session: &Session) -> Result<bool> {
    let guard = session
        .jobs
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    match guard.get(job_id) {
        Some(token) => {
            token.cancel();
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Copy the redacted document to a user-chosen location (PRD FR-004).
///
/// `async` so copying a large document runs off the main thread (UI spec
/// section 30: long-running operations must not block the UI).
#[tauri::command(async)]
pub fn save_redacted_document(
    source: String,
    destination: String,
    session: State<'_, Session>,
) -> std::result::Result<String, crate::error::ErrorPayload> {
    save_redacted_document_impl(&source, &destination, &session).map_err(Into::into)
}

/// Copy a redacted document to another path. The two paths must differ.
pub fn save_redacted_document_impl(
    source: &str,
    destination: &str,
    session: &Session,
) -> Result<String> {
    let allowed_root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();

    let source = validate_path(source, allowed_root.as_deref())?;
    let destination = resolve_output(destination, session)?;

    if source == destination {
        return Err(RedactifyError::InvalidDocument);
    }

    std::fs::copy(&source, &destination)?;
    Ok(destination.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview_session(body: &str) -> (Session, tempfile::TempDir, RedactionRequest) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.txt");
        std::fs::write(&path, body).unwrap();
        let session = Session::in_temp();
        session
            .rules
            .lock()
            .unwrap()
            .push(crate::models::RedactionRule {
                id: "r1".to_string(),
                name: "secret".to_string(),
                pattern: "SECRET".to_string(),
                match_type: crate::models::MatchType::Literal,
                enabled: true,
                category: crate::models::RuleCategory::Custom,
                ..Default::default()
            });
        let request = RedactionRequest {
            document_id: path.to_string_lossy().to_string(),
            mode: crate::models::RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: dir.path().join("out.txt").to_string_lossy().to_string(),
            password: None,
            format_options: crate::formats::FormatOptions::default(),
            replacement_mode: Some(crate::engine::replacement::labelled_with_default_prefix()),
            ocr_enabled: false,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        };
        (session, dir, request)
    }

    #[test]
    fn preview_text_equals_export_text() {
        let (session, dir, request) = preview_session("The SECRET code, SECRET again");
        let preview = build_redacted_preview_impl(request.clone(), &session).unwrap();
        apply_redactions_impl(request, "job-export", &session).unwrap();
        let exported = std::fs::read_to_string(dir.path().join("out.txt")).unwrap();
        let shown: String = preview
            .segments
            .iter()
            .map(|s| s.content.as_str())
            .collect();
        assert!(shown.contains("[RDT-"), "{shown}");
        assert_eq!(shown.trim_end(), exported.trim_end());
    }

    #[test]
    fn preview_writes_nothing_beside_the_source_and_leaves_it_unchanged() {
        let (session, dir, request) = preview_session("The SECRET code");
        build_redacted_preview_impl(request, &session).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("in.txt")).unwrap(),
            "The SECRET code"
        );
        assert!(session.written_tags.lock().unwrap().is_empty());
    }

    #[test]
    fn preview_refuses_with_no_rules_or_boxes() {
        let (session, _dir, request) = preview_session("The SECRET code");
        session.rules.lock().unwrap().clear();
        let result = build_redacted_preview_impl(request, &session);
        assert!(matches!(result, Err(RedactifyError::InvalidRule(_))));
    }

    #[test]
    fn closing_the_document_drops_the_preview() {
        let (session, _dir, request) = preview_session("The SECRET code");
        build_redacted_preview_impl(request, &session).unwrap();
        assert!(session.redacted_preview.lock().unwrap().is_some());
        crate::commands::document::close_document_impl(&session).unwrap();
        assert!(session.redacted_preview.lock().unwrap().is_none());
    }

    #[test]
    fn reversible_labelled_preview_equals_export_with_tag_shaped_source_text() {
        let (session, dir, mut request) =
            preview_session("Old [RDT-ENTITY-0001] note. The SECRET code, SECRET again");
        request.mode = crate::models::RedactionMode::Reversible;
        request.password = Some("correct-horse-battery".into());
        let preview = build_redacted_preview_impl(request.clone(), &session).unwrap();
        apply_redactions_impl(request, "job-export", &session).unwrap();
        let exported = std::fs::read_to_string(dir.path().join("out.txt")).unwrap();
        let shown: String = preview
            .segments
            .iter()
            .map(|s| s.content.as_str())
            .collect();
        // A reversible file ends with a job marker whose id is new for every run.
        let without_id = |text: &str| {
            let (body, id) = text
                .trim_end()
                .rsplit_once("redactify-job:")
                .expect("a job marker");
            assert_eq!(id.len(), 64);
            body.to_string()
        };
        assert_eq!(without_id(&shown), without_id(&exported));
        assert!(shown.contains("[RDT-ENTITY-0002]"), "{shown}");
    }

    #[test]
    fn a_page_from_an_older_preview_is_refused() {
        let (session, dir, mut request) = preview_session("The SECRET code");
        std::fs::write(dir.path().join("in.txt"), "The SECRET code").unwrap();
        request.output_path = "preview.txt".to_string();
        let first = build_redacted_preview_impl(request.clone(), &session).unwrap();
        let second = build_redacted_preview_impl(request, &session).unwrap();
        assert!(second.generation > first.generation);
        assert!(matches!(
            render_redacted_page_impl(first.generation, 1, 600, &session),
            Err(RedactifyError::InvalidDocument)
        ));
    }

    #[test]
    fn a_bad_prefix_is_reported_before_a_missing_password() {
        let (session, _dir, mut request) = preview_session("The SECRET code");
        request.mode = crate::models::RedactionMode::Reversible;
        request.password = None;
        request.replacement_mode = Some(ReplacementMode::Labelled {
            prefix: "bad prefix!".to_string(),
        });
        let result = apply_redactions_impl(request, "job-x", &session);
        assert!(
            matches!(result, Err(RedactifyError::InvalidSettings(_))),
            "{result:?}"
        );
    }

    #[test]
    fn render_redacted_page_refuses_without_a_preview() {
        let result = render_redacted_page_impl(1, 1, 600, &Session::in_temp());
        assert!(matches!(result, Err(RedactifyError::InvalidDocument)));
    }

    #[test]
    fn cancelled_scan_returns_cancelled_and_leaves_jobs_empty() {
        let session = Session::in_temp();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.txt");
        std::fs::write(&path, "The SECRET code").unwrap();

        let cancel = crate::engine::pipeline::CancelToken::new();
        cancel.cancel();
        session
            .jobs
            .lock()
            .expect("jobs")
            .insert("job-x".to_string(), cancel);
        let result = scan_document_impl(path.to_str().unwrap(), "job-x", &session);
        assert!(matches!(result, Err(RedactifyError::Cancelled)));
        assert!(session.jobs.lock().expect("jobs").is_empty());
    }

    /// A pre-cancelled job (token cancelled before the job starts) returns
    /// `Cancelled` and leaves the jobs registry empty. This tests the
    /// cancellation plumbing, not OCR cancellation specifically (which is
    /// covered by `formats::ocr::tests::recognise_with_cancel_returns_cancelled_when_token_pre_cancelled`,
    /// `formats::image::tests::image_adapter_open_returns_cancelled_when_token_pre_cancelled`,
    /// and `formats::docx::tests::docx_adapter_open_returns_cancelled_when_token_pre_cancelled`).
    #[test]
    fn a_pre_cancelled_job_returns_cancelled_and_leaves_jobs_empty() {
        let session = Session::in_temp();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.png");

        // Create an image with text the OCR engine can read.
        let image = crate::formats::ocr::test_support::text_image("SECRET");
        image.save(&path).unwrap();

        // Add a rule that matches the text in the image.
        session
            .rules
            .lock()
            .expect("rules")
            .push(crate::models::RedactionRule {
                id: "r1".to_string(),
                name: "secret".to_string(),
                pattern: "SECRET".to_string(),
                match_type: crate::models::MatchType::Literal,
                case_sensitive: true,
                whole_word: false,
                enabled: true,
                replacement: None,
                category: crate::models::RuleCategory::Custom,
                priority: 0,
                confidence: None,
                label: None,
                ..Default::default()
            });

        let cancel = crate::engine::pipeline::CancelToken::new();
        cancel.cancel();
        session
            .jobs
            .lock()
            .expect("jobs")
            .insert("job-ocr-cancelled".to_string(), cancel);

        let request = RedactionRequest {
            document_id: path.to_string_lossy().to_string(),
            mode: crate::models::RedactionMode::Irreversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: dir.path().join("out.png").to_string_lossy().to_string(),
            password: None,
            format_options: crate::formats::FormatOptions::default(),
            replacement_mode: None,
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        };

        let result = apply_redactions_impl(request, "job-ocr-cancelled", &session);
        assert!(matches!(result, Err(RedactifyError::Cancelled)));
        assert!(session.jobs.lock().expect("jobs").is_empty());
    }

    #[test]
    fn a_scan_cancelled_from_another_thread_mid_flight_returns_cancelled() {
        // The pre-cancelled test above proves the check and the cleanup. This
        // one proves the timing: the cancel is delivered while the scan is
        // still walking segments, not before it starts (TRD section 22). A
        // wide CSV gives one segment per non-empty cell, so the loop has
        // enough checkpoints that the cancel lands mid-flight.
        let session = Session::in_temp();
        let dir = tempfile::tempdir().unwrap();
        let mut csv = String::new();
        for row in 0..200_000 {
            csv.push_str(&format!("row{row},value{row},SECRET\n"));
        }
        let path = dir.path().join("big.csv");
        std::fs::write(&path, &csv).unwrap();
        session
            .rules
            .lock()
            .expect("rules")
            .push(crate::models::RedactionRule {
                id: "r1".to_string(),
                name: "secret".to_string(),
                pattern: "SECRET".to_string(),
                match_type: crate::models::MatchType::Literal,
                case_sensitive: true,
                whole_word: false,
                enabled: true,
                replacement: None,
                category: crate::models::RuleCategory::Custom,
                priority: 0,
                confidence: None,
                label: None,
                ..Default::default()
            });

        std::thread::scope(|scope| {
            let canceller = scope.spawn(|| {
                // Wait until the job has registered its token, then cancel:
                // the segment loop is still running at this point.
                while !session.jobs.lock().expect("jobs").contains_key("job-mid") {
                    std::thread::yield_now();
                }
                assert!(cancel_job_impl("job-mid", &session).expect("cancel is delivered"));
            });
            let result = scan_document_impl(path.to_str().unwrap(), "job-mid", &session);
            canceller.join().expect("canceller thread");
            assert!(matches!(result, Err(RedactifyError::Cancelled)));
        });
        // The guard removed the token however the job ended.
        assert!(session.jobs.lock().expect("jobs").is_empty());
    }

    #[test]
    fn a_docx_scan_reports_word_paragraph_run_locations() {
        // TRD section 12: a DOCX match's location names the paragraph and run
        // it came from, not Word { 0, 0 }.
        let session = Session::in_temp();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.docx");
        crate::formats::test_support::write_docx(
            &path,
            concat!(
                "<w:document><w:body>",
                "<w:p><w:r><w:t>first </w:t></w:r><w:r><w:t>SECRET</w:t></w:r></w:p>",
                "<w:p><w:r><w:t>second </w:t></w:r><w:r><w:t>SECRET</w:t></w:r></w:p>",
                "</w:body></w:document>",
            ),
            &[],
        );
        session
            .rules
            .lock()
            .expect("rules")
            .push(crate::models::RedactionRule {
                id: "r1".to_string(),
                name: "secret".to_string(),
                pattern: "SECRET".to_string(),
                match_type: crate::models::MatchType::Literal,
                case_sensitive: true,
                whole_word: false,
                enabled: true,
                replacement: None,
                category: crate::models::RuleCategory::Custom,
                priority: 0,
                confidence: None,
                label: None,
                ..Default::default()
            });

        let result =
            scan_document_impl(path.to_str().unwrap(), "job-loc", &session).expect("the scan runs");
        assert_eq!(result.matches.len(), 2);
        let mut locations = result
            .matches
            .iter()
            .map(|m| match &m.location {
                crate::models::DocumentLocation::Word { paragraph, run } => (*paragraph, *run),
                other => panic!("expected a Word location, got {other:?}"),
            })
            .collect::<Vec<_>>();
        locations.sort();
        assert_eq!(locations, vec![(1, 1), (2, 1)]);
    }

    fn request_json(extra: &str) -> String {
        // A non-PDF document, so these exercise the general default. The PDF
        // default is asserted separately, because a PDF deliberately resolves
        // differently (TRD section 64).
        format!(
            r#"{{"document_id":"in.txt","mode":"irreversible","replacement_tag":"[REDACTED]",
                "output_path":"out.txt","password":null{extra}}}"#
        )
    }

    #[test]
    fn a_request_without_a_replacement_mode_still_deserialises() {
        // An older caller does not send the field. It must fall back to the
        // legacy behaviour rather than failing the whole job.
        let request: RedactionRequest =
            serde_json::from_str(&request_json("")).expect("an older request");

        assert_eq!(request.replacement_mode, None);
        assert_eq!(
            request.resolved_replacement_mode(),
            ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            }
        );
    }

    #[test]
    fn a_legacy_request_keeps_its_custom_tag() {
        let request: RedactionRequest = serde_json::from_str(
            r#"{"document_id":"in.txt","mode":"irreversible","replacement_tag":"[GONE]",
                "output_path":"out.txt","password":null}"#,
        )
        .expect("a legacy request with a custom tag");

        assert_eq!(
            request.resolved_replacement_mode(),
            ReplacementMode::Fixed {
                value: "[GONE]".to_string(),
            }
        );
    }

    #[test]
    fn an_explicit_mode_overrides_the_legacy_tag() {
        // Two sources of truth for one decision would let them disagree, so
        // the mode wins and the tag is ignored.
        let request: RedactionRequest =
            serde_json::from_str(&request_json(r#","replacement_mode":{"kind":"labelled"}"#))
                .expect("a labelled request");

        assert_eq!(
            request.resolved_replacement_mode(),
            ReplacementMode::Labelled {
                prefix: "RDT".to_string()
            }
        );
    }

    #[test]
    fn a_labelled_mode_carries_the_prefix_the_user_set() {
        // The prefix lives inside the mode, so a prefix the frontend sends is
        // the prefix the tag is written with. It used to be a field of its own
        // that the request ignored, so the control had no effect.
        let request: RedactionRequest = serde_json::from_str(&request_json(
            r#","replacement_mode":{"kind":"labelled","prefix":"GONE"}"#,
        ))
        .expect("a labelled request with a prefix");

        assert_eq!(
            request.resolved_replacement_mode(),
            ReplacementMode::Labelled {
                prefix: "GONE".to_string()
            }
        );
    }

    fn pdf_request_json(extra: &str) -> String {
        format!(
            r#"{{"document_id":"in.pdf","mode":"irreversible","replacement_tag":"[REDACTED]",
                "output_path":"out.pdf","password":null{extra}}}"#
        )
    }

    #[test]
    fn a_pdf_job_defaults_to_blanking() {
        // TRD section 64: a PDF job continues to use `blank`
        // unless the user overrides it. A fixed tag of a different length
        // would disturb the layout, which blanking preserves.
        let request: RedactionRequest =
            serde_json::from_str(&pdf_request_json("")).expect("a pdf request");

        assert_eq!(
            request.resolved_replacement_mode(),
            ReplacementMode::Blank { fill: ' ' }
        );
    }

    #[test]
    fn a_pdf_job_honours_an_explicit_mode() {
        let request: RedactionRequest = serde_json::from_str(&pdf_request_json(
            r#","replacement_mode":{"kind":"labelled"}"#,
        ))
        .expect("a labelled pdf request");

        assert_eq!(
            request.resolved_replacement_mode(),
            ReplacementMode::Labelled {
                prefix: "RDT".to_string()
            }
        );
    }

    #[test]
    fn a_pdf_extension_is_matched_case_insensitively() {
        let request: RedactionRequest = serde_json::from_str(
            r#"{"document_id":"Report.PDF","mode":"irreversible",
                "replacement_tag":"[REDACTED]","output_path":"out.pdf","password":null}"#,
        )
        .expect("an uppercase pdf request");

        assert_eq!(
            request.resolved_replacement_mode(),
            ReplacementMode::Blank { fill: ' ' }
        );
    }

    #[test]
    fn a_non_pdf_job_still_defaults_to_the_fixed_tag() {
        let request: RedactionRequest =
            serde_json::from_str(&request_json("")).expect("a text request");

        assert_eq!(
            request.resolved_replacement_mode(),
            ReplacementMode::Fixed {
                value: "[REDACTED]".to_string()
            }
        );
    }

    #[test]
    fn a_request_can_ask_for_labelled_replacement() {
        let request: RedactionRequest =
            serde_json::from_str(&request_json(r#","replacement_mode":{"kind":"labelled"}"#))
                .expect("a labelled request");

        assert_eq!(
            request.replacement_mode,
            Some(ReplacementMode::Labelled {
                prefix: "RDT".to_string()
            })
        );
    }

    #[test]
    fn a_request_can_ask_for_a_fixed_tag() {
        let request: RedactionRequest = serde_json::from_str(&request_json(
            r#","replacement_mode":{"kind":"fixed","value":"[GONE]"}"#,
        ))
        .expect("a fixed request");

        assert_eq!(
            request.replacement_mode,
            Some(ReplacementMode::Fixed {
                value: "[GONE]".to_string(),
            })
        );
    }

    /// A rule for the literal word `SECRET`.
    fn secret_rule() -> crate::models::RedactionRule {
        crate::models::RedactionRule {
            id: "rule-secret".to_string(),
            name: "SECRET".to_string(),
            pattern: "SECRET".to_string(),
            match_type: crate::models::MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: None,
            category: crate::models::RuleCategory::Custom,
            priority: 0,
            confidence: None,
            label: None,
            ..Default::default()
        }
    }

    /// A reversible request against a real file on disk.
    fn reversible_request(
        input: &std::path::Path,
        output: &std::path::Path,
        password: Option<&str>,
    ) -> RedactionRequest {
        RedactionRequest {
            document_id: input.to_string_lossy().to_string(),
            mode: crate::models::RedactionMode::Reversible,
            replacement_tag: "[REDACTED]".to_string(),
            output_path: output.to_string_lossy().to_string(),
            password: password.map(crate::crypto::Secret::from),
            format_options: crate::formats::FormatOptions::default(),
            replacement_mode: None,
            ocr_enabled: true,
            placeholder_config: None,
            residual_warnings_enabled: true,
            residual_name_threshold: 2,
        }
    }

    /// The single OCR switch is on when the caller sends none, matching the
    /// settings default (TRD section 56). A build that knows no OCR field must
    /// not silently leave every picture uninspected.
    #[test]
    fn a_request_without_the_ocr_switch_runs_with_ocr_on() {
        let json = r#"{
            "document_id": "C:\\in\\report.pdf",
            "mode": "irreversible",
            "replacement_tag": "[REDACTED]",
            "output_path": "C:\\out\\report.pdf"
        }"#;

        let request: RedactionRequest = serde_json::from_str(json).expect("an older request");

        assert!(request.ocr_enabled);
    }

    /// A session holding one enabled rule, as `set_rules` would leave it.
    fn session_with_secret_rule() -> Session {
        let session = Session::in_temp();
        session
            .rules
            .lock()
            .expect("the rules mutex")
            .push(secret_rule());
        session
    }

    /// The reported defect.
    ///
    /// A reversible job was started with no password, and the user was told
    /// only that "Encryption failed." — a message with no action in it. The
    /// refusal is correct; the error was not.
    #[test]
    fn a_reversible_job_without_a_password_is_refused_as_such() {
        let directory = tempfile::tempdir().expect("a temp directory");
        let input = directory.path().join("in.txt");
        let output = directory.path().join("out.txt");
        std::fs::write(&input, "SECRET").expect("the input");

        let session = session_with_secret_rule();
        let request = reversible_request(&input, &output, None);

        let result = apply_redactions_impl(request, "job-1", &session);

        assert!(
            matches!(result, Err(RedactifyError::PasswordRequired)),
            "a missing password must be reported as a missing password"
        );
        assert!(!output.exists(), "a refused job must not write a document");
    }

    /// The other half: with a password, the job runs, writes a container beside
    /// the output, and that container restores the original exactly.
    ///
    /// Asserting the restore is the point. A container can be written, decrypt
    /// correctly, and still restore nothing — which is what an empty mapping
    /// produced before the mapping was recorded per segment.
    #[test]
    fn a_reversible_job_with_a_password_writes_a_restorable_container() {
        let directory = tempfile::tempdir().expect("a temp directory");
        let input = directory.path().join("in.txt");
        let output = directory.path().join("out.txt");
        let original = "before SECRET after";
        std::fs::write(&input, original).expect("the input");

        let session = session_with_secret_rule();
        let password = "correct-horse-battery";
        let request = reversible_request(&input, &output, Some(password));

        let response =
            apply_redactions_impl(request, "job-2", &session).expect("the job should run");
        assert_eq!(response.match_count, 1, "the rule should match once");

        let redacted = std::fs::read_to_string(&output).expect("the output");
        assert!(
            !redacted.contains("SECRET"),
            "the value must be gone from the output"
        );
        assert!(
            redacted.contains("[REDACTED]"),
            "the configured tag must be written, not a blank"
        );

        // The container is written beside the output, named after it.
        let container = output.with_extension("txt.rcpt");
        assert!(
            container.is_file(),
            "expected a recovery container at {}",
            container.display()
        );

        // It must restore, not merely authenticate.
        let payload =
            crate::recovery::read_recovery_file(&container, password).expect("the container");
        assert_eq!(payload.redactions.len(), 1);

        let restored = crate::recovery::restore_text(&redacted, &payload.redactions)
            .expect("the restore should find its tag");
        assert_eq!(restored, original, "the original text must come back");
    }

    /// An irreversible job takes no password, so it must not be asked for one.
    #[test]
    fn an_irreversible_job_does_not_require_a_password() {
        let directory = tempfile::tempdir().expect("a temp directory");
        let input = directory.path().join("in.txt");
        let output = directory.path().join("out.txt");
        std::fs::write(&input, "SECRET").expect("the input");

        let session = session_with_secret_rule();
        let mut request = reversible_request(&input, &output, None);
        request.mode = crate::models::RedactionMode::Irreversible;

        apply_redactions_impl(request, "job-1", &session)
            .expect("an irreversible job needs no password");

        assert!(output.is_file());
        assert!(
            !output.with_extension("txt.rcpt").exists(),
            "an irreversible job must write no recovery container"
        );
    }

    /// A reversible PDF job accepts every replacement mode (TRD sections 38.1.2
    /// and 64).
    ///
    /// The mode is a per-job choice and restoration is format-aware, so no mode
    /// is refused for a PDF. The document here is not a valid PDF, so the run
    /// stops at the parse; the point of the test is that it does NOT stop at
    /// the mode.
    #[test]
    fn a_reversible_pdf_accepts_every_mode() {
        let directory = tempfile::tempdir().expect("a temp directory");
        let input = directory.path().join("in.pdf");
        let output = directory.path().join("out.pdf");
        std::fs::write(&input, "%PDF-1.5\n").expect("the input");

        let session = session_with_secret_rule();
        for mode in [
            ReplacementMode::Blank { fill: ' ' },
            ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            },
            ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            },
        ] {
            let mut request = reversible_request(&input, &output, Some("correct-horse-battery"));
            request.replacement_mode = Some(mode.clone());
            let result = apply_redactions_impl(request, "job-3", &session);
            assert!(
                !matches!(result, Err(RedactifyError::UnsupportedReplacementMode(_))),
                "a reversible PDF with {} must not be refused, got {result:?}",
                mode.name()
            );
        }
    }

    /// WP3: the output must never land on the input.
    ///
    /// A destination equal to the source would overwrite the only copy of the
    /// original with its own redaction, which is the one mistake this tool can
    /// never make. The save dialog makes this hard for a GUI user, but the
    /// command layer is the boundary and must enforce it itself.
    #[test]
    fn a_job_whose_output_equals_its_input_is_refused() {
        let directory = tempfile::tempdir().expect("a temp directory");
        let input = directory.path().join("in.txt");
        let original = "before SECRET after";
        std::fs::write(&input, original).expect("the input");

        let session = session_with_secret_rule();
        let mut request = reversible_request(&input, &input, None);
        request.mode = crate::models::RedactionMode::Irreversible;

        let result = apply_redactions_impl(request, "job-3", &session);
        assert!(
            result.is_err(),
            "an output that names the input must be refused"
        );
        assert_eq!(
            std::fs::read_to_string(&input).unwrap(),
            original,
            "the original must be untouched"
        );
    }

    /// WP3: a failed job leaves no partial output.
    ///
    /// A half-written file at the destination could be mistaken for a
    /// sanitised document, which is worse than no file at all (TRD section
    /// 22: a cancelled job never reports success and never leaves a partial
    /// output behind).
    #[test]
    fn a_failed_job_leaves_no_partial_output() {
        let directory = tempfile::tempdir().expect("a temp directory");
        // Content that is NOT parseable as its extension's format: the run
        // must stop at the parse rather than produce any output.
        let input = directory.path().join("broken.csv");
        std::fs::write(&input, "field\n\"unterminated quote to the end").expect("the input");
        let output = directory.path().join("out.csv");

        let session = session_with_secret_rule();
        let mut request = reversible_request(&input, &output, None);
        request.mode = crate::models::RedactionMode::Irreversible;

        let _ = apply_redactions_impl(request, "job-5", &session);
        assert!(
            !output.exists(),
            "a job that fails before the save must leave no output behind"
        );
    }

    /// WP2/WP3: a second conversion into the SAME output replaces the first
    /// job's recorded tags, so a stale verdict can never survive for a file
    /// whose content has changed.
    #[test]
    fn a_second_conversion_replaces_the_recorded_tags_for_its_output() {
        let directory = tempfile::tempdir().expect("a temp directory");
        // Resolved, as the app resolves paths: the temp folder is a short 8.3 name on
        // CI's Windows machines and a symlink on macOS.
        let root = dunce::canonicalize(directory.path()).expect("resolved");
        let input = root.join("in.txt");
        std::fs::write(&input, "SECRET").expect("the input");
        let output = root.join("out.txt");

        let session = session_with_secret_rule();
        let mut first = reversible_request(&input, &output, Some("correct-horse-battery"));
        first.replacement_mode = Some(ReplacementMode::Fixed {
            value: "[FIRST]".to_string(),
        });
        apply_redactions_impl(first, "job-6", &session).expect("the first job");

        let mut second = reversible_request(&input, &output, Some("correct-horse-battery"));
        second.replacement_mode = Some(ReplacementMode::Fixed {
            value: "[SECOND]".to_string(),
        });
        apply_redactions_impl(second, "job-7", &session).expect("the second job");

        let recorded = session
            .written_tags
            .lock()
            .expect("the tags mutex")
            .get(output.to_string_lossy().as_ref())
            .cloned()
            .expect("tags for the output");
        assert_eq!(
            recorded.tags(),
            vec!["[SECOND]"],
            "the newest job's tags win"
        );

        // The text on disk no longer contains the first tag, so a verifier
        // holding the first job's tags would report a residual match for
        // `[FIRST]` -- which the recorded-set replacement prevents.
        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("[SECOND]"));
        assert!(!content.contains("[FIRST]"));
    }

    /// The searchable text of a document, without its metadata segment.
    fn extract_text(path: &std::path::Path) -> String {
        let mut adapter = crate::formats::select_adapter(path).expect("an adapter");
        adapter.open().expect("the document should open");
        adapter
            .segments()
            .iter()
            .filter(|segment| segment.segment_type != "pdf_metadata")
            .map(|segment| segment.content.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A reversible PDF round-trips through the encrypted container in both tag
    /// modes: the original words come back (TRD sections 39 and 64).
    ///
    /// A tag is a different length to the value it replaced, so the PDF adapter
    /// has to be told which tag becomes which value. Before that was wired
    /// through, restoring a tagged PDF blanked the tags and reported success --
    /// the value was gone for good while the interface said it had been
    /// restored.
    #[test]
    fn a_reversible_pdf_round_trips_in_a_tag_mode() {
        use crate::commands::recovery::{restore_document_impl, RestoreRequest};

        let input = crate::test_inputs::test_pdf();
        let password = "correct-horse-battery";

        for mode in [
            ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            },
            ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            },
            ReplacementMode::Blank { fill: ' ' },
        ] {
            let directory = tempfile::tempdir().expect("a temp directory");
            let output = directory.path().join("out.pdf");

            let session = Session::in_temp();
            session
                .rules
                .lock()
                .expect("the rules mutex")
                .push(crate::models::RedactionRule {
                    id: "rule-proposal".to_string(),
                    name: "proposal".to_string(),
                    pattern: "proposal".to_string(),
                    match_type: crate::models::MatchType::Literal,
                    case_sensitive: false,
                    whole_word: false,
                    enabled: true,
                    replacement: None,
                    category: crate::models::RuleCategory::Custom,
                    priority: 0,
                    confidence: None,
                    label: None,
                    ..Default::default()
                });

            let mut request = reversible_request(&input, &output, Some(password));
            request.replacement_mode = Some(mode.clone());
            apply_redactions_impl(request, "job-7", &session).expect("the redaction should run");

            let container = output.with_extension("pdf.rcpt");
            assert!(
                container.is_file(),
                "expected a recovery container at {}",
                container.display()
            );

            let restored_path = directory.path().join("restored.pdf");
            restore_document_impl(
                RestoreRequest {
                    redacted_path: output.to_string_lossy().to_string(),
                    recovery_path: container.to_string_lossy().to_string(),
                    password: password.into(),
                    output_path: restored_path.to_string_lossy().to_string(),
                },
                &session,
            )
            .expect("the restore should run");

            let redacted_text = extract_text(&output).to_lowercase();
            assert!(
                !redacted_text.contains("proposal"),
                "{}: the redacted document must not contain the word",
                mode.name()
            );

            // The restore must put the value back EXACTLY as it was, case
            // included.
            //
            // Checking only that the word reappears missed a real defect: a
            // case-insensitive rule numbers `Proposal` and `proposal` alike, and
            // pairing each entry with the LAST occurrence of its tag swapped
            // them, so the title read `proposal` and the deadline line read
            // `Proposal`. Both spellings were still present, so a `contains`
            // check passed while the document was wrong.
            //
            // The comparison ignores whitespace. Writing a tag splits the
            // operand it lands in and merges the kerning arrays around it, so
            // extraction can report `proposal :` where the original reported
            // `proposal:`. That is a segmentation difference, not a content
            // one. Comparing the non-whitespace characters still fails on a
            // dropped character (`Fund` restored as `Fun`) and on a wrong case,
            // which are the defects that matter.
            let original_text = extract_text(&input);
            let restored_text = extract_text(&restored_path);
            let original_chars: String = original_text
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let restored_chars: String = restored_text
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if restored_chars != original_chars {
                let first = original_chars
                    .chars()
                    .zip(restored_chars.chars())
                    .position(|(original, restored)| original != restored);
                let context = first.map_or_else(
                    || {
                        format!(
                            "lengths differ: original {} characters, restored {}",
                            original_chars.chars().count(),
                            restored_chars.chars().count()
                        )
                    },
                    |at| {
                        let from = at.saturating_sub(30);
                        let to = (at + 30).min(original_chars.len());
                        format!(
                            "first difference at character {at}: original {:?} vs restored {:?}",
                            &original_chars[from..to],
                            restored_chars.get(from..to).unwrap_or_default()
                        )
                    },
                );
                panic!(
                    "{}: the restored document must read exactly as the original ({context})",
                    mode.name()
                );
            }

            // The restore must also put the line GEOMETRY back, not only the
            // text.
            //
            // A restored document can read exactly while every word that
            // followed a tag stays where the tag pushed it, which renders as a
            // gap (a wider tag) or an overlap (a narrower one). The measured
            // defects were +113.1pt on a line whose tag landed at its start,
            // +19.03 on a heading, and -9.26 on a footer that then overlapped
            // itself; the running header of pages 2-17 was out by 1.59..3.47pt.
            // Comparing the x of every word on every page covers all of them.
            let original_words = crate::formats::pdf::page_word_positions(&input)
                .expect("the original's word positions");
            let restored_words = crate::formats::pdf::page_word_positions(&restored_path)
                .expect("the restored word positions");
            assert_eq!(
                original_words.len(),
                restored_words.len(),
                "{}: the page count must be preserved",
                mode.name()
            );
            for (page_index, (original_page, restored_page)) in
                original_words.iter().zip(restored_words.iter()).enumerate()
            {
                assert_eq!(
                    original_page.len(),
                    restored_page.len(),
                    "{}: page {} must keep every word",
                    mode.name(),
                    page_index + 1
                );
                for ((word, original_x), (restored_word, restored_x)) in
                    original_page.iter().zip(restored_page.iter())
                {
                    assert_eq!(
                        word,
                        restored_word,
                        "{}: page {} word order must be preserved",
                        mode.name(),
                        page_index + 1
                    );
                    let dx = (restored_x - original_x).abs();
                    assert!(
                        dx <= 0.01,
                        "{}: page {} word {word:?} moved {dx}pt (original {original_x}, restored {restored_x})",
                        mode.name(),
                        page_index + 1
                    );
                }
            }

            // Leave the artefacts behind when asked, so an external reader can
            // check the rendered result too.
            //
            // The comparison above reads the adapter's segment text. A person
            // reads the rendered page, and the two extractors segment words
            // differently -- a `TJ` array that the tag split can read as two
            // words in one and one word in the other -- so "the text matches"
            // and "the page looks right" are different claims.
            if let Ok(directory) = std::env::var("REDACTIFY_ROUNDTRIP_OUT") {
                let _ = std::fs::create_dir_all(&directory);
                let _ = std::fs::copy(
                    &restored_path,
                    std::path::Path::new(&directory).join(format!("restored-{}.pdf", mode.name())),
                );
                let _ = std::fs::copy(
                    &output,
                    std::path::Path::new(&directory).join(format!("redacted-{}.pdf", mode.name())),
                );
            }
        }
    }

    /// Every member of a package, as (name, bytes), in archive order.
    fn docx_members(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
        use std::io::Read as _;

        let file = std::fs::File::open(path).expect("the package");
        let mut archive = zip::ZipArchive::new(file).expect("a zip archive");
        let mut members = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).expect("an archive member");
            let name = entry.name().expect("a member name").to_string();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).expect("the member bytes");
            members.push((name, bytes));
        }
        members
    }

    /// Rehydration (the AI-assisted restore) puts each value back at the font
    /// and size it had, exactly as the exact restore does.
    ///
    /// A placeholder wider than its value is written in its own, smaller run
    /// (the fit). The AI-assisted restore used to write through the redaction
    /// path, which does not undo the fit, so restored words came back at the
    /// fitted size (9 pt instead of 12 pt in `test.docx`).
    #[test]
    fn rehydration_restores_the_value_at_its_original_font_and_size() {
        use crate::commands::ai_assisted::{ai_assisted_restore_impl, AiRestoreRequest};

        let directory = tempfile::tempdir().expect("a temp directory");
        let input = directory.path().join("in.docx");
        let document = concat!(
            "<w:document><w:body><w:p><w:r><w:rPr>",
            r#"<w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman"/><w:sz w:val="24"/>"#,
            "</w:rPr><w:t>SECRET</w:t></w:r></w:p></w:body></w:document>"
        );
        crate::formats::test_support::write_docx(&input, document, &[]);
        let original = docx_members(&input);

        let session = session_with_secret_rule();
        let password = "correct-horse-battery";
        let redacted = directory.path().join("redacted.docx");
        // Labelled placeholders, as the GUI sends them: the mode that makes a
        // reversible job rehydration-capable.
        let mut request = reversible_request(&input, &redacted, Some(password));
        request.replacement_mode = Some(ReplacementMode::Labelled {
            prefix: crate::engine::replacement::DEFAULT_LABEL_PREFIX.to_string(),
        });
        apply_redactions_impl(request, "job-docx-rehydrate-fit", &session)
            .expect("the job should run");
        let fitted = docx_members(&redacted);
        let body = |members: &[(String, Vec<u8>)]| {
            members
                .iter()
                .find(|(name, _)| name == "word/document.xml")
                .map(|(_, bytes)| String::from_utf8_lossy(bytes).to_string())
                .expect("the body part")
        };
        assert!(
            !body(&fitted).contains(r#"<w:sz w:val="24"/><w:t"#)
                && body(&fitted).contains("redactify:fit")
                || body(&fitted).contains("<w:szCs"),
            "the tag must have been fitted, or this test proves nothing"
        );

        let restored = directory.path().join("restored.docx");
        let response = ai_assisted_restore_impl(
            &AiRestoreRequest {
                returned_path: redacted.to_string_lossy().to_string(),
                recovery_path: redacted
                    .with_extension("docx.rcpt")
                    .to_string_lossy()
                    .to_string(),
                password: password.into(),
                output_path: restored.to_string_lossy().to_string(),
                decisions: Vec::new(),
                approval: crate::restoration::RestorationApproval::all(
                    &crate::recovery::read_recovery_file(
                        &redacted.with_extension("docx.rcpt"),
                        password,
                    )
                    .expect("the container opens"),
                ),
            },
            "job-docx-rehydrate-fit-restore",
            &session,
        )
        .expect("the rehydration should run");
        assert!(response.report.verification_passed);

        assert_eq!(
            body(&docx_members(&restored)),
            body(&original),
            "the value must come back in its original run: same font, same size, no fit record"
        );
    }

    /// The pre-restore check tells an unedited document from an edited one,
    /// says whether rehydration is available, and writes nothing.
    #[test]
    fn the_restore_check_detects_an_edited_document_before_restoring() {
        use crate::commands::recovery::{check_restore_match_impl, RestoreMatch};

        let directory = tempfile::tempdir().expect("a temp directory");
        let input = directory.path().join("in.docx");
        let document = concat!(
            "<w:document><w:body><w:p><w:r>",
            "<w:t>SECRET</w:t></w:r></w:p></w:body></w:document>"
        );
        crate::formats::test_support::write_docx(&input, document, &[]);
        let session = session_with_secret_rule();
        let password = "correct-horse-battery";
        let redacted = directory.path().join("redacted.docx");
        let mut request = reversible_request(&input, &redacted, Some(password));
        request.replacement_mode = Some(ReplacementMode::Labelled {
            prefix: crate::engine::replacement::DEFAULT_LABEL_PREFIX.to_string(),
        });
        apply_redactions_impl(request, "job-docx-restore-check", &session)
            .expect("the job should run");
        let container = redacted.with_extension("docx.rcpt");
        let container_text = container.to_string_lossy().to_string();

        let before: Vec<_> = std::fs::read_dir(directory.path())
            .expect("listing")
            .map(|entry| entry.expect("entry").file_name())
            .collect();

        assert_eq!(
            check_restore_match_impl(
                &redacted.to_string_lossy(),
                &container_text,
                password,
                &session
            )
            .expect("the check should run"),
            RestoreMatch {
                matches: true,
                rehydration_capable: true
            },
            "the untouched redacted document is the one the container was made for"
        );

        // An "AI-edited" copy: any change to the bytes is an edit.
        let edited = directory.path().join("edited.docx");
        let mut bytes = std::fs::read(&redacted).expect("the redacted bytes");
        bytes.push(b' ');
        std::fs::write(&edited, bytes).expect("the edited copy");
        assert_eq!(
            check_restore_match_impl(
                &edited.to_string_lossy(),
                &container_text,
                password,
                &session
            )
            .expect("the check should run"),
            RestoreMatch {
                matches: false,
                rehydration_capable: true
            },
            "an edited document must be reported before any restore"
        );

        assert!(
            matches!(
                check_restore_match_impl(
                    &edited.to_string_lossy(),
                    &container_text,
                    "wrong-password",
                    &session
                ),
                Err(RedactifyError::AuthenticationFailed)
            ),
            "a wrong password is refused, as a restore would refuse it"
        );

        let mut after: Vec<_> = std::fs::read_dir(directory.path())
            .expect("listing")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        after.retain(|name| name != "edited.docx");
        assert_eq!(after.len(), before.len(), "the check writes nothing");
    }

    /// A DOCX whose body, header and footer each hold the rule's value alone.
    ///
    /// The value is much shorter than the tag that replaces it, so the fit
    /// gives the tag its own run and records what it did in that run's
    /// properties -- in every part the redaction reaches, not only the body.
    fn write_docx_with_the_value_in_every_part(path: &std::path::Path) {
        let paragraph = "<w:p><w:r><w:t>SECRET</w:t></w:r></w:p>";
        let document = format!("<w:document><w:body>{paragraph}</w:body></w:document>");
        let header = format!("<w:hdr>{paragraph}</w:hdr>");
        let footer = format!("<w:ftr>{paragraph}</w:ftr>");
        crate::formats::test_support::write_docx(
            path,
            &document,
            &[
                ("word/header1.xml".to_string(), header.into_bytes()),
                ("word/footer1.xml".to_string(), footer.into_bytes()),
            ],
        );
    }

    /// A fit marker is the record a reversible job needs and an irreversible
    /// job must not ship.
    ///
    /// The fit writes `<!--redactify:fit ...-->` into the properties of the run
    /// that carries a tag, so that a restore can undo the fit exactly. An
    /// irreversible job has nothing to restore, so the marker is an artifact of
    /// the redaction left behind in a document the user believes is clean -- in
    /// every part the fit reached, headers and footers included.
    ///
    /// The reversible half is the guard against the obvious wrong fix: a marker
    /// stripped from every job takes away the record the byte-for-byte restore
    /// is built on.
    #[test]
    fn an_irreversible_docx_job_ships_no_fit_marker_and_a_reversible_one_still_restores() {
        use crate::commands::recovery::{restore_document_impl, RestoreRequest};

        let directory = tempfile::tempdir().expect("a temp directory");
        let input = directory.path().join("in.docx");
        write_docx_with_the_value_in_every_part(&input);
        let original = docx_members(&input);

        let session = session_with_secret_rule();
        let password = "correct-horse-battery";

        // The irreversible job: the document the user keeps.
        let irreversible = directory.path().join("irreversible.docx");
        let mut request = reversible_request(&input, &irreversible, None);
        request.mode = RedactionMode::Irreversible;
        let response = apply_redactions_impl(request, "job-docx-irreversible", &session)
            .expect("an irreversible job needs no password");
        assert_eq!(
            response.match_count, 3,
            "the value must be found in the body, the header and the footer"
        );

        let redacted = docx_members(&irreversible);
        for name in ["word/document.xml", "word/header1.xml", "word/footer1.xml"] {
            let bytes = redacted
                .iter()
                .find(|(member, _)| member == name)
                .map(|(_, bytes)| bytes)
                .unwrap_or_else(|| panic!("{name} is missing from the output"));
            assert!(
                String::from_utf8_lossy(bytes).contains("[REDACTED]"),
                "{name} was not redacted, so the marker check below would prove nothing"
            );
        }
        // Collected rather than asserted here, so one run reports every part
        // that carries a marker and the reversible half below still runs.
        let leaking: Vec<&String> = redacted
            .iter()
            .filter(|(_, bytes)| String::from_utf8_lossy(bytes).contains("<!--redactify:"))
            .map(|(name, _)| name)
            .collect();

        // The reversible job: the record stays, and the restore it exists for
        // must still return every part to its original bytes.
        let reversible = directory.path().join("reversible.docx");
        let request = reversible_request(&input, &reversible, Some(password));
        apply_redactions_impl(request, "job-docx-reversible", &session)
            .expect("the job should run");

        let recorded = docx_members(&reversible);
        assert!(
            recorded
                .iter()
                .any(|(_, bytes)| String::from_utf8_lossy(bytes).contains("<!--redactify:")),
            "a reversible job must keep the fit record its restore reads"
        );

        let restored_path = directory.path().join("restored.docx");
        restore_document_impl(
            RestoreRequest {
                redacted_path: reversible.to_string_lossy().to_string(),
                recovery_path: reversible
                    .with_extension("docx.rcpt")
                    .to_string_lossy()
                    .to_string(),
                password: password.into(),
                output_path: restored_path.to_string_lossy().to_string(),
            },
            &session,
        )
        .expect("the restore should run");

        let restored = docx_members(&restored_path);
        assert_eq!(
            restored
                .iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>(),
            original
                .iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>(),
            "the restore must write the same members the source had"
        );
        for ((name, restored_bytes), (_, original_bytes)) in restored.iter().zip(original.iter()) {
            assert_eq!(
                restored_bytes, original_bytes,
                "{name} must come back byte for byte"
            );
        }

        assert!(
            leaking.is_empty(),
            "an irreversible job must ship no fit marker, found one in {leaking:?}"
        );
    }
}

#[cfg(test)]
mod def4_evidence {
    //! TRD 1.4 sections 17 and 17.1 (DEF-4).
    use super::*;
    use crate::commands::document::open_document_impl;

    fn scan(
        body: &str,
        rules: Vec<crate::models::RedactionRule>,
    ) -> (Session, ScanResult, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.txt");
        std::fs::write(&path, body).unwrap();
        let session = Session::in_temp();
        open_document_impl(&path.to_string_lossy(), &session).unwrap();
        *session.rules.lock().unwrap() = rules;
        let result = scan_document_impl(&path.to_string_lossy(), "scan-1", &session).unwrap();
        (session, result, dir)
    }

    fn literal(pattern: &str) -> crate::models::RedactionRule {
        crate::models::RedactionRule {
            id: "lit".to_string(),
            name: "lit".to_string(),
            pattern: pattern.to_string(),
            match_type: crate::models::MatchType::Literal,
            case_sensitive: true,
            enabled: true,
            confidence: Some(0.6),
            ..Default::default()
        }
    }

    #[test]
    fn a_validated_card_is_high_and_a_failing_one_medium() {
        let card = crate::presets::rules_for("financial")
            .unwrap()
            .into_iter()
            .find(|rule| rule.id.ends_with("fin-credit-card"))
            .unwrap();
        let (_s, result, _d) = scan(
            "Pay 4111 1111 1111 1111 or 4111 1111 1111 1112.",
            vec![card],
        );
        let bands: Vec<(&str, &str)> = result
            .matches
            .iter()
            .map(|m| {
                (
                    m.confidence_band.as_deref().unwrap(),
                    m.confidence_kind.as_deref().unwrap(),
                )
            })
            .collect();
        assert_eq!(bands, [("high", "validator"), ("medium", "validator")]);
        assert_eq!(result.matches[0].preset_id.as_deref(), Some("financial"));
        assert_eq!(
            result.matches[0].category,
            Some(crate::models::RuleCategory::Financial)
        );
    }

    #[test]
    fn every_excerpt_shows_its_own_forty_characters_each_side() {
        // Multi-byte text, and matches at the very start and end.
        let content = "SECRET é\u{1F600} one SECRET two é three SECRET four five six seven \
                       eight nine ten eleven twelve é thirteen SECRET";
        let (session, result, _d) = scan(content, vec![literal("SECRET")]);
        let masked: Vec<char> = content
            .replace("SECRET", &"\u{2022}".repeat(6))
            .chars()
            .collect();
        let starts: Vec<usize> = (0..masked.len())
            .filter(|&at| masked[at] == '\u{2022}' && (at == 0 || masked[at - 1] != '\u{2022}'))
            .collect();
        assert_eq!((result.matches.len(), starts.len()), (4, 4));
        for (found, at) in result.matches.iter().zip(starts) {
            let to = (at + 6 + 40).min(masked.len());
            let around: String = masked[at.saturating_sub(40)..to].iter().collect();
            let expected = around.split_whitespace().collect::<Vec<_>>().join(" ");
            let evidence = get_match_evidence_impl(&found.match_id, &session).unwrap();
            assert_eq!(evidence.context_excerpt, expected);
        }
    }

    #[test]
    fn evidence_masks_the_value_and_withholds_a_literal_pattern() {
        let (session, result, _d) = scan(
            "Write to Ana Lima about Omar soon.",
            vec![
                literal("Ana Lima"),
                crate::models::RedactionRule {
                    id: "o".into(),
                    ..literal("Omar")
                },
            ],
        );
        assert_eq!(result.matches[0].confidence_band.as_deref(), Some("low"));
        let evidence = get_match_evidence_impl(&result.matches[0].match_id, &session).unwrap();
        assert_eq!(evidence.pattern_kind, "literal");
        assert_eq!(evidence.pattern, None, "a literal pattern is the value");
        assert!(
            evidence.context_excerpt.contains("Write to"),
            "{}",
            evidence.context_excerpt
        );
        assert!(
            !evidence.context_excerpt.contains("Ana") && !evidence.context_excerpt.contains("Omar"),
            "{}",
            evidence.context_excerpt
        );
        let json = serde_json::to_string(&evidence).unwrap();
        assert!(!json.contains("Ana Lima"), "{json}");
    }

    #[test]
    fn evidence_is_cleared_when_the_document_closes() {
        let (session, result, _d) = scan("Ana Lima here.", vec![literal("Ana Lima")]);
        crate::commands::document::close_document_impl(&session).unwrap();
        assert!(get_match_evidence_impl(&result.matches[0].match_id, &session).is_err());
    }
}
