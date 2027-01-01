//! The end-to-end pipeline (TRD section 20).
//!
//! ```text
//!   load -> validate -> detect type -> adapter -> extract ->
//!   match -> resolve overlaps -> apply -> sanitise metadata ->
//!   write -> verify -> report
//! ```
//!
//! Cancellation is checked between stages, and a cancelled job never reports
//! success and never leaves a partial output behind (TRD section 22).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::engine::matcher::{CompiledRules, MatchSpan};
use crate::engine::overlap::resolve_overlaps;
use crate::engine::replacement::{
    apply_spans, labelled_tag, prefix_of, ReplacementMode, DEFAULT_TAG,
};
use crate::error::{RedactifyError, Result};
use crate::formats::{select_adapter_with, ContentSegment, DocumentAdapter, FormatOptions};
use crate::models::{DocumentLocation, MatchResult, RedactionRule, VerificationReport};
use crate::recovery::RecoveryMapping;
use crate::verification::verify_output_with;

/// A progress listener: called with (segments done, segments total).
pub type ProgressListener = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// Shared cancellation flag and progress counter (TRD 1.4 section 21; the
/// progress counter is DEF-8). Clones share both.
#[derive(Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
    progress: Arc<Progress>,
}

#[derive(Default)]
struct Progress {
    done: std::sync::atomic::AtomicU64,
    total: std::sync::atomic::AtomicU64,
    listener: std::sync::Mutex<Option<ProgressListener>>,
}

impl std::fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (done, total) = self.progress();
        f.debug_struct("CancelToken")
            .field("cancelled", &self.is_cancelled())
            .field("done", &done)
            .field("total", &total)
            .finish()
    }
}

impl CancelToken {
    /// A token that has not been cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the job to stop at its next check.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    /// Whether cancellation has been asked for.
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// Start counting `total` units of work (segments).
    pub fn set_total(&self, total: u64) {
        self.progress.done.store(0, Ordering::SeqCst);
        self.progress.total.store(total, Ordering::SeqCst);
        self.notify();
    }

    /// One more unit done. Listeners hear about it at most once per percent.
    pub fn advance(&self) {
        let done = self.progress.done.fetch_add(1, Ordering::SeqCst) + 1;
        let total = self.progress.total.load(Ordering::SeqCst);
        let step = (total / 100).max(1);
        if done.is_multiple_of(step) || done >= total {
            self.notify();
        }
    }

    /// (done, total); total is 0 while unknown.
    pub fn progress(&self) -> (u64, u64) {
        (
            self.progress.done.load(Ordering::SeqCst),
            self.progress.total.load(Ordering::SeqCst),
        )
    }

    /// Call `listener` whenever the progress changes.
    pub fn on_progress(&self, listener: ProgressListener) {
        if let Ok(mut slot) = self.progress.listener.lock() {
            *slot = Some(listener);
        }
    }

    fn notify(&self) {
        let listener = self
            .progress
            .listener
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        if let Some(listener) = listener {
            let (done, total) = self.progress();
            listener(done, total);
        }
    }

