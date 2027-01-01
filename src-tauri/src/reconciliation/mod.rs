//! The reconciliation engine (TRD 1.4 section 45).
//!
//! Analyses a document returned by an external AI tool and determines whether
//! its placeholders can safely be associated with the encrypted recovery
//! mapping. The analysis never restores anything: reconciliation and
//! restoration are separate operations (TRD 1.4 section 45.1), and this
//! module touches no document at all — it only reads the segments handed to
//! it.
//!
//! Every model here is frontend-safe: none of them carries an original
//! sensitive value (TRD 1.4 section 45.9).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::{RedactifyError, Result};
use crate::formats::{ContentSegment, UnsupportedContent};
use crate::models::DocumentLocation;
use crate::placeholder::collision;
use crate::recovery::RecoveryPayload;

/// The classification of one placeholder after analysis
/// (TRD 1.4 section 45.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceholderStatus {
    ExactMatch,
    Missing,
    Unknown,
    Altered,
    DuplicateOccurrence,
    Ambiguous,
    UnsupportedLocation,
}

/// The overall reconciliation outcome (TRD 1.4 section 45.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReconciliationStatus {
    Ready,
    ReadyWithWarnings,
    RequiresUserReview,
    Blocked,
}

/// The analysis of one placeholder (TRD 1.4 section 45.9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceholderReconciliationResult {
    pub placeholder: String,
    pub status: PlaceholderStatus,
    pub expected_occurrences: usize,
    pub actual_occurrences: usize,
    /// Where the placeholder was found, as far as the format supports
    /// locations (TRD 1.4 section 45.7). Empty when it was not found.
    pub locations: Vec<DocumentLocation>,
    /// Advisory candidates for an altered or ambiguous identifier. Never a
    /// basis for automatic restoration (TRD 1.4 section 45.6).
    pub candidate_matches: Vec<String>,
    pub requires_user_review: bool,
    /// The TRD 1.4 section 68 identifier for this status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
}

impl PlaceholderStatus {
    /// The section 68 identifier for a status that needs attention.
    pub fn diagnostic(self) -> Option<&'static str> {
        match self {
            Self::Missing => Some("RCN-001"),
            Self::Unknown => Some("RCN-002"),
            Self::Altered => Some("RCN-003"),
            Self::Ambiguous => Some("RCN-004"),
            Self::UnsupportedLocation => Some("RCN-005"),
            Self::ExactMatch | Self::DuplicateOccurrence => None,
        }
    }
}

/// The complete reconciliation report (TRD 1.4 section 45.10).
///
/// Safe to send to the frontend: identifiers name kinds of values, never the
/// values themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReconciliationReport {
    pub recovery_id: String,
    pub document_id: String,
    pub total_expected_placeholders: usize,
    pub exact_matches: usize,
    pub missing_placeholders: usize,
    pub unknown_placeholders: usize,
    pub altered_placeholders: usize,
    pub duplicated_occurrences: usize,
    pub ambiguous_placeholders: usize,
    pub unsupported_locations: usize,
    pub results: Vec<PlaceholderReconciliationResult>,
    pub status: ReconciliationStatus,
    /// Sentences describing content the returned document holds that could
    /// not be inspected, and association evidence that is weaker than
    /// certain (TRD 1.4 section 44.3).
    pub warnings: Vec<String>,
    /// REC-004 when the report is `Blocked` (TRD 1.4 section 68).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    /// WP2 / TRD 44.3: the container's job nonce, surfaced for the hand-off
    /// comparison. Non-sensitive by construction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_nonce: Option<String>,
    /// The residual-risk warnings persisted with the job (TRD 1.4 section
    /// 59.7), surfaced so a review sees what the engine flagged at redaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residual_warnings: Option<Vec<String>>,
}

/// Compare a returned document's provenance marker with the container's job
/// nonce (DEF-14). A marker that names another job blocks the report;
/// no marker, or no nonce in the container, changes nothing. Returns whether
/// the marker named a different job.
pub fn apply_marker(
    report: &mut ReconciliationReport,
    returned: &std::path::Path,
    payload: &RecoveryPayload,
) -> Result<bool> {
    let (Some(marker), Some(nonce)) = (
        crate::recovery::marker::read(returned)?,
        payload.job_nonce.as_deref(),
    ) else {
        return Ok(false);
    };
    if marker == nonce {
        return Ok(false);
    }
    report.status = ReconciliationStatus::Blocked;
    report.diagnostic = Some("REC-004".to_string());
    report.warnings.push(
        "This document carries the provenance marker of a different Redactify job, so this recovery file does not belong to it."
            .to_string(),
    );
    Ok(true)
}

/// Tag-shaped tokens read from a returned document (DEV-25, TRD 54.8).
pub const MAX_RETURNED_TOKENS: usize = 1_000_000;

/// Classify every placeholder in a returned document against the recovery
/// mapping (TRD 1.4 sections 45 and 45.2).
///
/// `returned_segments` is the content extracted from the returned document;
/// `unsupported` is the content its adapter could not inspect. The payload
/// must already have been authenticated and schema-validated.
pub fn analyse(
    returned_segments: &[ContentSegment],
    unsupported: &[UnsupportedContent],
    payload: &RecoveryPayload,
) -> Result<ReconciliationReport> {
    analyse_cancellable(
        returned_segments,
        unsupported,
        payload,
        &crate::engine::pipeline::CancelToken::new(),
    )
}