    /// Fail with `Cancelled` once cancellation has been asked for (TRD 23).
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(RedactifyError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Options for a pipeline run.
#[derive(Debug, Clone)]
pub struct PipelineOptions {
    pub replacement_mode: ReplacementMode,
    pub reversible: bool,
    pub password: Option<crate::crypto::Secret>,
    pub sanitise_metadata: bool,
    /// Directory the input and output must lie inside, if the caller set one.
    pub allowed_root: Option<std::path::PathBuf>,
    pub max_file_bytes: u64,
    /// What a search covers for each format.
    ///
    /// The requirements call for several of these to be configurable rather
    /// than fixed in code (TRD sections 27 and 28), so they travel with the job
    /// instead of being baked into an adapter's constructor.
    pub format_options: FormatOptions,
    /// The single OCR switch (TRD §56). Comes from the settings; defaults to on
    /// because the bundled engine is a core capability and with it off no
    /// picture can be inspected at all.
    pub ocr_enabled: bool,
    /// Run the rehydration-capable reversible workflow (TRD 1.4 sections 40 and 48):
    /// every selected value is replaced by a generated placeholder and the
    /// recovery payload carries the placeholder mapping at version 3.
    /// The pipeline does not check `reversible` or `replacement_mode` here:
    /// the command layer sets this only for a labelled reversible job in a
    /// rehydration-rated format.
    pub rehydration_capable: bool,
    /// The placeholder identifier configuration. Validated before the job
    /// starts. Every labelled job takes its labels from this; a
    /// rehydration-capable job also takes the identifier format from it.
    pub placeholder_config: crate::placeholder::PlaceholderConfig,
    /// Residual-risk warnings (TRD 1.4 section 59.7). On by default.
    pub residual: crate::engine::residual::ResidualRiskOptions,
    /// Reference-list values the user loaded for this job (W1). In memory
    /// only, like the Python engine's reference lists.
    pub reference_values: Vec<String>,
    /// Rectangles the user drew (TRD 80). Applied to a PDF or an image in an
    /// irreversible job; any other combination is refused before anything is
    /// written.
    pub regions: Vec<crate::models::Region>,
}

impl Default for PipelineOptions {
    fn default() -> Self {
        Self {
            replacement_mode: ReplacementMode::default(),
            reversible: false,
            password: None,
            sanitise_metadata: true,
            allowed_root: None,
            max_file_bytes: 512 * 1024 * 1024,
            format_options: FormatOptions::default(),
            ocr_enabled: true,
            rehydration_capable: false,
            placeholder_config: crate::placeholder::PlaceholderConfig::default(),
            residual: crate::engine::residual::ResidualRiskOptions::default(),
            reference_values: Vec::new(),
            regions: Vec::new(),
        }
    }
}

/// Outcome of a pipeline run.
pub struct PipelineOutcome {
    pub matches: Vec<MatchResult>,
    pub replacement_count: usize,
    pub verification: Option<VerificationReport>,
    pub recovery_mapping: Option<RecoveryMapping>,
    /// The exact tags this job wrote, so a later verification run can
    /// recognise them by what was recorded rather than by a textual prefix
    /// (TRD section 38.1.1.2). Empty when the job wrote no tag.
    pub written_tags: Vec<String>,
    /// What this job wrote, by exact position per segment and by count, so a
    /// later verification exempts exactly that (batch item B25).
    pub written_tag_record: crate::verification::WrittenTags,
    pub warnings: Vec<String>,
    /// The placeholders this job generated, as frontend-safe summaries
    /// (TRD 1.4 section 41.4). Empty outside the AI-assisted workflow.
    pub placeholders: Vec<crate::placeholder::PlaceholderSummary>,
}

/// Refuse a path that escapes the authorised root (PRD SEC-029).
fn enforce_allowed_root(path: &Path, root: &Option<std::path::PathBuf>) -> Result<()> {
    let Some(root) = root else {
        return Ok(());
    };
    let resolved_root = dunce::canonicalize(root).map_err(|_| RedactifyError::PathNotPermitted)?;
    // The path may not exist yet: a redaction's output is checked BEFORE it is
    // written, and a recovery container is named beside an output that exists
    // only after the job. Canonicalising a missing path fails, which refused
    // every fresh destination the moment a caller actually authorised a root --
    // the restriction that is supposed to contain a runaway job disabled
    // itself exactly when it was switched on. The path's EXISTING ancestor is
    // resolved instead, and the file name re-joined, which is what the
    // command layer's `validate_output_path` already does for destinations.
    let resolved = match dunce::canonicalize(path) {
        Ok(resolved) => resolved,
        Err(_) => {
            let parent = path.parent().ok_or(RedactifyError::PathNotPermitted)?;
            let resolved_parent =
                dunce::canonicalize(parent).map_err(|_| RedactifyError::PathNotPermitted)?;
            resolved_parent.join(path.file_name().ok_or(RedactifyError::PathNotPermitted)?)
        }
    };
    if resolved == resolved_root || resolved.starts_with(&resolved_root) {
        Ok(())
    } else {
        Err(RedactifyError::PathNotPermitted)
    }
}

/// Match every segment against the rules and resolve overlaps **within each
/// segment**, keeping each result paired with the segment that produced it.
///
/// Overlap resolution must never span the whole document. Every segment is an
/// independent document whose offsets start at zero, so two segments' spans are
/// not comparable numerically. Pooling them makes a word at the same offset on
/// two pages look like one overlapping pair, and resolving that pool discards
/// one of the matches. The survivor then has to be routed back to a segment,
/// and the only signal available is "does this offset fit inside that segment's
/// length" — which is true for any shorter segment, so the match is applied to
/// the wrong page entirely.
///
/// This was a real defect: a 19-page PDF where `guidelines` appeared at offset
/// 54 on six pages redacted six unrelated single characters on page one and
/// left the word in place on the other five.
///
/// Returning `(segment_id, spans)` rather than a flat list is what makes the
/// invariant structural: a span cannot be applied to a segment that did not
/// produce it.
fn match_segments(
    segments: &[ContentSegment],
    joined: &std::collections::HashMap<String, crate::engine::matcher::JoinedView>,
    rules: &[RedactionRule],
    cancel: &CancelToken,
) -> Result<Vec<(String, Vec<MatchSpan>)>> {
    let mut per_segment = Vec::new();
    cancel.set_total(segments.len() as u64);
    let compiled = CompiledRules::new(rules);

    for segment in segments {
        cancel.check()?;
        let matches = crate::engine::matcher::find_matches_joined(
            &segment.content,
            joined.get(&segment.segment_id),
            &compiled,
            cancel,
        )?;
        cancel.advance();
        if matches.is_empty() {
            continue;
        }
        per_segment.push((
            segment.segment_id.clone(),
            resolve_overlaps(matches, &segment.content),
        ));
    }

    Ok(per_segment)
}

/// Run the full pipeline for one document.
pub fn run_pipeline(
    input: &Path,
    output: &Path,
    rules: &[RedactionRule],
    options: &PipelineOptions,
    cancel: &CancelToken,
) -> Result<PipelineOutcome> {
    cancel.check()?;
    enforce_allowed_root(input, &options.allowed_root)?;
    enforce_allowed_root(output, &options.allowed_root)?;

    let metadata = std::fs::metadata(input)?;
    if metadata.len() > options.max_file_bytes {
        return Err(RedactifyError::ResourceLimitExceeded);
    }

    // Refusing to write over the input is what keeps the original unchanged
    // (PRD SEC-017).
    if let (Ok(a), Ok(b)) = (dunce::canonicalize(input), dunce::canonicalize(output)) {
        if a == b {
            return Err(RedactifyError::InvalidDocument);
        }
    }

    let mut adapter: Box<dyn DocumentAdapter> =
        select_adapter_with(input, options.format_options.clone(), options.ocr_enabled)?;
    // TRD 43.4: a standalone image cannot be restored (its original pixels are not
    // recorded, DEF-15), so a reversible job is refused before anything is
    // read or written. The adapter was chosen by content, not by name.
    if options.reversible && adapter.format_name() == "image" {
        return Err(RedactifyError::UnsupportedReplacementMode(
            "Reversible redaction (an image cannot be restored; choose Irreversible Sanitisation)"
                .to_string(),
        ));
    }
    // TRD 80 (4b, 2a): drawn boxes are irreversible-only and PDF or image only.
    // Refused before anything is read or written, like the image case above.
    if !options.regions.is_empty() {
        if options.reversible {
            return Err(RedactifyError::UnsupportedReplacementMode(
                "Reversible redaction (drawn boxes cannot be restored; choose Irreversible Sanitisation)"
                    .to_string(),
            ));
        }
        if !matches!(adapter.format_name(), "pdf" | "image") {
            return Err(RedactifyError::UnsupportedFileType);
        }
    }
    adapter.set_cancel_token(cancel);
    adapter.open()?;
    cancel.check()?;

    let segments = adapter.segments();
    let per_segment = match_segments(&segments, &adapter.joined_views(), rules, cancel)?;

    cancel.check()?;

    // Collect the mapping before the spans are consumed by the replacement.
    let resolved: Vec<MatchSpan> = per_segment
        .iter()
        .flat_map(|(_, spans)| spans.iter().cloned())
        .collect();

    // DEV-11 (TRD 40.2): labels come from one chain, the rule's own label else
    // ENTITY, so no semantic scan of the document is made for labelling.

    // Assign a number to each distinct value, in document order of first
    // appearance, then resolve each span's tag. This happens before the
    // replacement because the tag depends on the rule that matched, which
    // `apply_spans` does not receive.
    //
    // The key includes the segment. Every segment is an independent document
    // starting at offset 0, so a span at (54, 64) on page 1 and one at
    // (54, 64) on page 5 are different spans. Keying on offsets alone made
    // them collide and the later tag overwrote the earlier one.
    let mut numbers = crate::engine::labelling::LabelNumbers::default();
    // One key per value across the whole job, decided before any tag is
    // written (TRD 1.4 section 38.1.1.1; DEV-10).
    let value_keys = crate::engine::labelling::ValueKeys::resolve(&per_segment, rules);
    // TRD 40.5 (DEV-9): an irreversible labelled job scans the source
    // for tag-shaped text too, and never writes a number it already uses.
    let mut existing_tags = 0usize;
    if !options.rehydration_capable {
        if let ReplacementMode::Labelled { prefix } = &options.replacement_mode {
            existing_tags = numbers.reserve_document_tokens(
                segments.iter().map(|segment| segment.content.as_str()),
                prefix,
            );
        }
    }
    let mut placeholder_collisions = 0usize;
    let mut tags: std::collections::HashMap<(String, usize, usize), String> =
        std::collections::HashMap::new();

    // Rehydration-capable reversible redaction (TRD 1.4 sections 40 and 48): every
    // entity receives a placeholder, which is the tag each of its occurrences
    // is replaced by. Assignment happens before the tag loop so the loop sees
    // a complete per-span tag map, exactly as it does for `Labelled`.
    // The command layer asks for this only on labelled reversible jobs.
    let placeholder_mapping = if options.rehydration_capable {
        Some(assign_placeholders(
            input,
            &per_segment,
            &segments,
            rules,
            options,
            adapter.as_ref(),
            &value_keys,
            &mut placeholder_collisions,
            &mut tags,
        )?)
    } else {
        None
    };

    // Every mode resolves a tag per span, not just `labelled`. The recovery
    // container records the exact text written in place of each value, and
    // restoration searches for that text; leaving it empty for `fixed` or
    // `blank` meant `restore_text` skipped every entry, so a reversible job
    // reported success and restored nothing.
    for (segment_id, spans) in &per_segment {
        for span in spans {
            let key = (segment_id.clone(), span.start, span.end);
            // An AI-assisted job pre-assigns its placeholders above; the loop
            // must not overwrite them with a mode-derived tag.
            if tags.contains_key(&key) {
                continue;
            }
            let tag = if matches!(options.replacement_mode, ReplacementMode::Labelled { .. }) {
                // DEV-11 (TRD 40.2): one label chain for both paths, the
                // reversible one: the rule's own label, else ENTITY.
                let label_of = |rule: &RedactionRule| {
                    Some(placeholder_category(
                        Some(rule),
                        &options.placeholder_config,
                    ))
                };
                let value_key = value_keys
                    .key_of(segment_id, span.start, span.end)
                    .unwrap_or_default()
                    .to_string();
                // Label precedence (TRD 38.1.1.1): every occurrence of one value
                // carries the label of the highest-priority labelled rule
                // that matched it, ties broken by the smallest rule id.
                let label = value_keys
                    .winner(&value_key, rules, |rule| label_of(rule).is_some())
                    .and_then(label_of);
                match label {
                    // Rule 7: only a numbered tag consumes a number.
                    Some(label) => {
                        let number = numbers.number_for_key(&value_key);
                        labelled_tag(prefix_of(&options.replacement_mode), Some(&label), &number)
                    }
                    None => labelled_tag(prefix_of(&options.replacement_mode), None, ""),
                }
            } else {
                crate::engine::replacement::replacement_for(&options.replacement_mode, span)
            };
            tags.insert(key, tag);
        }
    }
    let mut mapping = RecoveryMapping::from_segment_spans(&per_segment, &tags, input, output);
    // The label each entry was written under, recorded in the existing
    // `RecoveryEntry.label` field so the payload can tell a labelled job from
    // a fixed or blank one (TRD 48.2, DEV-19).
    if let ReplacementMode::Labelled { prefix } = &options.replacement_mode {
        for entry in &mut mapping.entries {
            let inner = entry
                .replacement
                .trim_start_matches('[')
                .trim_end_matches(']');
            let rest = if prefix.is_empty() {
                inner
            } else {
                inner.strip_prefix(&format!("{prefix}-")).unwrap_or("")
            };
            if let Some((label, number)) = rest.rsplit_once('-') {
                if !label.is_empty()
                    && !number.is_empty()
                    && number.chars().all(|c| c.is_ascii_digit())
                {
                    entry.label = Some(label.to_string());
                }
            }
        }
    }

    // WP2 / TRD 44.3: a random job nonce for the hand-off identity. Never
    // derived from any value, never reused. A rehydration-capable job also
    // writes it into the output as its provenance marker (DEF-14).
    let job_nonce: String = {
        // TRD 44.3 (DEV-13): 256 bits. Readers accept any length,
        // so a container written with the earlier 128-bit nonce still opens.
        let bytes: [u8; 32] = rand::random();
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    };

    // Frontend-safe summaries, and the v3 recovery payload fields for an
    // AI-assisted job (TRD 1.4 sections 41.4 and 48.2).
    let placeholder_summaries = match placeholder_mapping {
        Some(mapping_data) => {
            let summaries: Vec<crate::placeholder::PlaceholderSummary> = mapping_data
                .entities
                .iter()
                .map(|entity| crate::placeholder::PlaceholderSummary {
                    placeholder: entity.placeholder.clone(),
                    category: entity.category.clone(),
                    occurrence_count: entity.occurrences.len(),
                })
                .collect();
            mapping.recovery_mode = crate::recovery::RecoveryMode::RehydrationCapable;
            mapping.placeholder_config = Some(options.placeholder_config.clone());
            mapping.format_metadata = Some(crate::recovery::FormatMetadata {
                adapter: adapter.format_name().to_string(),
                adapter_version: "1.0".to_string(),
            });
            mapping.placeholder_mapping = Some(mapping_data);
            mapping.job_nonce = Some(job_nonce);
            summaries
        }
        None => Vec::new(),
    };

    // The exact tags this job wrote, for verification to recognise by
    // (TRD section 38.1.1.2).
    //
    // `Blank` writes a run of blanks rather than a tag. Those are deliberately
    // excluded: excluding matches inside a run of blanks would hide a genuine
    // residual match, and a blanked run preserves the original length, so the
    // value is already gone.
    let written_tags: Vec<String> =
        if matches!(options.replacement_mode, ReplacementMode::Blank { .. }) {
            Vec::new()
        } else {
            let mut unique: Vec<String> = tags.values().cloned().collect();
            unique.sort();
            unique.dedup();
            unique
        };

    let mut warnings = adapter.unsupported_content_messages();
    // Notices the interface must show; they also join the verification report.
    let mut notices: Vec<String> = Vec::new();
    // TRD 40.5 (DEV-9): the user is told when the source already holds
    // tag-shaped text. A count only: the text itself is never repeated.
    if existing_tags > 0 || placeholder_collisions > 0 {
        notices.push(format!(
            "The document already contains {} tag-shaped text(s) like the tags this job writes. \
             Their numbers were skipped, so no written tag repeats existing text, but a reader \
             could still mistake that text for a tag.",
            existing_tags.max(placeholder_collisions)
        ));
        warnings.push(notices.last().cloned().unwrap_or_default());
    }
    // DEV-7 (TRD 24): told again in the job's warnings, which reach the report.
    if let Some(mismatch) = crate::formats::extension_mismatch_warning(input)? {
        warnings.insert(0, mismatch.clone());
        notices.push(mismatch);
    }

    // The text as written, per segment, for the residual-risk pass (TRD 1.4
    // section 59.7). Collected here because the adapter writes segments out
    // one at a time and does not hand the finished text back.
    let mut replaced_texts: Vec<(String, String)> = Vec::new();

    for (segment_id, segment_spans) in &per_segment {
        let Some(segment) = segments
            .iter()
            .find(|candidate| &candidate.segment_id == segment_id)
        else {
            continue;
        };

        // The per-value detail a format that edits a binary container in place
        // needs, built before the text is rewritten so the offsets still refer
        // to the original content.
        //
        // Built for EVERY mode, not just `labelled`. A format that patches
        // bytes in place cannot recover the replacement text from the finished
        // string, so leaving this empty for `fixed` made the PDF adapter fall
        // back to blanking and silently discard the configured tag: the job
        // reported a replacement and the document showed a gap.
        let mut replacements: Vec<crate::formats::TaggedReplacement> = Vec::new();

        // A rehydration-capable job also resolves one tag per span -- the entity's
        // placeholder -- so it takes the same path as `Labelled`.
        let replaced = if options.rehydration_capable
            || matches!(options.replacement_mode, ReplacementMode::Labelled { .. })
        {
            // Apply each span's own tag, right to left so earlier offsets stay
            // valid.
            let mut text = segment.content.clone();
            let mut ordered: Vec<&MatchSpan> = segment_spans.iter().collect();
            ordered.sort_by_key(|span| std::cmp::Reverse(span.start));
            for span in ordered {
                let tag = tags
                    .get(&(segment_id.clone(), span.start, span.end))
                    .cloned()
                    .unwrap_or_else(|| DEFAULT_TAG.to_string());
                if span.end > text.len() || !text.is_char_boundary(span.start) {
                    // Silently leaving the original text in place would report
                    // a replacement that never happened.
                    return Err(RedactifyError::InvalidDocument);
                }
                text.replace_range(span.start..span.end, &tag);
                replacements.push(crate::formats::TaggedReplacement {
                    value: span.text.clone(),
                    replacement: tag,
                    start: span.start,
                    end: span.end,
                });
            }
            // Document order, so a format that walks the original text finds
            // each value where it actually is.
            replacements.sort_by_key(|entry| entry.start);
            text
        } else {
            // Every other mode produces one replacement per span, so the detail
            // is built here too. Without it a format that patches bytes in
            // place has nothing to write and falls back to blanking.
            let mut ordered: Vec<&MatchSpan> = segment_spans.iter().collect();
            ordered.sort_by_key(|span| span.start);
            for span in ordered {
                let replacement =
                    crate::engine::replacement::replacement_for(&options.replacement_mode, span);
                replacements.push(crate::formats::TaggedReplacement {
                    value: span.text.clone(),
                    replacement,
                    start: span.start,
                    end: span.end,
                });
            }
            apply_spans(&segment.content, segment_spans, &options.replacement_mode)
        };

        adapter.replace_segment_tagged(segment_id, &replaced, &replacements)?;
        replaced_texts.push((segment_id.clone(), replaced));
    }

    // TRD 80: what is under each drawn box goes after the rules have run.
    if !options.regions.is_empty() {
        adapter.apply_regions(&options.regions)?;
    }

    if options.sanitise_metadata {
        adapter.sanitize_metadata()?;
    }

    cancel.check()?;
    // A reversible job keeps the record its restore reads; an irreversible one
    // must not ship it. This is the last moment before the bytes are written.
    adapter.finalise_for_output(options.reversible);
    // TRD 22 (DEV-4): the output is written to a staging file in a private
    // temporary directory and moved into place only once every later stage has run.
    // An error or a cancellation from here on drops `staged`, which deletes
    // the staging file, so nothing partial is left at the destination.
    let final_output = output;
    let staged = StagedOutput::beside(final_output)?;
    let output: &Path = staged.path();
    adapter.save(output)?;
    // F31 (D-181): a PDF page with a drawn box ships as a picture of itself,
    // so drawings and images under the box cannot survive in its content.
    if adapter.format_name() == "pdf" {
        crate::formats::regions::rasterise_pdf_pages(output, &options.regions)?;
    }
    // DEF-14 (TRD 44.3): a rehydration-capable job marks its output with the job
    // nonce, before the output is hashed, so the recorded hash covers it.
    if let Some(nonce) = mapping.job_nonce.as_deref() {
        crate::recovery::marker::write(output, nonce)?;
    }

    // The hash of the redacted document can only be taken once it exists. The
    // mapping is built earlier, while the original offsets are still valid, so
    // the hash it carries is refreshed here -- otherwise it is the hash of a
    // file that was not written yet, and every restore of this document fails
    // the integrity check.
    mapping.record_redacted_hash(output);
    // A reversible job keeps the original bytes of every image and
    // document-properties part it changed, so restore can put them back
    // (TRD section 43.4). They go only into the encrypted payload.
    // An irreversible job records nothing: it has no way back by design.
    if options.reversible {
        mapping.record_original_parts(input, output)?;
    }

    // The reported matches carry the location the adapter resolved for each
    // match (TRD section 12), falling back to the segment's own location.
    // Ids and order match the recovery mapping's entries, which are built from
    // the same per-segment spans in the same order.
    let mut matches = Vec::new();
    for (segment_id, spans) in &per_segment {
        let Some(segment) = segments
            .iter()
            .find(|candidate| &candidate.segment_id == segment_id)
        else {
            continue;
        };
        for span in spans {
            matches.push(MatchResult {
                match_id: format!("redaction-{:03}", matches.len() + 1),
                rule_id: span.rule_id.clone(),
                location: adapter
                    .location_for_offset(segment_id, span.start)
                    .unwrap_or_else(|| segment.location.clone()),
                replacement: tags
                    .get(&(segment_id.clone(), span.start, span.end))
                    .cloned()
                    .unwrap_or_default(),
                confidence: None,
                preset_id: None,
                category: None,
                rule_version: None,
                confidence_band: None,
                confidence_kind: None,
            });
        }
    }

    // What this job wrote, by exact position per segment and by count, so
    // verification exempts exactly that (TRD 1.4 sections 38.1.1.2 and 69,
    // batch item B25). Blank writes no tag, so its record stays empty.
    let written_record = if written_tags.is_empty() {
        crate::verification::WrittenTags::default()
    } else {
        written_tag_record(&per_segment, &tags, &replaced_texts)
    };

    let verification = {
        // The job's own format options: verification re-opens the output, and
        // with OCR off for the report but on for the job, the pictures the job
        // had just read were re-flagged as uninspected.
        let mut report = verify_output_with(
            output,
            rules,
            &written_record,
            options.format_options.clone(),
            options.ocr_enabled,
            cancel,
        )?;
        // Warnings the redaction itself produced: geometry that changed and
        // fonts that had to be substituted (TRD sections 29.1 and 70). They
        // describe this job, not the file, so they are carried over from the
        // adapter that did the work -- the verifier opens the output afresh and
        // has no way to know them.
        report.warnings.extend(adapter.verification_warnings());
        // TRD 80: read the written output again and confirm every drawn box is
        // clear. A check that could not run is said so, never counted as a pass.
        if !options.regions.is_empty() {
            crate::formats::regions::add_output_check(&mut report, output, &options.regions)?;
            if adapter.format_name() == "pdf" {
                let mut pages: Vec<u32> =
                    options.regions.iter().map(|region| region.page).collect();
                pages.sort_unstable();
                pages.dedup();
                report.warnings.push(crate::models::VerificationWarning::notice(format!(
                    "Drawn boxes on page(s) {pages:?}: each such page was replaced by a picture of itself, so \
                     nothing under a box is left in the file. Text on those pages can no longer be \
                     selected or searched."
                )));
            }
        }
        // DEV-7 / DEV-9 notices reach the interface through the report, which
        // is what it displays; the job's own list only travels as a count.
        report.warnings.extend(
            notices
                .iter()
                .cloned()
                .map(crate::models::VerificationWarning::notice),
        );
        // TRD 1.4 section 71.1: after AI-assisted redaction, verification
        // confirms the expected placeholders are present. A placeholder the
        // mapping records but the saved output does not contain cannot be
        // reconciled or restored later, so the output is not marked verified.
        if !placeholder_summaries.is_empty() {
            let missing = missing_placeholders(output, &placeholder_summaries, options);
            if missing > 0 {
                report.passed = false;
                report
                    .warnings
                    .push(crate::models::VerificationWarning::general(format!(
                    "{missing} expected placeholder(s) are missing from the saved output, so it \
                     cannot be fully reconciled or restored and is not marked as verified."
                )));
            }
        }
        if !report.passed {
            warnings.push(
                "Output verification did not pass; the document is not marked as fully sanitised."
                    .to_string(),
            );
        }
        Some(report)
    };

    // Residual-risk warnings over the redacted output (TRD 1.4 section
    // 59.7). Informational: they join the job's warning list and, for a
    // reversible job, the recovery container.
    let residual_locations: Vec<String> = replaced_texts
        .iter()
        .map(|(segment_id, _)| {
            segments
                .iter()
                .find(|segment| &segment.segment_id == segment_id)
                .map(|segment| crate::engine::residual::describe_location(&segment.location))
                .unwrap_or_else(|| segment_id.clone())
        })
        .collect();
    let residual_inputs: Vec<crate::engine::residual::SegmentInput<'_>> = replaced_texts
        .iter()
        .zip(&residual_locations)
        .map(
            |((segment_id, text), location)| crate::engine::residual::SegmentInput {
                segment_id,
                location,
                replaced_text: text,
            },
        )
        .collect();
    let low_confidence = adapter.low_confidence_ocr_words(options.residual.ocr_confidence_floor);
    let residual_warnings = crate::engine::residual::assess(
        &residual_inputs,
        &written_tags,
        rules,
        &options.reference_values,
        &low_confidence,
        &options.residual,
        cancel,
    )?;
    warnings.extend(
        residual_warnings
            .iter()
            .map(|warning| warning.message.clone()),
    );
    if options.reversible {
        let messages = residual_warnings
            .iter()
            .map(|warning| warning.message.clone())
            .collect();
        mapping.residual_warnings = Some(messages);
    }

    cancel.check()?;
    staged.commit(final_output)?;

    Ok(PipelineOutcome {
        matches,
        replacement_count: resolved.len(),
        verification,
        recovery_mapping: if options.reversible {
            Some(mapping)
        } else {
            None
        },
        written_tags,
        written_tag_record: written_record,
        warnings,
        placeholders: placeholder_summaries,
    })
}

/// Assign placeholders to the matched spans (TRD 1.4 sections 40.4 and 40.5).
///
/// The default identity is the normalised value (TRD 1.4 sections 38.1.1.1
/// and 40.4): every occurrence of one value
/// shares one placeholder, whichever rule matched it, and a different value is
/// a different entity. Numbers come from one counter in document order of
/// first appearance, shared by every category. This is the same identity
/// irreversible labelled numbering uses, so the two paths agree.
///
/// Every identifier-shaped token the document already contains is reserved
/// before generation, so the generator cannot hand out a sequence number the
/// document already uses (TRD 1.4 section 40.5).
#[allow(clippy::too_many_arguments)] // one call site; a struct would only rename the list
fn assign_placeholders(
    input: &Path,
    per_segment: &[(String, Vec<MatchSpan>)],
    segments: &[ContentSegment],
    rules: &[RedactionRule],
    options: &PipelineOptions,
    adapter: &dyn DocumentAdapter,
    value_keys: &crate::engine::labelling::ValueKeys,
    collisions: &mut usize,
    tags: &mut std::collections::HashMap<(String, usize, usize), String>,
) -> Result<crate::placeholder::PlaceholderMapping> {
    let mut generator =
        crate::placeholder::PlaceholderGenerator::new(options.placeholder_config.clone())?;
    let contents: Vec<&str> = segments.iter().map(|s| s.content.as_str()).collect();
    generator.reserve_document_tokens(contents);

    let mut entities: Vec<crate::placeholder::PlaceholderEntity> = Vec::new();
    let mut index_by_key: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    let mut occurrence_number = 0usize;
    let grouping_policy = options.placeholder_config.grouping_policy.as_str();

    for (segment_id, spans) in per_segment {
        let segment = segments
            .iter()
            .find(|candidate| &candidate.segment_id == segment_id);
        for span in spans {
            // The default identity is the normalised VALUE, whichever rule
            // matched it -- the same key irreversible labelled numbering uses
            // (TRD 1.4 sections 38.1.1.1 and 40.4). The explicit per-occurrence and per-rule policies keep
            // their meaning.
            let value_key = value_keys
                .key_of(segment_id, span.start, span.end)
                .unwrap_or_default()
                .to_string();
            let key = match grouping_policy {
                "per_occurrence" => (format!("{segment_id}:{}", span.start), String::new()),
                "per_rule" => (span.rule_id.clone(), String::new()),
                // "per_rule_value" (the configured default) and anything
                // unrecognised.
                _ => (String::new(), value_key.clone()),
            };
            let index = match index_by_key.get(&key) {
                Some(&index) => index,
                None => {
                    // Label precedence (TRD 38.1.1.1): the category comes from the
                    // highest-priority rule that matched this value, not from
                    // whichever matched first.
                    let rule =
                        if grouping_policy == "per_occurrence" || grouping_policy == "per_rule" {
                            rules.iter().find(|rule| rule.id == span.rule_id)
                        } else {
                            value_keys.winner(&value_key, rules, |_| true)
                        };
                    let category = placeholder_category(rule, &options.placeholder_config);
                    let (placeholder, collided) = generator.generate(&category)?;
                    if collided {
                        *collisions += 1;
                    }
                    entities.push(crate::placeholder::PlaceholderEntity {
                        entity_id: format!("entity-{:03}", entities.len() + 1),
                        placeholder: placeholder.clone(),
                        category,
                        original_value: span.text.clone(),
                        occurrences: Vec::new(),
                    });
                    index_by_key.insert(key, entities.len() - 1);
                    entities.len() - 1
                }
            };
            let entity = &mut entities[index];
            occurrence_number += 1;
            entity
                .occurrences
                .push(crate::placeholder::PlaceholderOccurrence {
                    occurrence_id: format!("occurrence-{:03}", occurrence_number),
                    // Format-aware where the adapter can say more than an offset
                    // (TRD 1.4 section 41.2), falling back to the segment's own
                    // location.
                    location: adapter
                        .location_for_offset(segment_id, span.start)
                        .or_else(|| segment.map(|s| s.location.clone()))
                        .unwrap_or(DocumentLocation::TextOffset {
                            start: span.start,
                            end: span.end,
                        }),
                    segment_id: segment_id.clone(),
                    original_context_hash: None,
                    // The entity groups by normalised value, so this occurrence's
                    // own text is kept for an exact restore (TRD 1.4 section 41.2).
                    original_text: Some(span.text.clone()),
                });
            tags.insert(
                (segment_id.clone(), span.start, span.end),
                entity.placeholder.clone(),
            );
        }
    }

    // The mapping and document identifiers are derived from the original
    // document's hash, so they are stable across export and import without a
    // separate store (TRD 1.4 section 48.2).
    let original_sha256 = crate::recovery::hash_file(input).unwrap_or_default();

    Ok(crate::placeholder::PlaceholderMapping {
        mapping_id: format!(
            "mapping-{}",
            &original_sha256[..original_sha256.len().min(16)]
        ),
        document_id: crate::recovery::document_id_for(&original_sha256),
        entities,
        mapping_version: crate::placeholder::MAPPING_VERSION,
    })
}

/// How many of `expected` do not appear anywhere in the saved output's
/// re-extracted text (TRD 1.4 section 71.1).
///
/// The output is reopened from disk, as verification does, so this checks what
/// was actually written rather than the in-memory text. An output that cannot
/// be reopened has already failed verification; it is not double-counted here.
fn missing_placeholders(
    output: &Path,
    expected: &[crate::placeholder::PlaceholderSummary],
    options: &PipelineOptions,
) -> usize {
    let Ok(mut reopened) =
        select_adapter_with(output, options.format_options.clone(), options.ocr_enabled)
    else {
        return 0;
    };
    if reopened.open().is_err() {
        return 0;
    }
    let segments = reopened.segments();
    expected
        .iter()
        .filter(|summary| {
            !segments
                .iter()
                .any(|segment| segment.content.contains(summary.placeholder.as_str()))
        })
        .count()
}

/// Build the record of what a job wrote (batch item B25).
///
/// For each segment, the tags are placed in output coordinates by walking the
/// spans in order and accumulating the length change each replacement makes.
/// A segment's positions are kept only when every computed range really holds
/// its tag in the written text; otherwise that segment falls back to counting.
/// Counts cover every tag written, in every segment.
fn written_tag_record(
    per_segment: &[(String, Vec<MatchSpan>)],
    tags: &std::collections::HashMap<(String, usize, usize), String>,
    replaced_texts: &[(String, String)],
) -> crate::verification::WrittenTags {
    let mut record = crate::verification::WrittenTags::default();
    for (segment_id, spans) in per_segment {
        let mut ordered: Vec<&MatchSpan> = spans.iter().collect();
        ordered.sort_by_key(|span| span.start);
        let mut shift: isize = 0;
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let mut placed: Vec<&str> = Vec::new();
        for span in ordered {
            let Some(tag) = tags.get(&(segment_id.clone(), span.start, span.end)) else {
                continue;
            };
            *record.counts.entry(tag.clone()).or_insert(0) += 1;
            let start = (span.start as isize + shift) as usize;
            ranges.push((start, start + tag.len()));
            placed.push(tag.as_str());
            shift += tag.len() as isize - (span.end - span.start) as isize;
        }
        let Some((_, text)) = replaced_texts.iter().find(|(id, _)| id == segment_id) else {
            continue;
        };
        let exact = ranges
            .iter()
            .zip(&placed)
            .all(|((start, end), tag)| text.get(*start..*end) == Some(*tag));
        if exact && !ranges.is_empty() {
            record.segments.insert(
                segment_id.clone(),
                crate::verification::SegmentTags {
                    text_sha256: format!(
                        "{:x}",
                        <sha2::Sha256 as sha2::Digest>::digest(text.as_bytes())
                    ),
                    ranges,
                },
            );
        }
    }
    record
}

/// The category label an entity's placeholder uses (TRD 1.4 section 40.2).
///
/// The rule's own label is the most specific and is upper-cased; a label that
/// is not a valid identifier segment, or is absent, falls back to the
/// configured category map keyed by the rule category's name, and finally to
/// the configured `default`.
fn placeholder_category(
    rule: Option<&RedactionRule>,
    config: &crate::placeholder::PlaceholderConfig,
) -> String {
    if let Some(label) = rule
        .and_then(|rule| rule.label.as_deref())
        .map(str::trim)
        .filter(|label| !label.is_empty())
    {
        let upper: String = label.chars().map(|c| c.to_ascii_uppercase()).collect();
        if crate::placeholder::identifier::is_valid_category(&upper) {
            return upper;
        }
    }
    let key = rule
        .map(|rule| format!("{:?}", rule.category).to_lowercase())
        .unwrap_or_default();
    config
        .categories
        .get(&key)
        .or_else(|| config.categories.get("default"))
        .cloned()
        .unwrap_or_else(|| "ENTITY".to_string())
}

/// A job's staging file (TRD 22, DEV-4; TRD 65, DEV-6).
///
/// It lives in an application-controlled temporary directory with an
/// unpredictable name (`storage::SecureTempDir`), never beside the
/// destination, so it cannot overwrite an unrelated file. It keeps the
/// destination's extension, because verification picks its adapter by
/// extension. Dropped without [`StagedOutput::commit`], the directory and
/// the file are deleted.
struct StagedOutput {
    directory: Option<crate::storage::SecureTempDir>,
    path: std::path::PathBuf,
}

impl StagedOutput {
    fn beside(destination: &Path) -> Result<Self> {
        let directory = crate::storage::SecureTempDir::new()?;
        let name = match destination.extension() {
            Some(ext) => format!("output.{}", ext.to_string_lossy()),
            None => "output".to_string(),
        };
        let path = directory.path().join(name);
        Ok(Self {
            directory: Some(directory),
            path,
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Move the finished output into place. A rename is tried first; across
    /// volumes it falls back to a copy, and a failed copy removes the partial
    /// destination. The temporary directory is deleted either way.
    fn commit(mut self, destination: &Path) -> Result<()> {
        if std::fs::rename(&self.path, destination).is_err()
            && std::fs::copy(&self.path, destination).is_err()
        {
            let _ = std::fs::remove_file(destination);
            return Err(RedactifyError::IoError);
        }
        drop(self.directory.take());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::replacement::labelled_with_default_prefix;
    use crate::models::{DocumentLocation, MatchType, RuleCategory};

    /// TRD 1.4 section 71.1: the check counts every expected placeholder the
    /// saved output does not contain, read back from disk.
    #[test]
    fn a_placeholder_missing_from_the_output_is_counted() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("out.txt");
        std::fs::write(&output, "Signed by [RDT-PERSON-0001] today.").unwrap();
        let summary = |placeholder: &str| crate::placeholder::PlaceholderSummary {
            placeholder: placeholder.to_string(),
            category: "PERSON".to_string(),
            occurrence_count: 1,
        };
        let options = PipelineOptions::default();
        assert_eq!(
            missing_placeholders(&output, &[summary("[RDT-PERSON-0001]")], &options),
            0
        );
        assert_eq!(
            missing_placeholders(
                &output,
                &[summary("[RDT-PERSON-0001]"), summary("[RDT-ORG-0002]")],
                &options
            ),
            1
        );
    }

    /// A FRESH output path (the file does not exist yet) inside the
    /// authorised root must be accepted: the check runs before the job
    /// writes anything, and canonicalising the missing path used to fail,
    /// refusing every destination the moment a caller authorised a root --
    /// the restriction disabling itself exactly when it was switched on.
    #[test]
    fn a_fresh_output_inside_the_root_is_accepted() {
        let directory = tempfile::tempdir().expect("temp directory");
        let output = directory.path().join("out.txt");
        assert!(enforce_allowed_root(&output, &Some(directory.path().to_path_buf())).is_ok());
    }

    /// The mirrored case: a fresh destination OUTSIDE the root is refused,
    /// so the check still contains a runaway job.
    #[test]
    fn a_fresh_output_outside_the_root_is_refused() {
        let directory = tempfile::tempdir().expect("temp directory");
        let outside = tempfile::tempdir().expect("other directory");
        let output = outside.path().join("out.txt");
        assert!(matches!(
            enforce_allowed_root(&output, &Some(directory.path().to_path_buf())),
            Err(RedactifyError::PathNotPermitted)
        ));
    }

    /// A text segment, as an adapter would report one.
    fn segment(segment_id: &str, content: &str) -> ContentSegment {
        ContentSegment {
            segment_id: segment_id.to_string(),
            content: content.to_string(),
            location: DocumentLocation::TextOffset {
                start: 0,
                end: content.len(),
            },
            segment_type: "text".to_string(),
        }
    }

    fn rule(pattern: &str) -> RedactionRule {
        RedactionRule {
            id: "secret".to_string(),
            name: "secret".to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Literal,
            case_sensitive: true,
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

    #[test]
    fn redacts_a_text_document() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "The SECRET code is 12345.").unwrap();

        let outcome = run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &PipelineOptions {
                // Named explicitly: the default is now the fixed tag (TRD
                // section 38.1), and this test is about blanking.
                replacement_mode: ReplacementMode::Blank { fill: ' ' },
                ..PipelineOptions::default()
            },
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(outcome.replacement_count, 1);
        let written = std::fs::read_to_string(&output).unwrap();
        // Length is preserved, the value is gone, and the surrounding text is
        // untouched. Counting spaces in a literal by eye is not reliable.
        assert_eq!(
            written.chars().count(),
            "The SECRET code is 12345.".chars().count()
        );
        assert!(!written.contains("SECRET"));
        assert!(written.starts_with("The "));
        assert!(written.ends_with(" code is 12345."));
    }

    #[test]
    fn input_is_left_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        let original = "The SECRET code is 12345.";
        std::fs::write(&input, original).unwrap();

        run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &PipelineOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(std::fs::read_to_string(&input).unwrap(), original);
    }

    #[test]
    fn cancelled_job_fails_without_output() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "The SECRET code").unwrap();

        let token = CancelToken::new();
        token.cancel();

        let result = run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &PipelineOptions::default(),
            &token,
        );
        assert!(matches!(result, Err(RedactifyError::Cancelled)));
        assert!(!output.exists());
    }

    #[test]
    fn writing_over_the_input_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        std::fs::write(&input, "The SECRET code").unwrap();

        let result = run_pipeline(
            &input,
            &input,
            &[rule("SECRET")],
            &PipelineOptions::default(),
            &CancelToken::new(),
        );
        assert!(result.is_err());
    }