/// [`analyse`], stopping with the job's cancel request between segments
/// (C67), so a crafted returned file cannot hold a job that was cancelled.
pub fn analyse_cancellable(
    returned_segments: &[ContentSegment],
    unsupported: &[UnsupportedContent],
    payload: &RecoveryPayload,
    cancel: &crate::engine::pipeline::CancelToken,
) -> Result<ReconciliationReport> {
    let mapping = payload
        .placeholder_mapping
        .as_ref()
        .ok_or(RedactifyError::InvalidRecoveryFile)?;

    let config = payload
        .placeholder_configuration
        .clone()
        .unwrap_or_default();

    // Every identifier-shaped token the returned document contains, so the
    // same shape recognition governs unknown detection here and collision
    // detection at generation time (TRD 1.4 section 40.5).
    // The token scan returns each identifier shape once per segment, so the
    // occurrence count comes from a boundary-aware scan per token: a
    // placeholder that appears three times must count three times
    // (TRD 1.4 section 45.7).
    // C67: each segment's tokens are kept, so a token is counted only in
    // the segments that hold it, not across tags x segments.
    let segment_tokens: Vec<Vec<String>> = returned_segments
        .iter()
        .map(|segment| {
            collision::identifier_tokens(
                &segment.content,
                &config.prefix,
                &config.separator,
                crate::placeholder::identifier::MAX_IDENTIFIER_LEN,
            )
        })
        .collect();
    let mut unique_tokens: Vec<String> = segment_tokens.iter().flatten().cloned().collect();
    // TRD 1.4 section 54.8 (DEV-25): a returned document full of
    // tag-shaped tokens cannot drive unbounded work.
    if unique_tokens.len() > MAX_RETURNED_TOKENS {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    unique_tokens.sort();
    unique_tokens.dedup();
    let mut token_counts: HashMap<String, usize> = HashMap::new();
    let mut token_locations: HashMap<String, Vec<DocumentLocation>> = HashMap::new();
    for (segment, tokens) in returned_segments.iter().zip(&segment_tokens) {
        cancel.check()?;
        let mut tokens: Vec<&String> = tokens.iter().collect();
        tokens.sort();
        tokens.dedup();
        for token in tokens {
            let count = count_token(&segment.content, token, &config.separator);
            if count > 0 {
                *token_counts.entry(token.clone()).or_insert(0) += count;
                token_locations
                    .entry(token.clone())
                    .or_default()
                    .push(segment.location.clone());
            }
        }
    }

    let expected: HashSet<&str> = mapping
        .entities
        .iter()
        .map(|entity| entity.placeholder.as_str())
        .collect();
    let unknown_tokens: Vec<String> = token_counts
        .keys()
        .filter(|token| !expected.contains(token.as_str()))
        .cloned()
        .collect();

    // Returned segment ids, so an entity whose recorded segment is absent
    // from the returned document can be distinguished from one whose text
    // simply changed.
    let returned_segment_ids: HashSet<&str> = returned_segments
        .iter()
        .map(|segment| segment.segment_id.as_str())
        .collect();

    // DEV-17 (TRD 46.4): bracketed text that no longer parses as an identifier
    // (`[RDT-NAME 0001]`, `[RDT_NAME_0001]`) is still offered as a candidate
    // for an expected tag that is otherwise missing. Compared on letters and
    // digits only, within the same edit distance of 2.
    let loose_spans: Vec<String> = {
        let mut spans: Vec<String> = returned_segments
            .iter()
            .flat_map(|segment| bracketed_spans(&segment.content))
            .filter(|span| !token_counts.contains_key(span))
            .collect();
        spans.sort();
        spans.dedup();
        spans
    };

    let mut results: Vec<PlaceholderReconciliationResult> = Vec::new();
    let mut claimed_candidates: HashSet<String> = HashSet::new();

    for entity in &mapping.entities {
        let actual = token_counts.get(&entity.placeholder).copied().unwrap_or(0);
        let expected_occurrences = entity.occurrences.len();
        let locations = token_locations
            .get(&entity.placeholder)
            .cloned()
            .unwrap_or_default();

        let (status, candidates, requires_review) = if actual == 0 {
            // Sequence similarity first (TRD 1.4 section 45.6; D-152 amended
            // 2026-12-20): a tag with this job's prefix and this tag's number
            // under another label is the same entity relabelled. It outranks
            // edit-distance candidates, whose number may name another value.
            let same_number: Vec<(usize, usize, String)> = unknown_tokens
                .iter()
                .filter(|token| same_number_other_label(token, &entity.placeholder, &config))
                .map(|token| (0, 0, token.clone()))
                .collect();
            // Advisory candidate matching for an altered identifier
            // (TRD 1.4 section 45.6): close in edit distance, and shaped like
            // this configuration's identifiers. Never proof of identity.
            let mut candidates: Vec<(usize, usize, String)> = if !same_number.is_empty() {
                same_number
            } else {
                unknown_tokens
                    .iter()
                    .filter_map(|token| {
                        // Compared inside the brackets: the brackets (TRD 1.4
                        // section 40.2) are syntax, not part of the identity, so a
                        // returned `RDT-PERSON-0002` is as close to
                        // `[RDT-PERSON-0001]` as it was to `RDT-PERSON-0001`. A
                        // tool that only stripped the brackets gives distance 0 and
                        // is still reported for review, never restored silently.
                        let returned = crate::placeholder::identifier::unbracketed(token);
                        let expected =
                            crate::placeholder::identifier::unbracketed(&entity.placeholder);
                        let distance = edit_distance(returned, expected, 2)?;
                        Some((osa_distance(returned, expected), distance, token.clone()))
                    })
                    .collect()
            };
            if candidates.is_empty() {
                let expected_key = letters_and_digits(&entity.placeholder);
                candidates = loose_spans
                    .iter()
                    .filter_map(|span| {
                        let returned = letters_and_digits(span);
                        let distance = edit_distance(&returned, &expected_key, 2)?;
                        Some((
                            osa_distance(&returned, &expected_key),
                            distance,
                            span.clone(),
                        ))
                    })
                    .collect();
            }
            // Which tokens are candidates is decided by edit distance alone (above);
            // the order they are shown in puts a swap of two adjacent characters,
            // a common slip, ahead of two unrelated edits (owner decision, option C).
            candidates.sort();
            let candidates: Vec<String> =
                candidates.into_iter().map(|(_, _, token)| token).collect();
            if candidates.len() == 1 {
                (PlaceholderStatus::Altered, candidates, true)
            } else if candidates.len() > 1 {
                (PlaceholderStatus::Ambiguous, candidates, true)
            } else {
                // The segment the entity was redacted in may have been
                // replaced by content the adapter cannot inspect; that is a
                // location problem, not a text problem
                // (TRD 1.4 section 45.8).
                let recorded_segments_absent = entity.occurrences.iter().all(|occurrence| {
                    !returned_segment_ids.contains(occurrence.segment_id.as_str())
                });
                if recorded_segments_absent && !unsupported.is_empty() {
                    (PlaceholderStatus::UnsupportedLocation, Vec::new(), true)
                } else {
                    // Missing placeholders are reported and never reinserted;
                    // there is no inferred location to resolve
                    // (TRD 1.4 section 45.4).
                    (PlaceholderStatus::Missing, Vec::new(), false)
                }
            }
        } else if actual > expected_occurrences {
            // A new occurrence of a valid placeholder is not necessarily
            // invalid (TRD 1.4 section 45.7); it is reported as additional.
            (PlaceholderStatus::DuplicateOccurrence, Vec::new(), false)
        } else {
            (PlaceholderStatus::ExactMatch, Vec::new(), false)
        };

        if status == PlaceholderStatus::Altered || status == PlaceholderStatus::Ambiguous {
            for candidate in &candidates {
                claimed_candidates.insert(candidate.clone());
            }
        }

        results.push(PlaceholderReconciliationResult {
            placeholder: entity.placeholder.clone(),
            status,
            expected_occurrences,
            actual_occurrences: actual,
            locations,
            candidate_matches: candidates,
            requires_user_review: requires_review,
            diagnostic: status.diagnostic().map(str::to_string),
        });
    }

    // Unknown identifiers are reported and never restored, and must not be
    // mapped to another entity on similarity alone (TRD 1.4 section 45.5).
    // A token already claimed as an altered candidate keeps that role.
    for token in &unknown_tokens {
        if claimed_candidates.contains(token) {
            continue;
        }
        results.push(PlaceholderReconciliationResult {
            placeholder: token.clone(),
            status: PlaceholderStatus::Unknown,
            expected_occurrences: 0,
            actual_occurrences: token_counts.get(token).copied().unwrap_or(0),
            locations: token_locations.get(token).cloned().unwrap_or_default(),
            candidate_matches: Vec::new(),
            requires_user_review: true,
            diagnostic: PlaceholderStatus::Unknown.diagnostic().map(str::to_string),
        });
    }

    let count = |status: PlaceholderStatus| {
        results
            .iter()
            .filter(|result| result.status == status)
            .count()
    };

    // Content the returned document's adapter could not inspect is disclosed
    // rather than silently ignored (TRD 1.4 section 76 constraint 14).
    let mut warnings: Vec<String> = unsupported
        .iter()
        .map(|item| item.message.clone())
        .collect();

    // Association confidence (TRD 1.4 section 44.3): the placeholder
    // inventory is the strongest evidence the reconciliation engine has that
    // this recovery package belongs to this returned document. A returned
    // document containing NONE of the expected identifiers cannot be
    // associated with reasonable confidence - it is either the wrong document
    // or the external tool removed every placeholder - and proceeding would
    // present a wall of Missing rows as a normal outcome. The report is
    // Blocked, and the evidence is stated.
    // Association evidence (TRD 1.4 section 44.3), three kinds in increasing
    // order of weakness:
    //   1. an EXPECTED placeholder present in the returned document;
    //   2. a reported altered/ambiguous CANDIDATE present in the returned
    //      document - the user can still confirm it, so association is plausible;
    //   3. uninspectable content that could explain an absence.
    // An unknown identifier the returned document happens to contain is not
    // evidence for the association at all.
    // When NONE of these hold, the package and the document cannot be
    // associated with reasonable confidence: proceeding would present a wall
    // of Missing rows as a normal outcome, so the report is Blocked and the
    // evidence is stated.
    let found: usize = results
        .iter()
        .filter(|result| result.actual_occurrences > 0 && result.expected_occurrences > 0)
        .count();
    let candidate_evidence = results.iter().any(|result| {
        result.expected_occurrences > 0
            && result.actual_occurrences == 0
            && result
                .candidate_matches
                .iter()
                .any(|candidate| token_counts.get(candidate).copied().unwrap_or(0) > 0)
    });
    let association_unresolved = found == 0 && !candidate_evidence && !mapping.entities.is_empty();
    let absence_explainable = !unsupported.is_empty();
    if association_unresolved && !absence_explainable {
        warnings.push(format!(
            "Low association confidence: none of the {} placeholder identifier(s) in the recovery package were found in the returned document, so the package and the document cannot be associated with reasonable confidence. Confirm that the returned document is the one this recovery file was created for.",
            mapping.entities.len()
        ));
    }

    // TRD 1.4 section 45.10: Blocked is the state in which the package and
    // the document cannot be associated; it outranks every other verdict
    // because proceeding would act on the wrong mapping. Uninspectable
    // content keeps the report reviewable instead: the absence of every
    // placeholder has an explanation the user can check.
    let status = if association_unresolved && !absence_explainable {
        ReconciliationStatus::Blocked
    } else if results.iter().any(|result| result.requires_user_review) {
        ReconciliationStatus::RequiresUserReview
    } else if count(PlaceholderStatus::DuplicateOccurrence) > 0
        || count(PlaceholderStatus::Missing) > 0
        || !warnings.is_empty()
    {
        ReconciliationStatus::ReadyWithWarnings
    } else {
        ReconciliationStatus::Ready
    };

    Ok(ReconciliationReport {
        recovery_id: payload.recovery_id.clone().unwrap_or_default(),
        document_id: payload.document.document_id.clone().unwrap_or_default(),
        total_expected_placeholders: mapping.entities.len(),
        exact_matches: count(PlaceholderStatus::ExactMatch),
        missing_placeholders: count(PlaceholderStatus::Missing),
        unknown_placeholders: count(PlaceholderStatus::Unknown),
        altered_placeholders: count(PlaceholderStatus::Altered),
        duplicated_occurrences: count(PlaceholderStatus::DuplicateOccurrence),
        ambiguous_placeholders: count(PlaceholderStatus::Ambiguous),
        unsupported_locations: count(PlaceholderStatus::UnsupportedLocation),
        results,
        status,
        warnings,
        diagnostic: (status == ReconciliationStatus::Blocked).then(|| "REC-004".to_string()),
        job_nonce: payload.job_nonce.clone(),
        residual_warnings: payload.residual_warnings.clone(),
    })
}

/// How many times `token` appears in `content`, at identifier boundaries.
///
/// The boundary rule is the one
/// [`crate::placeholder::collision::identifier_tokens`] uses: a separator
/// run is part of the identifier, so `RDT-PERSON-0001-9` is ONE altered
/// identifier rather than an occurrence of `RDT-PERSON-0001` followed by
/// residue (TRD 1.4 section 45.6: altered identifiers must never be
/// restored automatically). The two implementations must agree, or an
/// altered identifier would be counted and restored as an exact match.
fn count_token(content: &str, token: &str, separator: &str) -> usize {
    if token.is_empty() {
        return 0;
    }
    let bytes = content.as_bytes();
    let separator = separator.chars().next().unwrap_or('-');
    let separator_continues = |index: usize| {
        // A separator followed by an alphanumeric continues the identifier:
        // it is the next segment, not a boundary.
        bytes[index] as char == separator
            && index + 1 < bytes.len()
            && bytes[index + 1].is_ascii_alphanumeric()
    };
    let mut count = 0usize;
    let mut start = 0usize;
    while let Some(position) = content[start..].find(token) {
        let begin = start + position;
        let end = begin + token.len();
        let before = if begin == 0 {
            None
        } else {
            Some(bytes[begin - 1])
        };
        let boundary_before = !matches!(
            before,
            Some(byte) if byte.is_ascii_alphanumeric() || byte as char == separator
        );
        let boundary_after =
            end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || separator_continues(end));
        if boundary_before && boundary_after {
            count += 1;
        }
        start = begin + token.len();
    }
    count
}