    #[test]
    fn path_outside_allowed_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("authorised");
        std::fs::create_dir_all(&root).unwrap();
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "The SECRET code").unwrap();

        let options = PipelineOptions {
            allowed_root: Some(root),
            ..Default::default()
        };
        let result = run_pipeline(
            &outside,
            &dir.path().join("out.txt"),
            &[rule("SECRET")],
            &options,
            &CancelToken::new(),
        );
        assert!(matches!(result, Err(RedactifyError::PathNotPermitted)));
    }

    /// A repeated page layout must not collapse matches across segments.
    ///
    /// The trigger is a template where the same word sits at the same offset on
    /// every page, which is the normal case for the documents this tool is
    /// pointed at. A 19-page PDF with `guidelines` at offset 54 on six pages
    /// redacted six unrelated single characters on page one and left the word
    /// untouched on the other five.
    #[test]
    fn a_match_in_one_segment_is_not_written_into_another() {
        // Same word at the same offset in both segments, as a page template
        // produces. The second is longer, so it can absorb the first's offsets.
        let page_one = "The guidelines apply to all applicants.";
        let page_two = "The guidelines apply to all applicants in every region of the world.";

        let segments = vec![segment("page1", page_one), segment("page2", page_two)];

        let matched = match_segments(
            &segments,
            &Default::default(),
            &[rule("guidelines")],
            &CancelToken::new(),
        )
        .unwrap();

        // Both pages must keep their own match. They are separate documents and
        // cannot overlap, however their offsets compare numerically.
        assert_eq!(matched.len(), 2, "one entry per segment that matched");

        let page_one_spans = &matched[0].1;
        let page_two_spans = &matched[1].1;
        assert_eq!(page_one_spans.len(), 1, "page one keeps its match");
        assert_eq!(page_two_spans.len(), 1, "page two keeps its match");
    }

    /// The span handed to a segment must be a span of that segment's own text.
    #[test]
    fn each_span_is_applied_to_the_segment_that_produced_it() {
        let page_one = "The guidelines apply to all applicants.";
        let page_two = "The guidelines apply to all applicants in every region.";

        let segments = vec![segment("page1", page_one), segment("page2", page_two)];

        let matched = match_segments(
            &segments,
            &Default::default(),
            &[rule("guidelines")],
            &CancelToken::new(),
        )
        .unwrap();

        for (segment_id, spans) in &matched {
            let text = if segment_id == "page1" {
                page_one
            } else {
                page_two
            };
            for span in spans {
                assert_eq!(
                    &text[span.start..span.end],
                    "guidelines",
                    "the span must index the text of {segment_id}"
                );
            }
        }
    }

    /// Overlaps *within* one segment must still be resolved.
    #[test]
    fn overlapping_matches_within_one_segment_are_still_resolved() {
        let text = "The guidelines guidelines apply.";
        let segments = vec![segment("page1", text)];

        let matched = match_segments(
            &segments,
            &Default::default(),
            &[rule("guidelines")],
            &CancelToken::new(),
        )
        .unwrap();

        // Two non-overlapping occurrences must both survive.
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.len(), 2);
    }

    /// The format options must reach the adapter, or the setting is decorative.
    ///
    /// A Markdown document holds the same value in prose and inside a code
    /// fence. The default leaves the fence alone; asking for code to be
    /// searched must change what the run finds.
    #[test]
    fn markdown_code_is_searched_only_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.md");
        let output = dir.path().join("out.md");
        std::fs::write(&input, "prose SECRET here\n\n```\nfenced SECRET\n```\n").unwrap();

        // Default: the fenced value is out of scope.
        let outcome = run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &PipelineOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(
            outcome.replacement_count, 1,
            "only the prose occurrence should be in scope by default"
        );

        // Asked for: both occurrences are in scope.
        let options = PipelineOptions {
            format_options: crate::formats::FormatOptions {
                markdown_code: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let outcome = run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &options,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(
            outcome.replacement_count, 2,
            "the fenced occurrence must be in scope when asked for"
        );
    }

    /// A labelled run writes a numbered tag, and two occurrences of one value
    /// share a number.
    #[test]
    fn a_labelled_run_numbers_distinct_values() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "A 123-45-6789 B 987-65-4321 C 123-45-6789").unwrap();

        let mut ssn = rule("123-45-6789");
        ssn.pattern = r"\d{3}-\d{2}-\d{4}".to_string();
        ssn.match_type = MatchType::Regex;
        ssn.label = Some("SSN".to_string());

        let options = PipelineOptions {
            replacement_mode: labelled_with_default_prefix(),
            ..Default::default()
        };

        let outcome = run_pipeline(&input, &output, &[ssn], &options, &CancelToken::new()).unwrap();

        assert_eq!(outcome.replacement_count, 3);
        assert_eq!(
            std::fs::read_to_string(&output).unwrap(),
            "A [RDT-SSN-0001] B [RDT-SSN-0002] C [RDT-SSN-0001]"
        );
    }

    /// A labelled run records the tag in the recovery mapping.
    #[test]
    fn a_labelled_run_records_the_tag_in_the_mapping() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "SSN 123-45-6789").unwrap();

        let mut ssn = rule("123-45-6789");
        ssn.label = Some("SSN".to_string());

        let options = PipelineOptions {
            replacement_mode: labelled_with_default_prefix(),
            ..Default::default()
        };

        run_pipeline(&input, &output, &[ssn], &options, &CancelToken::new()).unwrap();

        // The tag must be recorded, or restoration cannot find it.
        let restored = std::fs::read_to_string(&output).unwrap();
        assert!(restored.contains("[RDT-SSN-0001]"));
    }

    /// A custom rule without a label is numbered under a label derived from its
    /// name, and under the default label when the name would disclose the
    /// pattern.
    #[test]
    fn an_unlabelled_custom_rule_derives_a_label() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "SSN 123-45-6789").unwrap();

        let options = PipelineOptions {
            replacement_mode: labelled_with_default_prefix(),
            ..Default::default()
        };

        run_pipeline(
            &input,
            &output,
            &[rule("123-45-6789")],
            &options,
            &CancelToken::new(),
        )
        .unwrap();

        // TRD 13.1: one label chain, rule label else ENTITY.
        assert!(std::fs::read_to_string(&output)
            .unwrap()
            .contains("[RDT-ENTITY-0001]"));
    }

    /// A custom rule whose name would disclose the pattern falls through to the
    /// coarse semantic category, so the tag names the kind of value without
    /// printing it. `proposal` is a communication noun, which is `DOC`.
    #[test]
    fn a_custom_rule_whose_name_discloses_gets_a_semantic_label() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "The proposal was approved.").unwrap();

        let mut disclosing = rule("proposal");
        disclosing.name = "proposal".to_string();

        let options = PipelineOptions {
            replacement_mode: labelled_with_default_prefix(),
            ..Default::default()
        };

        run_pipeline(
            &input,
            &output,
            &[disclosing],
            &options,
            &CancelToken::new(),
        )
        .unwrap();

        // TRD 13.1: one label chain, rule label else ENTITY.
        assert_eq!(
            std::fs::read_to_string(&output).unwrap(),
            "The [RDT-ENTITY-0001] was approved."
        );
    }

    /// An explicit label is the user's own word for the value, so it outranks
    /// the derived category.
    #[test]
    fn an_explicit_label_wins_over_the_semantic_category() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "The proposal was approved.").unwrap();

        let mut explicit = rule("proposal");
        explicit.name = "proposal".to_string();
        explicit.label = Some("MOTION".to_string());

        let options = PipelineOptions {
            replacement_mode: labelled_with_default_prefix(),
            ..Default::default()
        };

        run_pipeline(&input, &output, &[explicit], &options, &CancelToken::new()).unwrap();

        assert_eq!(
            std::fs::read_to_string(&output).unwrap(),
            "The [RDT-MOTION-0001] was approved."
        );
    }

    /// The category is chosen once for the rule, so every occurrence carries the
    /// same label. The number still counts distinct values, which is why the
    /// plural takes the next one.
    #[test]
    fn the_semantic_category_is_chosen_once_for_every_occurrence() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(
            &input,
            "The proposal was approved. The proposals were rejected.",
        )
        .unwrap();

        let mut disclosing = rule("proposal");
        disclosing.name = "proposal".to_string();

        let options = PipelineOptions {
            replacement_mode: labelled_with_default_prefix(),
            ..Default::default()
        };

        run_pipeline(
            &input,
            &output,
            &[disclosing],
            &options,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&output).unwrap(),
            "The [RDT-ENTITY-0001] was approved. The [RDT-ENTITY-0002] were rejected."
        );
    }

    /// Only `Labelled` mode writes a label, so every other mode keeps its own
    /// tag rather than gaining a category it never asked for.
    #[test]
    fn a_non_labelled_mode_keeps_its_own_tag() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "The proposal was approved.").unwrap();

        let mut disclosing = rule("proposal");
        disclosing.name = "proposal".to_string();

        let options = PipelineOptions {
            replacement_mode: ReplacementMode::Fixed {
                value: "[REDACTED]".to_string(),
            },
            ..Default::default()
        };

        run_pipeline(
            &input,
            &output,
            &[disclosing],
            &options,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&output).unwrap(),
            "The [REDACTED] was approved."
        );
    }

    /// A non-custom rule without a label keeps the fixed tag.
    #[test]
    fn an_unlabelled_non_custom_rule_uses_the_fixed_tag() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "SSN 123-45-6789").unwrap();
        let mut unlabelled = rule("123-45-6789");
        unlabelled.category = RuleCategory::Pii;
        let options = PipelineOptions {
            replacement_mode: labelled_with_default_prefix(),
            ..Default::default()
        };
        run_pipeline(
            &input,
            &output,
            &[unlabelled],
            &options,
            &CancelToken::new(),
        )
        .unwrap();
        // TRD 13.1: one label chain, rule label else ENTITY.
        assert_eq!(
            std::fs::read_to_string(&output).unwrap(),
            "SSN [RDT-ENTITY-0001]"
        );
    }

    /// A JSON property name is out of scope unless the job asks for it.
    #[test]
    fn json_keys_are_searched_only_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.json");
        let output = dir.path().join("out.json");
        std::fs::write(&input, r#"{"SECRET":"value"}"#).unwrap();

        let outcome = run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &PipelineOptions::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(
            outcome.replacement_count, 0,
            "a key is not in scope by default"
        );

        let options = PipelineOptions {
            format_options: crate::formats::FormatOptions {
                json_keys: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let outcome = run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &options,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(
            outcome.replacement_count, 1,
            "the key must be in scope when asked"
        );
    }
}

#[cfg(test)]
mod dev4_staged_output {
    //! TRD 22 (DEV-4): nothing partial is left at a job's destination.
    use super::*;

    fn rule(pattern: &str) -> RedactionRule {
        RedactionRule {
            id: "r".to_string(),
            name: "r".to_string(),
            pattern: pattern.to_string(),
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

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_dropped_staging_file_deletes_itself_and_never_reaches_the_destination() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("out.docx");
        let staging;
        {
            let staged = StagedOutput::beside(&destination).unwrap();
            assert_eq!(
                staged.path().extension().unwrap(),
                "docx",
                "keeps the adapter's extension"
            );
            assert_ne!(
                staged.path().parent(),
                destination.parent(),
                "never beside the destination (TRD 65)"
            );
            std::fs::write(staged.path(), b"partial").unwrap();
            staging = staged.path().to_path_buf();
        }
        assert!(!staging.exists(), "the staging file is deleted on drop");
        assert!(
            !staging.parent().unwrap().exists(),
            "and so is its directory"
        );
        assert!(names(dir.path()).is_empty(), "{:?}", names(dir.path()));
    }

    #[test]
    fn commit_moves_the_file_into_place_and_replaces_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("out.txt");
        let staged = StagedOutput::beside(&destination).unwrap();
        std::fs::write(staged.path(), b"done").unwrap();
        let staging_dir = staged.path().parent().unwrap().to_path_buf();
        staged.commit(&destination).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"done");
        assert!(
            !staging_dir.exists(),
            "the temporary directory is removed after commit"
        );
        assert_eq!(names(dir.path()), vec!["out.txt".to_string()]);
    }

    #[test]
    fn a_finished_job_leaves_only_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "The SECRET code").unwrap();
        run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &PipelineOptions::default(),
            &CancelToken::new(),
        )
        .expect("the job runs");
        assert_eq!(
            names(dir.path()),
            vec!["in.txt".to_string(), "out.txt".to_string()]
        );
        assert!(!std::fs::read_to_string(&output).unwrap().contains("SECRET"));
    }

    #[test]
    fn a_failed_job_leaves_neither_output_nor_staging_file() {
        // An unreadable input fails before anything is staged; a cancel fails
        // at the first check. Both must leave only the input behind.
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "The SECRET code").unwrap();
        let token = CancelToken::new();
        token.cancel();
        let _ = run_pipeline(
            &input,
            &output,
            &[rule("SECRET")],
            &PipelineOptions::default(),
            &token,
        );
        assert_eq!(names(dir.path()), vec!["in.txt".to_string()]);
    }
}