/// Every `[...]` span of at most 64 characters with no nested bracket or line
/// break (DEV-17).
fn bracketed_spans(content: &str) -> Vec<String> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (index, c) in content.char_indices() {
        match c {
            '[' => start = Some(index),
            ']' => {
                if let Some(from) = start.take() {
                    let span = &content[from..=index];
                    if span.chars().count() <= 64 {
                        spans.push(span.to_string());
                    }
                }
            }
            '\n' | '\r' => start = None,
            _ => {}
        }
    }
    spans
}

/// Upper-case letters and digits only, for the loose comparison of DEV-17.
/// Whether `returned` is `expected` with only its label changed: the same
/// prefix and the same number, as written, under a different label. Labels may
/// contain the separator, so the prefix ends at the first separator and the
/// number starts after the last.
fn same_number_other_label(
    returned: &str,
    expected: &str,
    config: &crate::placeholder::PlaceholderConfig,
) -> bool {
    fn parts<'a>(tag: &'a str, separator: &str) -> Option<(&'a str, &'a str, &'a str)> {
        let bare = crate::placeholder::identifier::unbracketed(tag);
        let (prefix, rest) = bare.split_once(separator)?;
        let (label, number) = rest.rsplit_once(separator)?;
        let numeric = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
        (numeric && !label.is_empty()).then_some((prefix, label, number))
    }
    let separator = config.separator.as_str();
    match (parts(returned, separator), parts(expected, separator)) {
        (Some((rp, rl, rn)), Some((ep, el, en))) => {
            rp == config.prefix && rp == ep && rn == en && rl != el
        }
        _ => false,
    }
}