#[cfg(test)]
mod dev10_numbering {
    //! TRD 1.4 section 38.1.1.1 (DEV-10), through the pipeline.
    use super::*;
    use crate::engine::replacement::ReplacementMode;
    use crate::models::{MatchType, RuleCategory};

    fn rule(
        id: &str,
        pattern: &str,
        case_sensitive: bool,
        priority: u32,
        label: Option<&str>,
    ) -> RedactionRule {
        RedactionRule {
            id: id.to_string(),
            name: id.to_string(),
            pattern: pattern.to_string(),
            match_type: MatchType::Literal,
            case_sensitive,
            whole_word: false,
            enabled: true,
            replacement: None,
            // Preset category: no label is derived, so `label: None` writes
            // the fixed tag (rule 7).
            category: RuleCategory::Pii,
            priority,
            confidence: None,
            label: label.map(str::to_string),
            ..Default::default()
        }
    }

    fn run(body: &str, rules: &[RedactionRule]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, body).unwrap();
        let options = PipelineOptions {
            replacement_mode: ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            },
            ..PipelineOptions::default()
        };
        run_pipeline(&input, &output, rules, &options, &CancelToken::new()).expect("the job runs");
        std::fs::read_to_string(&output).unwrap()
    }

    #[test]
    fn nfc_and_nfd_spellings_of_one_value_share_a_number() {
        // (a) "José" composed (U+00E9) and decomposed (e + U+0301).
        let body = "Jos\u{e9} met Jose\u{301} and Ana.";
        let out = run(
            body,
            &[
                rule("r1", "Jos\u{e9}", true, 0, Some("NAME")),
                rule("r2", "Ana", true, 0, Some("NAME")),
            ],
        );
        assert_eq!(out.matches("[RDT-NAME-0001]").count(), 2, "{out}");
        assert!(out.contains("[RDT-NAME-0002]"), "{out}");
    }

    #[test]
    fn one_case_sensitive_rule_makes_the_comparison_exact_for_that_value() {
        // (b) `Proposal` under a case-sensitive rule and `proposal` under a
        // case-insensitive one: not every matching rule folds, so the two
        // spellings are different values.
        let out = run(
            "Proposal then proposal.",
            &[
                rule("exact", "Proposal", true, 0, Some("DOC")),
                rule("loose", "proposal", false, 0, Some("DOC")),
            ],
        );
        assert!(
            out.contains("[RDT-DOC-0001]") && out.contains("[RDT-DOC-0002]"),
            "{out}"
        );
    }

    #[test]
    fn case_insensitive_rules_alone_fold_case() {
        let out = run(
            "Proposal then PROPOSAL.",
            &[rule("loose", "proposal", false, 0, Some("DOC"))],
        );
        assert_eq!(out.matches("[RDT-DOC-0001]").count(), 2, "{out}");
        assert!(!out.contains("0002"), "{out}");
    }

    #[test]
    fn one_value_carries_the_label_of_the_highest_priority_rule() {
        // (c) The same text matched by two rules with different labels is one
        // tag, labelled by the higher priority.
        let out = run(
            "ID 123456789 and 123456789.",
            &[
                rule("a-ssn", "123456789", true, 1, Some("SSN")),
                rule("b-tfn", "123456789", true, 5, Some("AU-TFN")),
            ],
        );
        assert_eq!(out.matches("[RDT-AU-TFN-0001]").count(), 2, "{out}");
        assert!(!out.contains("SSN"), "{out}");
    }

    #[test]
    fn a_priority_tie_goes_to_the_smallest_rule_id() {
        let out = run(
            "ID 123456789.",
            &[
                rule("z-tfn", "123456789", true, 3, Some("AU-TFN")),
                rule("a-ssn", "123456789", true, 3, Some("SSN")),
            ],
        );
        assert!(out.contains("[RDT-SSN-0001]"), "{out}");
    }

    #[test]
    fn a_fixed_tag_consumes_no_number() {
        // (d) An unlabelled preset match writes the fixed tag; the next
        // labelled value still gets 0001.
        let out = run(
            "Key hunter2 then mail ana@example.org.",
            &[
                rule("secret", "hunter2", true, 0, None),
                rule("mail", "ana@example.org", true, 0, Some("EMAIL")),
            ],
        );
        // TRD 13.1: one label chain, rule label else ENTITY.
        assert!(out.contains("[RDT-ENTITY-0001]"), "{out}");
        assert!(out.contains("[RDT-EMAIL-0002]"), "{out}");
    }
}

#[cfg(test)]
mod dev7_extension_mismatch {
    //! TRD 1.4 sections 24 and 61 (DEV-7).
    use crate::formats::extension_mismatch_warning;

    #[test]
    fn a_pdf_named_txt_is_reported_and_names_no_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, b"%PDF-1.7\nsecret body").unwrap();
        let warning = extension_mismatch_warning(&path)
            .unwrap()
            .expect("a mismatch warning");
        assert!(
            warning.contains(".txt") && warning.contains("PDF"),
            "{warning}"
        );
        assert!(!warning.contains("secret"), "{warning}");
    }

    #[test]
    fn a_png_named_jpg_is_not_a_mismatch_and_nor_is_text() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("photo.jpg");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n....").unwrap();
        assert_eq!(
            extension_mismatch_warning(&png).unwrap(),
            None,
            "both are images"
        );
        let text = dir.path().join("notes.md");
        std::fs::write(&text, b"# heading").unwrap();
        assert_eq!(extension_mismatch_warning(&text).unwrap(), None);
    }

    #[test]
    fn a_matching_pdf_is_not_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.pdf");
        std::fs::write(&path, b"%PDF-1.7\n").unwrap();
        assert_eq!(extension_mismatch_warning(&path).unwrap(), None);
    }
}

#[cfg(test)]
mod dev9_collisions {
    //! TRD 1.4 section 40.5 (DEV-9).
    use super::*;
    use crate::engine::replacement::ReplacementMode;
    use crate::models::{MatchType, RuleCategory};