fn letters_and_digits(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Bounded Levenshtein distance, or `None` beyond `max`.
///
/// Strings whose lengths differ by more than `max` are refused before the
/// matrix is built, so a long returned token cannot make the analysis allocate
/// without limit (TRD 1.4 section 76 constraint 15).
fn edit_distance(left: &str, right: &str, max: usize) -> Option<usize> {
    if left == right {
        return Some(0);
    }
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    if left.len().abs_diff(right.len()) > max {
        return None;
    }
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0usize; right.len() + 1];
    for (i, l) in left.iter().enumerate() {
        current[0] = i + 1;
        for (j, r) in right.iter().enumerate() {
            let substitution = previous[j] + usize::from(l != r);
            current[j + 1] = (previous[j + 1] + 1).min(current[j] + 1).min(substitution);
        }
        if *current.iter().min().unwrap_or(&max) > max {
            return None;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let distance = previous[right.len()];
    (distance <= max).then_some(distance)
}

/// Optimal string alignment distance: Levenshtein with a swap of two adjacent
/// characters counted as one edit, each substring edited at most once.
///
/// Used only to order candidates that `edit_distance` has already admitted,
/// never to admit one (TRD 45.6: matching is advisory). Admitted strings are
/// at most 64 characters or identifier-shaped and within 2 edits of each
/// other, so the full matrix is small.
fn osa_distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let width = right.len() + 1;
    let mut d = vec![0usize; (left.len() + 1) * width];
    for i in 0..=left.len() {
        d[i * width] = i;
    }
    for (j, cell) in d.iter_mut().enumerate().take(width) {
        *cell = j;
    }
    for i in 1..=left.len() {
        for j in 1..=right.len() {
            let cost = usize::from(left[i - 1] != right[j - 1]);
            let mut best = (d[(i - 1) * width + j] + 1)
                .min(d[i * width + j - 1] + 1)
                .min(d[(i - 1) * width + j - 1] + cost);
            if i > 1 && j > 1 && left[i - 1] == right[j - 2] && left[i - 2] == right[j - 1] {
                best = best.min(d[(i - 2) * width + j - 2] + 1);
            }
            d[i * width + j] = best;
        }
    }
    d[left.len() * width + right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::DocumentLocation;
    use crate::placeholder::{
        PlaceholderConfig, PlaceholderEntity, PlaceholderMapping, PlaceholderOccurrence,
    };
    use crate::recovery::{DocumentIdentity, RecoveryMode, RecoveryPayload};

    pub(super) fn segment(id: &str, content: &str) -> ContentSegment {
        ContentSegment {
            segment_id: id.to_string(),
            content: content.to_string(),
            location: DocumentLocation::TextOffset { start: 0, end: 0 },
            segment_type: "text".to_string(),
        }
    }

    fn entity(placeholder: &str, value: &str, occurrences: usize) -> PlaceholderEntity {
        PlaceholderEntity {
            entity_id: format!("entity-{placeholder}"),
            placeholder: placeholder.to_string(),
            category: "ENTITY".to_string(),
            original_value: value.to_string(),
            occurrences: (0..occurrences)
                .map(|index| PlaceholderOccurrence {
                    occurrence_id: format!("occurrence-{placeholder}-{index}"),
                    location: DocumentLocation::TextOffset { start: 0, end: 0 },
                    segment_id: "s1".to_string(),
                    original_context_hash: None,
                    original_text: None,
                })
                .collect(),
        }
    }

    fn payload(entities: Vec<PlaceholderEntity>, config: PlaceholderConfig) -> RecoveryPayload {
        RecoveryPayload {
            format_version: crate::recovery::REHYDRATION_PAYLOAD_VERSION,
            recovery_mode: RecoveryMode::RehydrationCapable,
            recovery_id: Some("recovery-1".to_string()),
            placeholder_configuration: Some(config),
            placeholder_mapping: Some(PlaceholderMapping {
                mapping_id: "mapping-1".to_string(),
                document_id: "document-1".to_string(),
                entities,
                mapping_version: crate::placeholder::MAPPING_VERSION,
            }),
            format_metadata: None,
            document: DocumentIdentity {
                document_id: Some("document-1".to_string()),
                original_filename: "in.txt".to_string(),
                original_format: "txt".to_string(),
                original_sha256: "0".repeat(64),
                redacted_sha256: "0".repeat(64),
            },
            redactions: Vec::new(),
            job_nonce: None,
            residual_warnings: None,
            rehydration: None,
            original_parts: None,
        }
    }

    pub(super) fn one_entity_payload(
        placeholder: &str,
        value: &str,
        occurrences: usize,
    ) -> RecoveryPayload {
        payload(
            vec![entity(placeholder, value, occurrences)],
            PlaceholderConfig::default(),
        )
    }

    /// C67: reconciliation honours the job's cancel request.
    #[test]
    fn a_cancelled_reconciliation_stops() {
        let payload = one_entity_payload("RDT-PERSON-0001", "Jane", 1);
        let segments = vec![segment("s1", "A RDT-PERSON-0001.")];
        let cancel = crate::engine::pipeline::CancelToken::new();
        cancel.cancel();
        assert!(analyse_cancellable(&segments, &[], &payload, &cancel).is_err());
    }

    /// C67: many distinct tags across many segments must not cost
    /// tags x segments scans.
    #[test]
    fn many_unique_tags_reconcile_in_linear_time() {
        let payload = one_entity_payload("RDT-PERSON-0001", "Jane", 1);
        let segments: Vec<ContentSegment> = (0..12_000)
            .map(|n| segment(&format!("s{n}"), &format!("x RDT-PERSON-{n:05} y")))
            .collect();
        let started = std::time::Instant::now();
        let _ = analyse(&segments, &[], &payload);
        assert!(
            started.elapsed().as_secs() < 3,
            "took {:?}",
            started.elapsed()
        );
    }

    /// TRD 1.4 section 45.3: an exact match is identified as such.
    #[test]
    fn an_exact_match_is_identified() {
        let payload = one_entity_payload("RDT-PERSON-0001", "Jane", 2);
        let segments = vec![segment("s1", "A RDT-PERSON-0001 and RDT-PERSON-0001.")];
        let report = analyse(&segments, &[], &payload).unwrap();
        assert_eq!(report.exact_matches, 1);
        assert_eq!(report.status, ReconciliationStatus::Ready);
        let result = &report.results[0];
        assert_eq!(result.status, PlaceholderStatus::ExactMatch);
        assert_eq!(result.actual_occurrences, 2);
        assert!(!result.requires_user_review);
    }

    /// TRD 1.4 section 45.4: a missing placeholder is reported and marked for
    /// no automatic reinsertion.
    #[test]
    fn a_missing_placeholder_is_reported() {
        let payload = one_entity_payload("RDT-ORG-0001", "Acme", 1);
        let segments = vec![segment("s1", "nothing here")];
        let report = analyse(&segments, &[], &payload).unwrap();
        assert_eq!(report.missing_placeholders, 1);
        assert_eq!(report.results[0].status, PlaceholderStatus::Missing);
    }

    /// TRD 1.4 section 45.5: an identifier the mapping does not know is
    /// reported as unknown and requires review.
    #[test]
    fn an_unknown_identifier_is_reported() {
        let payload = one_entity_payload("RDT-PERSON-0001", "Jane", 1);
        let segments = vec![segment("s1", "RDT-PERSON-0001 and RDT-ORG-0999")];
        let report = analyse(&segments, &[], &payload).unwrap();
        assert_eq!(report.unknown_placeholders, 1);
        let unknown = report
            .results
            .iter()
            .find(|result| result.status == PlaceholderStatus::Unknown)
            .expect("an unknown result");
        assert_eq!(unknown.placeholder, "RDT-ORG-0999");
        assert!(unknown.requires_user_review);
        assert_eq!(report.status, ReconciliationStatus::RequiresUserReview);
    }

    /// TRD 1.4 section 45.6: a one-character alteration is an advisory
    /// candidate requiring user review, never an automatic match.
    #[test]
    fn an_altered_identifier_is_reported_with_a_candidate() {
        let payload = one_entity_payload("RDT-PERSON-0001", "Jane", 1);
        let segments = vec![segment("s1", "see RDT-PERSON-01 for details")];
        let report = analyse(&segments, &[], &payload).unwrap();
        assert_eq!(report.altered_placeholders, 1);
        let altered = &report.results[0];
        assert_eq!(altered.status, PlaceholderStatus::Altered);
        assert_eq!(altered.candidate_matches, vec!["RDT-PERSON-01"]);
        assert!(altered.requires_user_review);
        assert_eq!(report.status, ReconciliationStatus::RequiresUserReview);
    }

    /// Two candidates for one expected identifier are ambiguous and must
    /// remain unresolved (TRD 1.4 section 45.6).
    #[test]
    fn two_candidates_are_ambiguous() {
        let payload = one_entity_payload("RDT-ORG-0001", "Acme", 1);
        let segments = vec![segment(
            "s1",
            "RDT-ORG-01 written twice: RDT-ORG-01. And a real one elsewhere RDT-ORG-0002",
        )];
        let report = analyse(&segments, &[], &payload).unwrap();
        let ambiguous = report
            .results
            .iter()
            .find(|result| result.placeholder == "RDT-ORG-0001")
            .unwrap();
        assert_eq!(ambiguous.status, PlaceholderStatus::Ambiguous);
        assert_eq!(ambiguous.candidate_matches.len(), 2);
    }

    /// TRD 1.4 section 45.6 (sequence similarity; D-152 amended 2026-12-20):
    /// a returned tag with the job's prefix and an expected tag's number but
    /// another label is that tag's single candidate, for review only.
    #[test]
    fn a_relabelled_tag_with_the_same_number_is_the_single_candidate() {
        let payload = payload(
            vec![
                entity("RDT-DOC-0001", "Acme", 2),
                entity("RDT-DOC-0002", "Jane", 1),
            ],
            PlaceholderConfig::default(),
        );
        let segments = vec![segment(
            "s1",
            "RDT-NOUN-0001 met RDT-NOUN-0002 at RDT-NOUN-0001.",
        )];
        let report = analyse(&segments, &[], &payload).unwrap();
        for (expected, returned) in [
            ("RDT-DOC-0001", "RDT-NOUN-0001"),
            ("RDT-DOC-0002", "RDT-NOUN-0002"),
        ] {
            let result = report
                .results
                .iter()
                .find(|result| result.placeholder == expected)
                .unwrap();
            assert_eq!(result.status, PlaceholderStatus::Altered, "{expected}");
            assert_eq!(result.candidate_matches, vec![returned.to_string()]);
            assert!(result.requires_user_review);
        }
        assert_eq!(report.unknown_placeholders, 0);
        assert_eq!(report.status, ReconciliationStatus::RequiresUserReview);
    }

    /// A same-number tag outranks nearby tags whose NUMBER differs: those
    /// name other values, so they are not offered beside it.
    #[test]
    fn a_same_number_candidate_replaces_different_number_candidates() {
        let payload = payload(
            vec![
                entity("RDT-NOUN-0003", "Acme", 1),
                entity("RDT-DOC-0001", "Jane", 1),
            ],
            PlaceholderConfig::default(),
        );
        let segments = vec![segment("s1", "RDT-NOUN-0001 and RDT-ENTITY-0003")];
        let report = analyse(&segments, &[], &payload).unwrap();
        let result = report
            .results
            .iter()
            .find(|result| result.placeholder == "RDT-NOUN-0003")
            .unwrap();
        assert_eq!(result.status, PlaceholderStatus::Altered);
        assert_eq!(
            result.candidate_matches,
            vec!["RDT-ENTITY-0003".to_string()]
        );
    }

    /// The prefix must match: another prefix with the same number is not a
    /// candidate, and the number is compared as written (`01` is not `0001`).
    #[test]
    fn a_same_number_needs_the_same_prefix_and_the_exact_number() {
        let payload = one_entity_payload("RDT-DOC-0001", "Acme", 1);
        let segments = vec![segment("s1", "XYZ-NOUN-0001 and RDT-NOUN-01")];
        let report = analyse(&segments, &[], &payload).unwrap();
        let result = report
            .results
            .iter()
            .find(|result| result.placeholder == "RDT-DOC-0001")
            .unwrap();
        assert_eq!(result.status, PlaceholderStatus::Missing);
        assert!(result.candidate_matches.is_empty());
    }

    /// TRD 1.4 section 45.7: additional occurrences are reported as
    /// duplicated, not rejected.
    #[test]
    fn additional_occurrences_are_reported_as_duplicated() {
        let payload = one_entity_payload("RDT-PERSON-0001", "Jane", 1);
        let segments = vec![segment(
            "s1",
            "RDT-PERSON-0001 appears, and the AI repeated RDT-PERSON-0001 twice more: RDT-PERSON-0001",
        )];
        let report = analyse(&segments, &[], &payload).unwrap();
        assert_eq!(report.duplicated_occurrences, 1);
        assert_eq!(
            report.results[0].status,
            PlaceholderStatus::DuplicateOccurrence
        );
        assert_eq!(report.results[0].actual_occurrences, 3);
        assert_eq!(report.status, ReconciliationStatus::ReadyWithWarnings);
    }

    /// A missing placeholder whose recorded segment is gone AND whose
    /// document reports uninspectable content is a location problem
    /// (TRD 1.4 section 45.8).
    #[test]
    fn a_segment_replaced_by_uninspectable_content_is_an_unsupported_location() {
        let payload = one_entity_payload("RDT-PERSON-0001", "Jane", 1);
        let segments = vec![segment("s2", "the AI rewrote this page")];
        let unsupported = vec![UnsupportedContent::one("1 picture could not be inspected.")];
        let report = analyse(&segments, &unsupported, &payload).unwrap();
        assert_eq!(
            report.results[0].status,
            PlaceholderStatus::UnsupportedLocation
        );
        assert_eq!(report.unsupported_locations, 1);
        assert_eq!(report.status, ReconciliationStatus::RequiresUserReview);
    }

    /// The report never contains the original value: it has no field for
    /// one, and serialising it must not leak one either
    /// (TRD 1.4 section 45.9).
    #[test]
    fn the_report_carries_no_original_value() {
        let payload = one_entity_payload("RDT-PERSON-0001", "Jane Smith", 1);
        let segments = vec![segment("s1", "RDT-PERSON-0001")];
        let report = analyse(&segments, &[], &payload).unwrap();
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("Jane Smith"));
    }

    /// A payload without a mapping is refused (TRD 1.4 section 45.2).
    #[test]
    fn a_payload_without_a_mapping_is_refused() {
        let mut payload = one_entity_payload("RDT-PERSON-0001", "Jane", 1);
        payload.placeholder_mapping = None;
        let segments = vec![segment("s1", "x")];
        assert!(matches!(
            analyse(&segments, &[], &payload),
            Err(RedactifyError::InvalidRecoveryFile)
        ));
    }

    /// TRD 1.4 section 45.6: a longer identifier that merely starts with an
    /// expected one (an altered identifier with extra digits, say) is not an
    /// occurrence of the expected identifier. The boundary rule must agree
    /// with `placeholder::collision::identifier_tokens`, which treats a
    /// separator-continued run as one token.
    /// TRD 1.4 section 44.3: the application must warn or reject when the
    /// recovery package and the returned document cannot be associated with
    /// reasonable confidence. The strongest signal available to the
    /// reconciliation engine is the placeholder inventory: a returned
    /// document that contains NONE of the expected identifiers is not the
    /// document this package belongs to (or has had every placeholder
    /// removed by the external tool) - either way it is Blocked, not
    /// ReadyWithWarnings with a wall of Missing rows.
    /// the reconciliation report surfaces the job nonce so the
    /// user can compare it with the hand-off sheet. It is non-sensitive.
    #[test]
    fn wp2_reconciliation_report_carries_the_nonce() {
        let mut payload = one_entity_payload("RDT-PERSON-0001", "Jane", 1);
        payload.job_nonce = Some("nonce-abc".to_string());
        let segments = vec![segment("s1", "RDT-PERSON-0001")];
        let report = analyse(&segments, &[], &payload).unwrap();
        assert_eq!(report.job_nonce.as_deref(), Some("nonce-abc"));
    }

    #[test]
    fn a_document_sharing_no_placeholders_is_blocked() {
        let payload = payload(
            vec![
                entity("RDT-PERSON-0001", "Jane", 1),
                entity("RDT-ORG-0001", "Acme", 1),
            ],
            PlaceholderConfig::default(),
        );
        // A document with entirely different identifiers in the same shape.
        let segments = vec![segment("s1", "see RDT-OTHER-0777 for details")];
        let report = analyse(&segments, &[], &payload).unwrap();
        assert_eq!(report.status, ReconciliationStatus::Blocked);
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("cannot be associated")));
        // The per-placeholder results are still reported in full.
        assert_eq!(report.missing_placeholders, 2);
        assert_eq!(report.unknown_placeholders, 1);
    }

    /// One shared placeholder is enough evidence to proceed with warnings
    /// rather than blocking: an external tool may legitimately have rewritten
    /// part of the document.
    #[test]
    fn a_document_sharing_one_placeholder_is_not_blocked() {
        let payload = payload(
            vec![
                entity("RDT-PERSON-0001", "Jane", 1),
                entity("RDT-ORG-0001", "Acme", 1),
            ],
            PlaceholderConfig::default(),
        );
        let segments = vec![segment("s1", "RDT-PERSON-0001 signed; other text")];
        let report = analyse(&segments, &[], &payload).unwrap();
        assert_ne!(report.status, ReconciliationStatus::Blocked);
    }

    #[test]
    fn a_separator_continued_run_is_not_an_exact_occurrence() {
        assert_eq!(
            count_token("see RDT-PERSON-0001-9 now", "RDT-PERSON-0001", "-"),
            0
        );
        assert_eq!(
            count_token("see RDT-PERSON-0001 now", "RDT-PERSON-0001", "-"),
            1
        );
        // An embedded word continuation is not an occurrence either.
        assert_eq!(
            count_token("wordRDT-PERSON-0001 tail", "RDT-PERSON-0001", "-"),
            0
        );
    }

    #[test]
    fn edit_distance_is_bounded() {
        assert_eq!(edit_distance("RDT-ORG-001", "RDT-ORG-0001", 2), Some(1));
        assert_eq!(
            edit_distance("completely-different", "RDT-ORG-0001", 2),
            None
        );
    }

    #[test]
    fn osa_counts_an_adjacent_swap_as_one_edit() {
        assert_eq!(osa_distance("RDT-ORG-0010", "RDT-ORG-0001"), 1);
        assert_eq!(edit_distance("RDT-ORG-0010", "RDT-ORG-0001", 2), Some(2));
        assert_eq!(osa_distance("RDT-ORG-0001", "RDT-ORG-0001"), 0);
        assert_eq!(osa_distance("RDT-ORG-001", "RDT-ORG-0001"), 1);
        // Each substring is edited once: "ca" -> "abc" is 3, not 2.
        assert_eq!(osa_distance("ca", "abc"), 3);
        assert_eq!(osa_distance("", "abc"), 3);
    }

    #[test]
    fn a_swap_ranks_ahead_of_two_edits_without_changing_the_candidates() {
        // Both returned tokens are within edit distance 2 of the expected tag,
        // so both are candidates and the tag stays Ambiguous, as before. By
        // edit distance they tie (2 each) and text order would put 0011 first;
        // the swap is one OSA edit, so it is listed first.
        let payload = one_entity_payload("RDT-ORG-0089", "Acme", 1);
        let segments = vec![segment("s1", "first RDT-ORG-0098 then RDT-ORG-0011")];
        let report = analyse(&segments, &[], &payload).unwrap();
        let result = report
            .results
            .iter()
            .find(|result| result.placeholder == "RDT-ORG-0089")
            .unwrap();
        assert_eq!(result.status, PlaceholderStatus::Ambiguous);
        assert_eq!(result.candidate_matches.len(), 2);
        assert!(result.candidate_matches[0].contains("RDT-ORG-0098"));
    }
}

#[cfg(test)]
mod dev27_named_cases {
    //! TRD 1.4 section 63.3, cases 12, 13, 18 and 19 at the text level
    //! (DEV-27). Cases 11 and 14 run through the DOCX adapter in
    //! tests/reconciliation_cases.rs; 15 and 16 are refused by the
    //! format gate. Where the TRD names no outcome, the test
    //! pins the rule that a changed tag is never treated as an exact match.
    use super::tests::{one_entity_payload, segment};
    use super::*;

    const TAG: &str = "[RDT-PERSON-0001]";

    fn status_of(segments: &[ContentSegment]) -> PlaceholderStatus {
        let report = analyse(segments, &[], &one_entity_payload(TAG, "Ana", 1)).unwrap();
        report
            .results
            .iter()
            .find(|r| r.placeholder == TAG)
            .unwrap()
            .status
    }

    fn restorable(status: PlaceholderStatus) -> bool {
        matches!(
            status,
            PlaceholderStatus::ExactMatch | PlaceholderStatus::DuplicateOccurrence
        )
    }

    #[test]
    fn case_12_a_tag_split_across_paragraphs_is_not_an_exact_match() {
        let status = status_of(&[
            segment("p1", "Meet [RDT-PERSON-"),
            segment("p2", "0001] today"),
        ]);
        assert!(!restorable(status), "{status:?}");
    }