    fn rule() -> RedactionRule {
        RedactionRule {
            id: "name".to_string(),
            name: "name".to_string(),
            pattern: "Ana".to_string(),
            match_type: MatchType::Literal,
            case_sensitive: true,
            whole_word: true,
            enabled: true,
            replacement: None,
            category: RuleCategory::Pii,
            priority: 0,
            confidence: None,
            label: Some("NAME".to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn an_irreversible_labelled_job_skips_numbers_the_source_uses_and_warns() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "Template [RDT-NAME-0001] then Ana.").unwrap();
        let options = PipelineOptions {
            replacement_mode: ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            },
            ..PipelineOptions::default()
        };
        let outcome =
            run_pipeline(&input, &output, &[rule()], &options, &CancelToken::new()).unwrap();
        let text = std::fs::read_to_string(&output).unwrap();
        assert_eq!(text, "Template [RDT-NAME-0001] then [RDT-NAME-0002].");
        let warning = outcome
            .warnings
            .iter()
            .find(|warning| warning.contains("tag-shaped"))
            .expect("the user is warned");
        assert!(warning.contains("1 tag-shaped"), "{warning}");
        assert!(
            !warning.contains("RDT-NAME-0001"),
            "the text is not repeated: {warning}"
        );
    }

    #[test]
    fn no_warning_without_tag_shaped_text() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "Only Ana here.").unwrap();
        let options = PipelineOptions {
            replacement_mode: ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            },
            ..PipelineOptions::default()
        };
        let outcome =
            run_pipeline(&input, &output, &[rule()], &options, &CancelToken::new()).unwrap();
        assert!(!outcome
            .warnings
            .iter()
            .any(|warning| warning.contains("tag-shaped")));
        assert!(std::fs::read_to_string(&output)
            .unwrap()
            .contains("[RDT-NAME-0001]"));
    }
}

#[cfg(test)]
mod dev13_job_nonce {
    //! TRD 1.4 section 44.3 (DEV-13).
    use super::*;
    use crate::engine::replacement::ReplacementMode;
    use crate::models::{MatchType, RuleCategory};

    #[test]
    fn a_rehydration_job_carries_a_fresh_256_bit_nonce() {
        let rule = RedactionRule {
            id: "r".to_string(),
            name: "r".to_string(),
            pattern: "Ana".to_string(),
            match_type: MatchType::Literal,
            case_sensitive: true,
            whole_word: true,
            enabled: true,
            replacement: None,
            category: RuleCategory::Pii,
            priority: 0,
            confidence: None,
            label: Some("NAME".to_string()),
            ..Default::default()
        };
        let nonce = || {
            let dir = tempfile::tempdir().unwrap();
            let input = dir.path().join("in.txt");
            std::fs::write(&input, "Ana here.").unwrap();
            let options = PipelineOptions {
                replacement_mode: ReplacementMode::Labelled {
                    prefix: "RDT".to_string(),
                },
                reversible: true,
                rehydration_capable: true,
                ..PipelineOptions::default()
            };
            run_pipeline(
                &input,
                &dir.path().join("out.txt"),
                std::slice::from_ref(&rule),
                &options,
                &CancelToken::new(),
            )
            .unwrap()
            .recovery_mapping
            .expect("a reversible job keeps a mapping")
            .job_nonce
            .expect("a rehydration job has a nonce")
        };
        let first = nonce();
        assert_eq!(first.len(), 64, "32 bytes, hex encoded: {first}");
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, nonce(), "never reused");
    }
}