    #[test]
    fn case_13_a_tag_moved_to_another_section_is_still_an_exact_match() {
        let status = status_of(&[
            segment("intro", "Opening."),
            segment("annex", &format!("Signed {TAG}.")),
        ]);
        assert_eq!(status, PlaceholderStatus::ExactMatch);
    }

    #[test]
    fn case_18_punctuation_around_a_tag_is_fine_but_inside_it_is_a_change() {
        assert_eq!(
            status_of(&[segment("s1", &format!("({TAG}), then {TAG}."))]),
            PlaceholderStatus::DuplicateOccurrence
        );
        assert_eq!(
            status_of(&[segment("s1", &format!("Signed: {TAG}!"))]),
            PlaceholderStatus::ExactMatch
        );
        let status = status_of(&[segment("s1", "Signed [RDT-PERSON.0001].")]);
        assert!(!restorable(status), "{status:?}");
    }

    #[test]
    fn case_19_whitespace_around_a_tag_is_fine_but_inside_it_is_a_change() {
        assert_eq!(
            status_of(&[segment("s1", &format!("  {TAG}  \n"))]),
            PlaceholderStatus::ExactMatch
        );
        for changed in [
            "[RDT-PERSON- 0001]",
            "[RDT -PERSON-0001]",
            "[ RDT-PERSON-0001 ]",
        ] {
            let status = status_of(&[segment("s1", &format!("Signed {changed}."))]);
            assert!(!restorable(status), "{changed}: {status:?}");
        }
    }
}