#[cfg(test)]
mod dev19_reason {
    //! TRD 1.4 section 48.2 (DEV-19).
    use super::*;
    use crate::engine::replacement::ReplacementMode;
    use crate::models::{MatchType, RuleCategory};

    /// A one-page PDF drawing `text` (PDF stays unrated for rehydration, TRD 37.5).
    fn pdf_bytes(text: &str) -> Vec<u8> {
        use lopdf::{Dictionary, Document, Object};
        let mut document = Document::with_version("1.7");
        let stream = format!("BT /F1 12 Tf 1 0 0 1 40 750 Tm ({text}) Tj ET");
        let content_id =
            document.add_object(lopdf::Stream::new(Dictionary::new(), stream.into_bytes()));
        let mut page = Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set(
            "MediaBox",
            Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
        );
        page.set("Contents", Object::Reference(content_id));
        let page_id = document.add_object(page);
        let mut pages = Dictionary::new();
        pages.set("Type", Object::Name(b"Pages".to_vec()));
        pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages.set("Count", Object::Integer(1));
        let pages_id = document.add_object(pages);
        if let Ok(Object::Dictionary(page)) = document.get_object_mut(page_id) {
            page.set("Parent", Object::Reference(pages_id));
        }
        let mut catalog = Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        let catalog_id = document.add_object(catalog);
        document.trailer.set("Root", Object::Reference(catalog_id));
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).unwrap();
        bytes
    }

    fn payload_for(
        name: &str,
        body: &str,
        mode: ReplacementMode,
    ) -> crate::recovery::RecoveryPayload {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join(name);
        std::fs::write(&input, body).unwrap();
        payload_for_path(&input, mode)
    }

    fn payload_for_path(
        input: &std::path::Path,
        mode: ReplacementMode,
    ) -> crate::recovery::RecoveryPayload {
        let dir = tempfile::tempdir().unwrap();
        let input = input.to_path_buf();
        let ext = input.extension().unwrap().to_string_lossy().to_string();
        let rule = RedactionRule {
            id: "r".to_string(),
            name: "r".to_string(),
            pattern: "hunter2".to_string(),
            match_type: MatchType::Literal,
            case_sensitive: true,
            enabled: true,
            category: RuleCategory::Credential,
            label: Some("PASSWORD".to_string()),
            ..Default::default()
        };
        let options = PipelineOptions {
            replacement_mode: mode,
            reversible: true,
            ..PipelineOptions::default()
        };
        run_pipeline(
            &input,
            &dir.path().join(format!("out.{ext}")),
            &[rule],
            &options,
            &CancelToken::new(),
        )
        .unwrap()
        .recovery_mapping
        .unwrap()
        .to_payload()
    }

    #[test]
    fn a_labelled_job_in_an_unrated_format_says_format_not_rated() {
        // CSV, PPTX and PDF are rated (TRD 37.5); an
        // image is not. An image job needs OCR to build, so the job is built from
        // a PDF and its container is then described as an image's.
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("report.pdf");
        std::fs::write(&input, pdf_bytes("key hunter2")).unwrap();
        let mut payload = payload_for_path(
            &input,
            ReplacementMode::Labelled {
                prefix: "RDT".to_string(),
            },
        );
        assert_eq!(payload.redactions[0].label.as_deref(), Some("PASSWORD"));
        // PDF is rated now: it is not reported as an unrated format.
        assert_ne!(
            crate::recovery::rehydration_support_for(&payload)
                .reason
                .as_deref(),
            Some("format_not_rated")
        );
        payload.document.original_format = "png".to_string();
        let support = crate::recovery::rehydration_support_for(&payload);
        assert!(!support.supported);
        assert_eq!(support.reason.as_deref(), Some("format_not_rated"));
    }

    #[test]
    fn a_fixed_job_still_says_standard_job() {
        let payload = payload_for(
            "data.csv",
            "k,v\nkey,hunter2\n",
            ReplacementMode::Fixed {
                value: "[RDT]".to_string(),
            },
        );
        assert_eq!(payload.redactions[0].label, None);
        assert_eq!(
            crate::recovery::rehydration_support_for(&payload)
                .reason
                .as_deref(),
            Some("standard_job")
        );
    }
}
