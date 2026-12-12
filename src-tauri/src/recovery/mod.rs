//! Recovery mapping and reconstruction (TRD sections 39, 42-43, 52; TRD 1.4
//! sections 44 and 47-48).
//!
//! The mapping records, for every redaction, the original value *and* the
//! location that identifies which occurrence it was. A replacement tag alone
//! cannot reconstruct a document, and repeated identical values must stay
//! distinguishable.
//!
//! Every new reversible job writes format 3, standard and rehydration-capable
//! alike (format 4 once its writer is enabled). Versions 1 and 2 are read only.
//!
//! Payload versions:
//!
//! * Version 2 — the earlier standard reversible workflow. Its entries pair an
//!   original value with the exact tag written in its place, and restoration
//!   requires the redacted document hash to match (TRD 1.4 section 44.1).
//! * Version 3 — the written format. A rehydration-capable job additionally
//!   carries the placeholder mapping (per distinct value, not per occurrence),
//!   and its restoration does NOT require the hash to match, because the returned
//!   document is expected to have changed (TRD 1.4 section 44.2).
//!   A version 2 container is never silently interpreted as rehydration-capable.

use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::crypto::{self, KdfParams};
use crate::engine::matcher::MatchSpan;
use crate::error::{RedactifyError, Result};
use crate::models::{DocumentLocation, MatchResult};
use crate::placeholder::{PlaceholderConfig, PlaceholderMapping};

pub mod marker;
pub mod parts;
pub use parts::{OriginalPart, PartsOutcome};

/// The earlier standard-workflow format, now read only.
///
/// Version 2 records the tag written in place of each original value, so
/// restoration knows what to search for. In version 1 the field was unused and
/// always empty, and restoration skipped such entries (TRD section 43.2).
pub const PAYLOAD_VERSION: u32 = 2;

/// Payload format version 3, which adds the rehydration fields
/// (TRD 1.4 section 48.2).
pub const REHYDRATION_PAYLOAD_VERSION: u32 = 3;

/// The one payload format this release writes, for every reversible job
/// (TRD 1.4 RFV-06). [`PAYLOAD_VERSION`] (2) and 1 are
/// read for compatibility, never written. Format 4 replaces this once its
/// writer is enabled after the independent review (RFV-07).
pub const WRITTEN_PAYLOAD_VERSION: u32 = if crypto::v4::writer_enabled() {
    crypto::v4::FORMAT_VERSION
} else {
    REHYDRATION_PAYLOAD_VERSION
};

/// Which recovery workflow a payload belongs to (TRD 1.4 section 38.2).
///
/// The mode travels inside the encrypted payload, so the frontend cannot
/// declare it: the backend validates it against the schema version before the
/// payload's contents are trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryMode {
    /// The standard reversible workflow (any payload version).
    #[default]
    Standard,
    /// The rehydration-capable reversible workflow; payload version 3 or 4.
    RehydrationCapable,
}

/// Which format adapter produced the redacted document
/// (TRD 1.4 section 48.2 `format_metadata`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatMetadata {
    pub adapter: String,
    #[serde(default = "default_adapter_version")]
    pub adapter_version: String,
}

fn default_adapter_version() -> String {
    "1.0".to_string()
}

/// One restorable redaction (TRD section 43).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryEntry {
    pub id: String,
    pub rule_id: String,
    pub location: DocumentLocation,
    pub original_value: String,

    /// The exact text written in place of `original_value`.
    ///
    /// Recorded so restoration knows what to search for. Empty only for a
    /// container written at version 1, where the value was unused, or for a
    /// replacement that wrote nothing.
    #[serde(default)]
    pub replacement: String,

    /// The label used, when the job ran in `Labelled` mode.
    ///
    /// Kept alongside `replacement` so a report can name the kind of value
    /// without parsing the tag back out of it.
    #[serde(default)]
    pub label: Option<String>,

    /// The segment this entry came from, such as a PDF page or a CSV row.
    ///
    /// Every segment is an independent document whose offsets start at zero, so
    /// `location` alone does not identify where a value was. Restoring a
    /// multi-segment document needs this to know which part to rewrite.
    ///
    /// Absent in a container written before this field existed; such an entry
    /// is applied by searching for its replacement text in whichever segment
    /// contains it.
    #[serde(default)]
    pub segment_id: Option<String>,
}

/// The encrypted payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryPayload {
    pub format_version: u32,
    pub document: DocumentIdentity,
    pub redactions: Vec<RecoveryEntry>,
    /// Which workflow this payload belongs to. Absent in a version 1 or 2
    /// payload written by an earlier build; such a payload deserialises as
    /// [`RecoveryMode::Standard`], which is the only mode those versions may
    /// carry (TRD 1.4 section 48.3).
    #[serde(default)]
    pub recovery_mode: RecoveryMode,
    /// A stable identifier for this recovery package
    /// (TRD 1.4 section 48.2). Set only for rehydration-capable jobs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_id: Option<String>,
    /// The placeholder configuration the redaction ran with, so the
    /// reconciliation engine can recognise the identifier shape without
    /// trusting the caller to supply one (TRD 1.4 section 48.2). Rehydration
    /// jobs only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder_configuration: Option<PlaceholderConfig>,
    /// The placeholder mapping (TRD 1.4 sections 41.3 and 48.2). Its presence
    /// is what distinguishes a rehydration-capable payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder_mapping: Option<PlaceholderMapping>,
    /// The adapter that produced the redacted document, as provenance
    /// evidence for the recovery association (TRD 1.4 section 44.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_metadata: Option<FormatMetadata>,
    /// WP2 / TRD 44.3: a random, non-sensitive job nonce recorded at redaction
    /// and surfaced in the reconciliation report, so the user can tie a
    /// returned document to this hand-off. Never derived from any value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_nonce: Option<String>,
    /// The residual-risk warnings the job raised (TRD 1.4 section 59.7),
    /// persisted so a later review sees what the engine flagged. Kept for
    /// every reversible job; the messages never quote a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residual_warnings: Option<Vec<String>>,
    /// Whether this package supports AI-assisted rehydration, and why not
    /// when it does not (TRD 1.4 sections 38.3 and 48.5.5). Format 4 only:
    /// a container migrated from format 1 or 2 records `supported = false`
    /// with the reason `legacy_container`, because it has no per-occurrence
    /// mapping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rehydration: Option<RehydrationSupport>,
    /// Original images and document-properties parts the job changed, kept
    /// so restore can put them back (TRD section 43.4). Absent in
    /// containers written before the field existed and for formats it does
    /// not apply to; an older reader ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_parts: Option<Vec<OriginalPart>>,
}

/// The `rehydration` record of a format 4 payload (TRD 1.4 section 48.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RehydrationSupport {
    pub supported: bool,
    /// Why rehydration is not supported, e.g. `legacy_container`; absent when
    /// it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Format 4 payload number (TRD 1.4 RFV-04). Read always; written only when
/// [`crypto::v4::writer_enabled`] (RFV-07).
pub const V4_PAYLOAD_VERSION: u32 = crypto::v4::FORMAT_VERSION;

/// Document identity and integrity hashes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentIdentity {
    /// A stable identifier for the document
    /// (TRD 1.4 section 48.2). Derived from the original document's hash, so
    /// it needs no separate store. Absent in containers written before the
    /// field existed.
    #[serde(default)]
    pub document_id: Option<String>,
    pub original_filename: String,
    pub original_format: String,
    /// SHA-256 of the **original** document.
    pub original_sha256: String,
    /// SHA-256 of the **redacted** document.
    ///
    /// For the rehydration-capable workflow this is provenance information only: the
    /// returned document is expected to have changed, and restoration must
    /// not treat it as an equality requirement (TRD 1.4 section 44.2).
    pub redacted_sha256: String,
}

/// The in-memory mapping built during redaction.
#[derive(Debug, Clone)]
pub struct RecoveryMapping {
    pub entries: Vec<RecoveryEntry>,
    pub identity: DocumentIdentity,
    /// Which workflow this mapping serves. Standard is the default; the
    /// rehydration-capable workflow sets the mode together with the placeholder
    /// mapping and configuration.
    pub recovery_mode: RecoveryMode,
    /// The placeholder mapping, present only for the rehydration-capable workflow.
    pub placeholder_mapping: Option<PlaceholderMapping>,
    /// The placeholder configuration in force, recorded so the payload can
    /// carry it (TRD 1.4 section 48.2).
    pub placeholder_config: Option<PlaceholderConfig>,
    /// The adapter that produced the redacted document.
    pub format_metadata: Option<FormatMetadata>,
    /// WP2 / TRD 44.3: the job nonce carried into the payload.
    pub job_nonce: Option<String>,
    /// The residual-risk warnings the job raised (TRD 1.4 section 59.7),
    /// carried into the payload.
    pub residual_warnings: Option<Vec<String>>,
    /// Original images and properties parts (TRD 43.4); see
    /// [`RecoveryMapping::record_original_parts`].
    pub original_parts: Vec<OriginalPart>,
}

impl RecoveryMapping {
    /// Build a mapping from the resolved spans.
    ///
    /// Entries are numbered in document order so the *n*-th occurrence of a
    /// replacement tag maps back to the *n*-th entry, even when the original
    /// values are identical.
    ///
    /// `per_segment` is the spans grouped by the segment that produced them,
    /// which is what lets an entry record where it came from. A flat list would
    /// lose that: every segment numbers its offsets from zero, so two entries
    /// from different pages are indistinguishable by location alone.
    pub fn from_segment_spans(
        per_segment: &[(String, Vec<MatchSpan>)],
        tags: &std::collections::HashMap<(String, usize, usize), String>,
        input: &Path,
        output: &Path,
    ) -> Self {
        let mut entries = Vec::new();
        for (segment_id, spans) in per_segment {
            for span in spans {
                entries.push(RecoveryEntry {
                    id: format!("redaction-{:03}", entries.len() + 1),
                    rule_id: span.rule_id.clone(),
                    location: DocumentLocation::TextOffset {
                        start: span.start,
                        end: span.end,
                    },
                    original_value: span.text.clone(),
                    // The exact text written in place of the original, so
                    // restoration knows what to search for. Empty for a job that
                    // wrote nothing, which restoration skips.
                    replacement: tags
                        .get(&(segment_id.clone(), span.start, span.end))
                        .cloned()
                        .unwrap_or_default(),
                    label: None,
                    segment_id: Some(segment_id.clone()),
                });
            }
        }

        let original_sha256 = hash_file(input).unwrap_or_default();
        let identity = DocumentIdentity {
            document_id: Some(document_id_for(&original_sha256)),
            original_filename: input
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_string(),
            original_format: input
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_string(),
            original_sha256: original_sha256.clone(),
            redacted_sha256: hash_file(output).unwrap_or_default(),
        };

        Self {
            entries,
            identity,
            recovery_mode: RecoveryMode::Standard,
            placeholder_mapping: None,
            placeholder_config: None,
            format_metadata: None,
            job_nonce: None,
            residual_warnings: None,
            original_parts: Vec::new(),
        }
    }

    /// Match results safe to send to the frontend (no original values).
    pub fn to_match_results(&self) -> Vec<MatchResult> {
        self.entries
            .iter()
            .map(|entry| MatchResult {
                match_id: entry.id.clone(),
                rule_id: entry.rule_id.clone(),
                location: entry.location.clone(),
                replacement: entry.replacement.clone(),
                confidence: None,
                preset_id: None,
                category: None,
                rule_version: None,
                confidence_band: None,
                confidence_kind: None,
            })
            .collect()
    }

    /// Serialise the mapping into the payload that gets encrypted.
    ///
    /// Every payload is written at [`WRITTEN_PAYLOAD_VERSION`]. A
    /// rehydration-capable mapping also carries the recovery identifier, the
    /// placeholder configuration and the placeholder mapping
    /// (TRD 1.4 section 48.2).
    pub fn to_payload(&self) -> RecoveryPayload {
        // Every reversible job writes format 3 (TRD 1.4 RFV-06):
        // a release writes exactly one format, the newest it enables.
        // A standard (fixed or blank) job is a format 3 payload in the
        // `standard` recovery mode, with no placeholder mapping; only a
        // rehydration-capable job adds the mapping. Formats 1 and 2 are still
        // read, never written.
        let mut payload = RecoveryPayload {
            format_version: WRITTEN_PAYLOAD_VERSION,
            recovery_mode: self.recovery_mode,
            recovery_id: None,
            placeholder_configuration: None,
            placeholder_mapping: None,
            format_metadata: self.format_metadata.clone(),
            job_nonce: self.job_nonce.clone(),
            residual_warnings: self.residual_warnings.clone(),
            rehydration: None,
            document: self.identity.clone(),
            redactions: self.entries.clone(),
            original_parts: (!self.original_parts.is_empty()).then(|| self.original_parts.clone()),
        };
        if self.recovery_mode == RecoveryMode::RehydrationCapable {
            payload.recovery_id = Some(recovery_id_for(&self.identity.original_sha256));
            payload.placeholder_configuration = self.placeholder_config.clone();
            payload.placeholder_mapping = self.placeholder_mapping.clone();
        }
        payload
    }

    /// Record the hash of the finished redacted document.
    ///
    /// The mapping is built before the adapter writes the output, because the
    /// entries have to be captured while the original offsets are still valid.
    /// The hash can only be taken afterwards: taken earlier it is the hash of a
    /// file that does not exist yet, which is the empty string, and every
    /// restore of a freshly produced document then failed the integrity check
    /// with `RECOVERY_HASH_MISMATCH`.
    pub fn record_redacted_hash(&mut self, output: &Path) {
        self.identity.redacted_sha256 = hash_file(output).unwrap_or_default();
    }

    /// Record the original bytes of every image and document-properties part
    /// the job changed or removed (TRD 43.4), once the output exists.
    pub fn record_original_parts(&mut self, input: &Path, output: &Path) -> Result<()> {
        self.original_parts = parts::changed_parts(input, output)?;
        // TRD 43.4: a match painted out of a scanned PDF page leaves no tag to
        // restore from, so the whole original travels in the encrypted payload.
        let painted = self.entries.iter().any(|entry| {
            entry
                .segment_id
                .as_deref()
                .is_some_and(|id| id.starts_with("ocrpage"))
        });
        if painted {
            self.original_parts
                .push(parts::whole_document(input, output)?);
        }
        Ok(())
    }
}

/// SHA-256 of a file, streamed so a large document does not need to fit in
/// memory.
pub fn hash_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    Ok(out)
}

/// Write an encrypted recovery container.
pub fn create_recovery_file(
    destination: &Path,
    mapping: &RecoveryMapping,
    password: &str,
) -> Result<()> {
    if password.is_empty() {
        return Err(RedactifyError::EncryptionError);
    }
    let mut payload = mapping.to_payload();
    check_counts(&payload)?;
    let container = if crypto::v4::writer_enabled() {
        // Format 4 only when the reviewed writer is enabled (RFV-07, TRD 48.5.1).
        payload.format_version = V4_PAYLOAD_VERSION;
        payload.rehydration = Some(rehydration_support_for(&payload));
        encrypt_payload_v4(&payload, password)?
    } else {
        // The serialised payload holds every original value in plaintext, so
        // its buffer is wiped when it goes out of scope (TRD 1.4 section 53).
        let json = zeroize::Zeroizing::new(
            serde_json::to_vec(&payload).map_err(|_| RedactifyError::EncryptionError)?,
        );
        crypto::encrypt(&json, password, KdfParams::default())?
    };
    // A container the reader would refuse must not be written (TRD 43.4: a
    // recorded whole document can be large).
    if container.len() as u64 > MAX_CONTAINER_BYTES {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(destination, container)?;
    Ok(())
}

/// The `rehydration` record a payload gets in format 4.
pub(crate) fn rehydration_support_for(payload: &RecoveryPayload) -> RehydrationSupport {
    if payload.format_version < REHYDRATION_PAYLOAD_VERSION && payload.placeholder_mapping.is_none()
    {
        return RehydrationSupport {
            supported: false,
            reason: Some("legacy_container".to_string()),
        };
    }
    match payload.recovery_mode {
        RecoveryMode::RehydrationCapable => RehydrationSupport {
            supported: true,
            reason: None,
        },
        // TRD 48.2 (DEV-19): a labelled job in a format not rated for
        // rehydration says so, rather than looking like a fixed or
        // blank job. A labelled job is one whose entries carry a label.
        RecoveryMode::Standard => {
            let labelled = payload.redactions.iter().any(|entry| entry.label.is_some());
            let rated =
                crate::formats::format_name_for_extension(&payload.document.original_format)
                    .map(|format| crate::restoration::ensure_rehydration_format(format).is_ok())
                    .unwrap_or(false);
            RehydrationSupport {
                supported: false,
                reason: Some(
                    if labelled && !rated {
                        "format_not_rated"
                    } else {
                        "standard_job"
                    }
                    .to_string(),
                ),
            }
        }
    }
}

/// Serialise and encrypt a payload as a format 4 container, with `a2id-1`
/// parameters calibrated upward from the floor (TRD 48.5.3).
fn encrypt_payload_v4(payload: &RecoveryPayload, password: &str) -> Result<Vec<u8>> {
    let json = zeroize::Zeroizing::new(
        // DEV-18 (TRD 48.5.3): canonical, so the bytes are deterministic.
        crypto::v4::canonical_json(payload)?,
    );
    let params = crypto::v4::calibrate(std::time::Duration::from_millis(500));
    crypto::v4::encrypt(&json, password, params)
}

/// Upgrade any readable recovery container to format 4 (TRD 1.4 section
/// 48.5.5): an explicit user action only.
///
/// Refused with [`RedactifyError::CommandNotPermitted`] while the format 4
/// writer is disabled (RFV-07). See [`upgrade_recovery_file_unchecked`] for
/// the procedure.
pub fn upgrade_recovery_file(source: &Path, destination: &Path, password: &str) -> Result<()> {
    if !crypto::v4::writer_enabled() {
        return Err(RedactifyError::CommandNotPermitted);
    }
    upgrade_recovery_file_unchecked(source, destination, password)
}

/// The migration procedure itself, without the writer gate (so it can be
/// tested in the default build).
///
/// It never upgrades in place and never overwrites: the destination must not
/// exist and must differ from the source. The source is authenticated and
/// validated first; the new container is written to a temporary file beside
/// the destination, read back and checked for semantic equivalence (same
/// document identity, same redactions, same mode and mapping), then published
/// with a rename. Any failure leaves the source untouched and removes the
/// temporary file.
pub fn upgrade_recovery_file_unchecked(
    source: &Path,
    destination: &Path,
    password: &str,
) -> Result<()> {
    if destination.exists() || destination == source {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let original = read_recovery_file(source, password)?;
    let mut upgraded = original.clone();
    upgraded.rehydration = Some(rehydration_support_for(&original));
    upgraded.format_version = V4_PAYLOAD_VERSION;
    // A legacy payload carries no recovery mode field; it is standard.
    if original.format_version < REHYDRATION_PAYLOAD_VERSION {
        upgraded.recovery_mode = RecoveryMode::Standard;
    }

    let container = encrypt_payload_v4(&upgraded, password)?;
    let temporary = destination.with_extension("rcpt.partial");
    if temporary.exists() {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let result = (|| -> Result<()> {
        std::fs::write(&temporary, &container)?;
        let check = read_recovery_file(&temporary, password)?;
        let same = check.format_version == V4_PAYLOAD_VERSION
            && serde_json::to_value(&check.document).ok()
                == serde_json::to_value(&original.document).ok()
            && serde_json::to_value(&check.redactions).ok()
                == serde_json::to_value(&original.redactions).ok()
            && check.recovery_mode == upgraded.recovery_mode
            && serde_json::to_value(&check.placeholder_mapping).ok()
                == serde_json::to_value(&original.placeholder_mapping).ok()
            && check.job_nonce == original.job_nonce;
        if !same {
            return Err(RedactifyError::InvalidRecoveryFile);
        }
        std::fs::rename(&temporary, destination)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// The largest recovery container the engine will read (TRD 1.4 section 76
/// constraint 15: malformed recovery data must not trigger unbounded resource
/// allocation). A container for even the largest supported document is a few
/// megabytes; 256 MiB leaves an order of magnitude of headroom.
pub const MAX_CONTAINER_BYTES: u64 = 256 * 1024 * 1024;

/// Read and authenticate a recovery container.
pub fn read_recovery_file(path: &Path, password: &str) -> Result<RecoveryPayload> {
    // A refusal before the read keeps a crafted giant file from pinning
    // memory; the size limit is independent of the document limits because
    // the container arrives from outside the job that produced it.
    let metadata = std::fs::metadata(path).map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    if metadata.len() > MAX_CONTAINER_BYTES {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let container = std::fs::read(path)?;
    // The envelope byte after the magic says which suite to use: RCS-0
    // (formats 1-3) or RCS-1 (format 4). Format 4 is always readable.
    let is_v4 = crypto::v4::is_v4(&container);
    let json = if is_v4 {
        crypto::v4::decrypt(&container, password)?
    } else {
        crypto::decrypt(&container, password)?
    };
    let payload: RecoveryPayload =
        serde_json::from_slice(&json).map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    check_counts(&payload)?;
    // A version 1 container restores as before (TRD sections 43.2 and 64):
    // its entries carry no `replacement`, and restoration skips entries with
    // no recorded tag. A version NEWER than this build understands must be
    // refused, not half-parsed.
    //
    // TRD 1.4 section 48.3: a standard container is never silently
    // interpreted as a rehydration-capable one, and the other way round. The mode is
    // validated against the schema version before the contents are trusted.
    // The payload number must match the envelope it arrived in: format 4
    // only in the RCS-1 envelope, formats 1-3 only in RCS-0 (RFV-01: no
    // reinterpretation across suites). Checked before any per-version rule.
    if (payload.format_version == V4_PAYLOAD_VERSION) != is_v4 {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    match payload.format_version {
        1 | 2 => {
            if payload.recovery_mode != RecoveryMode::Standard
                || payload.placeholder_mapping.is_some()
            {
                return Err(RedactifyError::InvalidRecoveryFile);
            }
        }
        // Format 3 carries either workflow (TRD 48.5.1). A standard payload must not
        // carry a mapping, so it can never be read as rehydration-capable; a
        // rehydration-capable one is validated in full.
        REHYDRATION_PAYLOAD_VERSION | V4_PAYLOAD_VERSION => match payload.recovery_mode {
            RecoveryMode::Standard => {
                if payload.placeholder_mapping.is_some()
                    || payload.placeholder_configuration.is_some()
                {
                    return Err(RedactifyError::InvalidRecoveryFile);
                }
            }
            RecoveryMode::RehydrationCapable => validate_rehydration_payload(&payload)?,
        },
        _ => return Err(RedactifyError::InvalidRecoveryFile),
    }
    Ok(payload)
}

/// A stable document identifier derived from the original document's hash
/// (TRD 1.4 section 48.2).
pub fn document_id_for(original_sha256: &str) -> String {
    format!(
        "document-{}",
        &original_sha256[..original_sha256.len().min(16)]
    )
}

/// A stable recovery-package identifier derived from the original document's
/// hash (TRD 1.4 section 48.2).
pub fn recovery_id_for(original_sha256: &str) -> String {
    format!(
        "recovery-{}",
        &original_sha256[..original_sha256.len().min(16)]
    )
}

/// Occurrences and redaction entries a payload may hold (TRD 1.4 section
/// 54.8; DEV-25). Ten per entity at the 100 000-entity cap.
pub const MAX_OCCURRENCES: usize = 1_000_000;
/// The most redaction entries a recovery payload may hold.
pub const MAX_REDACTION_ENTRIES: usize = 1_000_000;

/// Refuse a payload whose counts would drive unbounded work, on write and on
/// read, with RESOURCE_LIMIT_EXCEEDED.
pub fn check_counts(payload: &RecoveryPayload) -> Result<()> {
    if payload.redactions.len() > MAX_REDACTION_ENTRIES {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    let occurrences: usize = payload
        .placeholder_mapping
        .iter()
        .flat_map(|mapping| mapping.entities.iter())
        .map(|entity| entity.occurrences.len())
        .sum();
    if occurrences > MAX_OCCURRENCES {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    Ok(())
}

/// Validate a rehydration-capable payload's schema before its contents are
/// trusted (TRD 1.4 sections 44.2 and 48.4).
///
/// Checks the recovery mode, the mapping schema version, the association
/// between the mapping and the document identity, and the syntax and
/// uniqueness of every placeholder identifier. A mapping the engine cannot
/// interpret unambiguously is refused rather than half-restored.
pub fn validate_rehydration_payload(payload: &RecoveryPayload) -> Result<()> {
    if !matches!(
        payload.format_version,
        REHYDRATION_PAYLOAD_VERSION | V4_PAYLOAD_VERSION
    ) || payload.recovery_mode != RecoveryMode::RehydrationCapable
    {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let Some(mapping) = &payload.placeholder_mapping else {
        return Err(RedactifyError::InvalidRecoveryFile);
    };
    if mapping.mapping_version != crate::placeholder::MAPPING_VERSION {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    if payload.document.document_id.as_deref() != Some(mapping.document_id.as_str()) {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    // A configuration or identifier the engine cannot interpret makes the
    // whole payload unusable, so the payload is refused as an invalid
    // recovery file rather than passing a settings error upward
    // (TRD 1.4 section 48.4).
    if let Some(config) = &payload.placeholder_configuration {
        crate::placeholder::validation::validate_config(config)
            .map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    }
    let default_config = PlaceholderConfig::default();
    let config = payload
        .placeholder_configuration
        .as_ref()
        .unwrap_or(&default_config);
    // A bounded mapping keeps a crafted payload from driving unbounded work
    // in reconciliation and restoration (TRD 1.4 section 76 constraint 15).
    // One entity per matched value; even a document at the 512 MiB job limit
    // cannot plausibly need more distinct entities than this.
    const MAX_ENTITIES: usize = 100_000;
    if mapping.entities.len() > MAX_ENTITIES {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let mut seen = std::collections::HashSet::new();
    for entity in &mapping.entities {
        if !seen.insert(entity.placeholder.as_str()) {
            return Err(RedactifyError::InvalidRecoveryFile);
        }
        crate::placeholder::identifier::validate_identifier(&entity.placeholder, config)
            .map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    }
    Ok(())
}

/// Verify the redacted document matches the mapping.
///
/// TRD section 52: if the redacted document hash differs, recovery must stop.
pub fn validate_against_document(payload: &RecoveryPayload, redacted: &Path) -> Result<()> {
    let actual = hash_file(redacted)?;
    if actual != payload.document.redacted_sha256 {
        return Err(RedactifyError::RecoveryHashMismatch);
    }
    Ok(())
}

/// Restore the original values into `text`.
///
/// Each entry is matched to the *next* unconsumed occurrence of its recorded
/// replacement, in reverse document order so earlier offsets stay valid.
pub fn restore_text(text: &str, entries: &[RecoveryEntry]) -> Result<String> {
    let refs: Vec<&RecoveryEntry> = entries.iter().collect();
    restore_text_refs(text, &refs)
}

/// [`restore_text`] over borrowed entries, so a caller that selects a subset
/// of a payload's entries does not have to clone their original values (TRD
/// 1.4 section 53: avoid cloning sensitive strings).
pub fn restore_text_refs(text: &str, entries: &[&RecoveryEntry]) -> Result<String> {
    let mut result = text.to_string();
    let mut ordered: Vec<&RecoveryEntry> = entries.to_vec();
    ordered.sort_by_key(|entry| match entry.location {
        DocumentLocation::TextOffset { start, .. } => std::cmp::Reverse(start),
        _ => std::cmp::Reverse(0),
    });

    for entry in ordered {
        if entry.replacement.is_empty() {
            continue;
        }
        let Some(position) = result.rfind(&entry.replacement) else {
            return Err(RedactifyError::RecoveryHashMismatch);
        };
        result.replace_range(
            position..position + entry.replacement.len(),
            &entry.original_value,
        );
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MatchType;

    fn span(start: usize, end: usize, text: &str) -> MatchSpan {
        MatchSpan {
            start,
            end,
            rule_id: "r".to_string(),
            text: text.to_string(),
            priority: 0,
            match_type: MatchType::Literal,
            confidence: 1.0,
            location: crate::models::DocumentLocation::TextOffset { start, end },
        }
    }

    #[test]
    fn container_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "SSN: 123-45-6789").unwrap();
        std::fs::write(&output, "SSN: \u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}").unwrap();

        let mut mapping = RecoveryMapping::from_segment_spans(
            &[("s1".to_string(), vec![span(5, 16, "123-45-6789")])],
            &std::collections::HashMap::new(),
            &input,
            &output,
        );
        mapping.entries[0].replacement = "\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}".to_string();

        let container = dir.path().join("out.rcpt");
        create_recovery_file(&container, &mapping, "pw").unwrap();

        let payload = read_recovery_file(&container, "pw").unwrap();
        assert_eq!(payload.redactions.len(), 1);
        assert_eq!(payload.redactions[0].original_value, "123-45-6789");

        validate_against_document(&payload, &output).unwrap();
    }

    #[test]
    fn wrong_password_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "x").unwrap();
        std::fs::write(&output, "y").unwrap();

        let mapping = RecoveryMapping::from_segment_spans(
            &[],
            &std::collections::HashMap::new(),
            &input,
            &output,
        );
        let container = dir.path().join("out.rcpt");
        create_recovery_file(&container, &mapping, "right").unwrap();

        assert!(matches!(
            read_recovery_file(&container, "wrong"),
            Err(RedactifyError::AuthenticationFailed)
        ));
    }

    #[test]
    fn modified_document_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "x").unwrap();
        std::fs::write(&output, "y").unwrap();

        let mapping = RecoveryMapping::from_segment_spans(
            &[],
            &std::collections::HashMap::new(),
            &input,
            &output,
        );
        let payload = mapping.to_payload();

        std::fs::write(&output, "tampered").unwrap();
        assert!(matches!(
            validate_against_document(&payload, &output),
            Err(RedactifyError::RecoveryHashMismatch)
        ));
    }

    #[test]
    fn container_holds_no_plaintext() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "x").unwrap();
        std::fs::write(&output, "y").unwrap();

        let mapping = RecoveryMapping::from_segment_spans(
            &[("s1".to_string(), vec![span(0, 11, "123-45-6789")])],
            &std::collections::HashMap::new(),
            &input,
            &output,
        );
        let container = dir.path().join("out.rcpt");
        create_recovery_file(&container, &mapping, "StrongPassword123!").unwrap();

        let raw = std::fs::read(&container).unwrap();
        let as_text = String::from_utf8_lossy(&raw);
        assert!(!as_text.contains("123-45-6789"));
        assert!(!as_text.contains("StrongPassword123!"));
    }

    /// TRD 1.4 RFV-06: a release writes exactly one
    /// format. A standard (fixed or blank) job writes format 3 in the
    /// `standard` mode, with no placeholder mapping, and reads back as such.
    #[test]
    fn a_standard_job_writes_format_three_without_a_mapping() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "x").unwrap();
        std::fs::write(&output, "y").unwrap();
        let mapping = RecoveryMapping::from_segment_spans(
            &[],
            &std::collections::HashMap::new(),
            &input,
            &output,
        );
        assert_eq!(mapping.recovery_mode, RecoveryMode::Standard);
        assert_eq!(mapping.to_payload().format_version, WRITTEN_PAYLOAD_VERSION);

        let container = dir.path().join("out.rcpt");
        create_recovery_file(&container, &mapping, "pw").unwrap();
        let read = read_recovery_file(&container, "pw").unwrap();
        assert_eq!(read.format_version, WRITTEN_PAYLOAD_VERSION);
        assert_eq!(read.recovery_mode, RecoveryMode::Standard);
        assert!(read.placeholder_mapping.is_none());
    }

    /// A format 3 payload in the `standard` mode that nevertheless carries a
    /// placeholder mapping is refused: it must never be read as
    /// rehydration-capable by accident (TRD 1.4 section 48.3).
    #[test]
    fn a_standard_format_three_payload_carrying_a_mapping_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "x").unwrap();
        std::fs::write(&output, "y").unwrap();
        let mapping = RecoveryMapping::from_segment_spans(
            &[],
            &std::collections::HashMap::new(),
            &input,
            &output,
        );
        let mut payload = mapping.to_payload();
        payload.placeholder_mapping = Some(PlaceholderMapping {
            mapping_id: "m".to_string(),
            document_id: "d".to_string(),
            entities: Vec::new(),
            mapping_version: crate::placeholder::MAPPING_VERSION,
        });
        let json = serde_json::to_vec(&payload).unwrap();
        let container = dir.path().join("forged.rcpt");
        std::fs::write(
            &container,
            crate::crypto::encrypt(&json, "pw", KdfParams::default()).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            read_recovery_file(&container, "pw"),
            Err(RedactifyError::InvalidRecoveryFile)
        ));
    }

    #[test]
    fn a_version_two_entry_records_the_tag_and_label() {
        let entry = RecoveryEntry {
            id: "redaction-001".to_string(),
            rule_id: "rule-1".to_string(),
            location: DocumentLocation::TextOffset { start: 0, end: 11 },
            original_value: "123-45-6789".to_string(),
            replacement: "[REDACTED-SSN-0001]".to_string(),
            label: Some("SSN".to_string()),
            segment_id: Some("page-1".to_string()),
        };

        let json = serde_json::to_string(&entry).unwrap();
        let back: RecoveryEntry = serde_json::from_str(&json).unwrap();

        assert_eq!(back.replacement, "[REDACTED-SSN-0001]");
        assert_eq!(back.label.as_deref(), Some("SSN"));
    }

    #[test]
    fn a_version_one_entry_deserialises() {
        // A container written before labels existed has no `replacement` or
        // `label`. It must still load, and restoration must skip it rather
        // than fail.
        let json = r#"{
            "id": "redaction-001",
            "rule_id": "rule-1",
            "location": {"kind": "text_offset", "start": 0, "end": 11},
            "original_value": "123-45-6789",
            "replacement": ""
        }"#;

        let entry: RecoveryEntry = serde_json::from_str(json).expect("must deserialise");
        assert_eq!(entry.replacement, "");
        assert_eq!(entry.label, None);
    }

    /// Build an entry whose tag sits at `start` in the redacted text.
    fn entry_at(start: usize, original: &str, tag: &str) -> RecoveryEntry {
        RecoveryEntry {
            id: format!("r-{start}"),
            rule_id: "rule-1".to_string(),
            location: DocumentLocation::TextOffset {
                start,
                end: start + tag.len(),
            },
            original_value: original.to_string(),
            replacement: tag.to_string(),
            label: None,
            segment_id: None,
        }
    }

    /// The case that makes shared tags safe: two occurrences of one value share
    /// a tag, so two entries share a `replacement`. The reverse walk must put
    /// each back where it came from.
    #[test]
    fn a_shared_tag_restores_to_its_own_position() {
        let text = "A: [S-0001]   B: [S-0002]   C: [S-0001]";

        let entries = vec![
            entry_at(3, "X", "[S-0001]"),
            entry_at(17, "Y", "[S-0002]"),
            entry_at(31, "X", "[S-0001]"),
        ];

        let restored = restore_text(text, &entries).unwrap();
        assert_eq!(restored, "A: X   B: Y   C: X");
    }

    #[test]
    fn a_labelled_document_restores_byte_for_byte() {
        // Three occurrences, two of them the same value.
        let original = "A 123-45-6789 B 987-65-4321 C 123-45-6789";
        let redacted = "A [REDACTED-SSN-0001] B [REDACTED-SSN-0002] C [REDACTED-SSN-0001]";

        let entries = vec![
            entry_at(2, "123-45-6789", "[REDACTED-SSN-0001]"),
            entry_at(25, "987-65-4321", "[REDACTED-SSN-0002]"),
            entry_at(48, "123-45-6789", "[REDACTED-SSN-0001]"),
        ];

        assert_eq!(restore_text(redacted, &entries).unwrap(), original);
    }

    /// An entry with no recorded tag is skipped, so a version 1 container
    /// restores as it did before rather than failing.
    #[test]
    fn an_entry_without_a_tag_is_skipped() {
        let entries = vec![RecoveryEntry {
            id: "r-1".to_string(),
            rule_id: "rule-1".to_string(),
            location: DocumentLocation::TextOffset { start: 0, end: 11 },
            original_value: "123-45-6789".to_string(),
            replacement: String::new(),
            label: None,
            segment_id: None,
        }];

        assert_eq!(restore_text("unchanged", &entries).unwrap(), "unchanged");
    }

    /// A version 1 container still opens (TRD sections 43.2 and 64). Its
    /// entries carry no usable tag, so restoration is a no-op -- but refusing
    /// the container outright would strand every recovery file written before
    /// version 2 existed.
    #[test]
    fn a_version_one_container_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let payload = RecoveryPayload {
            format_version: 1,
            document: DocumentIdentity {
                document_id: None,
                original_filename: "in.txt".to_string(),
                original_format: "txt".to_string(),
                original_sha256: "0".repeat(64),
                redacted_sha256: "0".repeat(64),
            },
            original_parts: None,
            redactions: vec![RecoveryEntry {
                id: "redaction-001".to_string(),
                rule_id: "rule-1".to_string(),
                location: DocumentLocation::TextOffset { start: 0, end: 11 },
                original_value: "123-45-6789".to_string(),
                replacement: String::new(),
                label: None,
                segment_id: None,
            }],
            job_nonce: None,
            recovery_mode: RecoveryMode::Standard,
            recovery_id: None,
            placeholder_configuration: None,
            placeholder_mapping: None,
            format_metadata: None,
            residual_warnings: None,
            rehydration: None,
        };
        let json = serde_json::to_vec(&payload).unwrap();
        let container = dir.path().join("v1.rcpt");
        let encrypted = crate::crypto::encrypt(&json, "pw", KdfParams::default()).unwrap();
        std::fs::write(&container, encrypted).unwrap();

        let opened = read_recovery_file(&container, "pw").unwrap();
        assert_eq!(opened.format_version, 1);
        assert_eq!(opened.redactions.len(), 1);

        // A version from a FUTURE build must be refused: half-parsing an
        // unknown format is worse than failing loudly.
        // Any number above the newest this build reads (format 3 today).
        let future = RecoveryPayload {
            format_version: V4_PAYLOAD_VERSION + 1,
            ..payload.clone()
        };
        let json = serde_json::to_vec(&future).unwrap();
        let encrypted = crate::crypto::encrypt(&json, "pw", KdfParams::default()).unwrap();
        std::fs::write(&container, encrypted).unwrap();
        assert!(matches!(
            read_recovery_file(&container, "pw"),
            Err(RedactifyError::InvalidRecoveryFile)
        ));
    }

    /// A version 3 payload round-trips with its placeholder mapping, and the
    /// mode and identifiers survive the container (TRD 1.4 section 48.2).
    /// A rehydration-capable mapping used by the format 4 tests.
    fn rehydration_mapping() -> RecoveryMapping {
        RecoveryMapping {
            entries: Vec::new(),
            identity: DocumentIdentity {
                document_id: Some("document-abc".to_string()),
                original_filename: "in.txt".to_string(),
                original_format: "txt".to_string(),
                original_sha256: "a".repeat(64),
                redacted_sha256: "b".repeat(64),
            },
            recovery_mode: RecoveryMode::RehydrationCapable,
            original_parts: Vec::new(),
            placeholder_mapping: Some(crate::placeholder::PlaceholderMapping {
                mapping_id: "mapping-1".to_string(),
                document_id: "document-abc".to_string(),
                entities: vec![crate::placeholder::PlaceholderEntity {
                    entity_id: "entity-001".to_string(),
                    placeholder: "[RDT-PERSON-0001]".to_string(),
                    category: "PERSON".to_string(),
                    original_value: "Jane Smith".to_string(),
                    occurrences: Vec::new(),
                }],
                mapping_version: crate::placeholder::MAPPING_VERSION,
            }),
            placeholder_config: Some(crate::placeholder::PlaceholderConfig::default()),
            format_metadata: None,
            job_nonce: Some("nonce-test".to_string()),
            residual_warnings: None,
        }
    }

    /// TRD 1.4 section 48.5.5: migrating a format 3 container to
    /// format 4 writes a NEW file, keeps the mapping, the mode and the job
    /// nonce, records rehydration as supported, and leaves the original
    /// readable and unchanged.
    #[test]
    fn a_format_three_container_upgrades_to_format_four_beside_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let v3 = dir.path().join("ai.rcpt");
        create_recovery_file(&v3, &rehydration_mapping(), "pw").unwrap();
        let before = std::fs::read(&v3).unwrap();

        let v4 = dir.path().join("ai.v4.rcpt");
        upgrade_recovery_file_unchecked(&v3, &v4, "pw").unwrap();

        assert_eq!(
            std::fs::read(&v3).unwrap(),
            before,
            "the original is untouched"
        );
        assert!(crate::crypto::v4::is_v4(&std::fs::read(&v4).unwrap()));
        let read = read_recovery_file(&v4, "pw").unwrap();
        assert_eq!(read.format_version, V4_PAYLOAD_VERSION);
        assert_eq!(read.recovery_mode, RecoveryMode::RehydrationCapable);
        assert_eq!(read.job_nonce.as_deref(), Some("nonce-test"));
        assert_eq!(
            read.placeholder_mapping.unwrap().entities[0].placeholder,
            "[RDT-PERSON-0001]"
        );
        assert_eq!(
            read.rehydration,
            Some(RehydrationSupport {
                supported: true,
                reason: None
            })
        );
        assert!(!dir.path().join("ai.v4.rcpt.partial").exists());
    }

    /// Section 48.5.5: a migrated format 1 or 2 container records
    /// `rehydration.supported = false` with the reason `legacy_container`.
    #[test]
    fn a_legacy_container_upgrades_with_rehydration_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&input, "x").unwrap();
        std::fs::write(&output, "y").unwrap();
        let mut payload = RecoveryMapping::from_segment_spans(
            &[],
            &std::collections::HashMap::new(),
            &input,
            &output,
        )
        .to_payload();
        payload.format_version = PAYLOAD_VERSION; // a format 2 payload
        let json = serde_json::to_vec(&payload).unwrap();
        let v2 = dir.path().join("old.rcpt");
        std::fs::write(
            &v2,
            crate::crypto::encrypt(&json, "pw", KdfParams::default()).unwrap(),
        )
        .unwrap();

        let v4 = dir.path().join("old.v4.rcpt");
        upgrade_recovery_file_unchecked(&v2, &v4, "pw").unwrap();
        let read = read_recovery_file(&v4, "pw").unwrap();
        assert_eq!(read.recovery_mode, RecoveryMode::Standard);
        assert_eq!(
            read.rehydration,
            Some(RehydrationSupport {
                supported: false,
                reason: Some("legacy_container".to_string())
            })
        );
    }

    /// A migration never overwrites: an existing destination, or the source
    /// itself, is refused and nothing is written.
    #[test]
    fn an_upgrade_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let v3 = dir.path().join("ai.rcpt");
        create_recovery_file(&v3, &rehydration_mapping(), "pw").unwrap();
        let taken = dir.path().join("taken.rcpt");
        std::fs::write(&taken, b"keep me").unwrap();
        assert!(upgrade_recovery_file_unchecked(&v3, &taken, "pw").is_err());
        assert_eq!(std::fs::read(&taken).unwrap(), b"keep me");
        assert!(upgrade_recovery_file_unchecked(&v3, &v3, "pw").is_err());
    }

    /// RFV-07 (TRD 48.5.1): with the format 4 writer disabled -- the default build
    /// -- the user-facing upgrade is refused and nothing is written.
    #[test]
    fn the_upgrade_is_refused_while_the_writer_is_disabled() {
        if crate::crypto::v4::writer_enabled() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let v3 = dir.path().join("ai.rcpt");
        create_recovery_file(&v3, &rehydration_mapping(), "pw").unwrap();
        let v4 = dir.path().join("ai.v4.rcpt");
        assert!(matches!(
            upgrade_recovery_file(&v3, &v4, "pw"),
            Err(RedactifyError::CommandNotPermitted)
        ));
        assert!(!v4.exists());
        // And a job in the default build writes format 3, never 4.
        let read = read_recovery_file(&v3, "pw").unwrap();
        assert_eq!(read.format_version, REHYDRATION_PAYLOAD_VERSION);
    }

    /// RFV-01: a payload number must match its envelope. A format 4 payload
    /// inside the older RCS-0 envelope is refused, never reinterpreted.
    #[test]
    fn a_format_four_payload_in_the_old_envelope_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut payload = rehydration_mapping().to_payload();
        payload.format_version = V4_PAYLOAD_VERSION;
        let json = serde_json::to_vec(&payload).unwrap();
        let forged = dir.path().join("forged.rcpt");
        std::fs::write(
            &forged,
            crate::crypto::encrypt(&json, "pw", KdfParams::default()).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            read_recovery_file(&forged, "pw"),
            Err(RedactifyError::InvalidRecoveryFile)
        ));
    }

    #[test]
    fn a_version_three_payload_round_trips_with_its_mapping() {
        let mapping = RecoveryMapping {
            entries: Vec::new(),
            identity: DocumentIdentity {
                document_id: Some("document-abc".to_string()),
                original_filename: "in.txt".to_string(),
                original_format: "txt".to_string(),
                original_sha256: "a".repeat(64),
                redacted_sha256: "b".repeat(64),
            },
            recovery_mode: RecoveryMode::RehydrationCapable,
            original_parts: Vec::new(),
            placeholder_mapping: Some(crate::placeholder::PlaceholderMapping {
                mapping_id: "mapping-1".to_string(),
                document_id: "document-abc".to_string(),
                entities: vec![crate::placeholder::PlaceholderEntity {
                    entity_id: "entity-001".to_string(),
                    placeholder: "RDT-PERSON-0001".to_string(),
                    category: "PERSON".to_string(),
                    original_value: "Jane Smith".to_string(),
                    occurrences: Vec::new(),
                }],
                mapping_version: crate::placeholder::MAPPING_VERSION,
            }),
            placeholder_config: Some(crate::placeholder::PlaceholderConfig::default()),
            format_metadata: Some(FormatMetadata {
                adapter: "txt".to_string(),
                adapter_version: "1.0".to_string(),
            }),
            job_nonce: Some("nonce-test".to_string()),
            residual_warnings: None,
        };

        let payload = mapping.to_payload();
        assert_eq!(payload.format_version, WRITTEN_PAYLOAD_VERSION);
        assert_eq!(payload.recovery_mode, RecoveryMode::RehydrationCapable);
        assert!(payload.recovery_id.is_some());

        let dir = tempfile::tempdir().unwrap();
        let container = dir.path().join("ai.rcpt");
        create_recovery_file(&container, &mapping, "pw").unwrap();
        let read = read_recovery_file(&container, "pw").unwrap();
        assert_eq!(read.recovery_mode, RecoveryMode::RehydrationCapable);
        assert_eq!(
            read.placeholder_mapping.unwrap().entities[0].placeholder,
            "RDT-PERSON-0001"
        );
    }

    /// TRD 1.4 section 48.3: a standard container is never silently
    /// interpreted as an rehydration-capable one. A version 2 payload claiming the
    /// rehydration-capable mode is refused.
    #[test]
    fn a_version_two_payload_claiming_ai_assisted_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let payload = RecoveryPayload {
            format_version: PAYLOAD_VERSION,
            recovery_mode: RecoveryMode::RehydrationCapable,
            recovery_id: None,
            placeholder_configuration: None,
            placeholder_mapping: None,
            format_metadata: None,
            document: DocumentIdentity {
                document_id: None,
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
        };
        write_and_reject(&dir, &payload);
    }

    /// A version 2 payload carrying a placeholder mapping is refused for the
    /// same reason: the mode and the schema must agree.
    #[test]
    fn a_version_two_payload_carrying_a_mapping_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let payload = RecoveryPayload {
            format_version: PAYLOAD_VERSION,
            recovery_mode: RecoveryMode::Standard,
            recovery_id: None,
            placeholder_configuration: None,
            placeholder_mapping: Some(crate::placeholder::PlaceholderMapping {
                mapping_id: "m".to_string(),
                document_id: "d".to_string(),
                entities: Vec::new(),
                mapping_version: crate::placeholder::MAPPING_VERSION,
            }),
            format_metadata: None,
            document: DocumentIdentity {
                document_id: None,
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
        };
        write_and_reject(&dir, &payload);
    }

    /// A version 3 payload without a placeholder mapping is not a valid
    /// rehydration-capable container (TRD 1.4 section 48.4).
    #[test]
    fn a_version_three_payload_without_a_mapping_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let payload = RecoveryPayload {
            format_version: REHYDRATION_PAYLOAD_VERSION,
            recovery_mode: RecoveryMode::RehydrationCapable,
            recovery_id: Some("recovery-1".to_string()),
            placeholder_configuration: None,
            placeholder_mapping: None,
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
        };
        write_and_reject(&dir, &payload);
    }

    /// The mapping must be tied to the payload's document identity
    /// (TRD 1.4 section 48.4).
    #[test]
    fn a_mapping_tied_to_another_document_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let payload = RecoveryPayload {
            format_version: REHYDRATION_PAYLOAD_VERSION,
            recovery_mode: RecoveryMode::RehydrationCapable,
            recovery_id: Some("recovery-1".to_string()),
            placeholder_configuration: None,
            placeholder_mapping: Some(crate::placeholder::PlaceholderMapping {
                mapping_id: "m".to_string(),
                document_id: "document-OTHER".to_string(),
                entities: Vec::new(),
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
        };
        write_and_reject(&dir, &payload);
    }

    /// A malformed identifier inside the mapping makes the whole payload
    /// unusable: restoration would be ambiguous (TRD 1.4 section 48.4).
    #[test]
    fn a_mapping_with_a_malformed_identifier_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let payload = RecoveryPayload {
            format_version: REHYDRATION_PAYLOAD_VERSION,
            recovery_mode: RecoveryMode::RehydrationCapable,
            recovery_id: Some("recovery-1".to_string()),
            placeholder_configuration: Some(crate::placeholder::PlaceholderConfig::default()),
            placeholder_mapping: Some(crate::placeholder::PlaceholderMapping {
                mapping_id: "m".to_string(),
                document_id: "document-1".to_string(),
                entities: vec![crate::placeholder::PlaceholderEntity {
                    entity_id: "entity-001".to_string(),
                    placeholder: "not-an-identifier".to_string(),
                    category: "ENTITY".to_string(),
                    original_value: "Jane Smith".to_string(),
                    occurrences: Vec::new(),
                }],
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
        };
        write_and_reject(&dir, &payload);
    }

    /// WP2 / TRD 44.3: a job nonce recorded in the payload survives the
    /// encrypted container round trip. The nonce is random, never derived
    /// from any value, and is the non-sensitive hand-off identity.
    #[test]
    fn wp2_job_nonce_round_trips_through_the_container() {
        let mapping = RecoveryMapping {
            entries: Vec::new(),
            identity: DocumentIdentity {
                document_id: Some("document-abc".to_string()),
                original_filename: "in.txt".to_string(),
                original_format: "txt".to_string(),
                original_sha256: "a".repeat(64),
                redacted_sha256: "b".repeat(64),
            },
            recovery_mode: RecoveryMode::RehydrationCapable,
            original_parts: Vec::new(),
            placeholder_mapping: Some(crate::placeholder::PlaceholderMapping {
                mapping_id: "mapping-1".to_string(),
                document_id: "document-abc".to_string(),
                entities: Vec::new(),
                mapping_version: crate::placeholder::MAPPING_VERSION,
            }),
            placeholder_config: Some(crate::placeholder::PlaceholderConfig::default()),
            format_metadata: None,
            job_nonce: Some("nonce-1234567890abcdef".to_string()),
            residual_warnings: None,
        };
        assert_eq!(
            mapping.to_payload().job_nonce.as_deref(),
            Some("nonce-1234567890abcdef")
        );

        let dir = tempfile::tempdir().unwrap();
        let container = dir.path().join("n.rcpt");
        create_recovery_file(&container, &mapping, "pw").unwrap();
        let read = read_recovery_file(&container, "pw").unwrap();
        assert_eq!(read.job_nonce.as_deref(), Some("nonce-1234567890abcdef"));
    }

    fn write_and_reject(dir: &tempfile::TempDir, payload: &RecoveryPayload) {
        let json = serde_json::to_vec(payload).unwrap();
        let container = dir.path().join("bad.rcpt");
        let encrypted = crate::crypto::encrypt(&json, "pw", KdfParams::default()).unwrap();
        std::fs::write(&container, encrypted).unwrap();
        assert!(matches!(
            read_recovery_file(&container, "pw"),
            Err(RedactifyError::InvalidRecoveryFile)
        ));
    }
}

/// TRD 53 (DEV-3): wipe the original value when this is dropped. The
/// allocator may still hold an earlier copy, so this narrows retention; it
/// does not promise erasure (53).
impl Drop for RecoveryEntry {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.original_value.zeroize();
    }
}

/// Where a job writes its own container: `<output>.<ext>.rcpt` beside the
/// redacted output (`report.docx` -> `report.docx.rcpt`).
pub fn job_container_path(output: &Path) -> std::path::PathBuf {
    output.with_extension(format!(
        "{}.rcpt",
        output
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
    ))
}

#[cfg(test)]
mod dev25_counts {
    //! TRD 1.4 section 54.8 (DEV-25).
    use super::*;

    fn bare_payload() -> RecoveryPayload {
        serde_json::from_value(serde_json::json!({
            "format_version": 3,
            "document": {
                "original_filename": "a.txt", "original_format": "txt",
                "original_sha256": "", "redacted_sha256": ""
            },
            "redactions": [],
            "recovery_mode": "standard"
        }))
        .expect("a minimal payload")
    }

    #[test]
    fn a_payload_within_the_caps_passes() {
        assert!(check_counts(&bare_payload()).is_ok());
    }

    #[test]
    fn too_many_redaction_entries_are_refused() {
        let mut payload = bare_payload();
        let entry: RecoveryEntry = serde_json::from_value(serde_json::json!({
            "id": "e", "rule_id": "r",
            "location": {"kind": "text_offset", "start": 0, "end": 1},
            "original_value": "x"
        }))
        .expect("an entry");
        payload.redactions = vec![entry; MAX_REDACTION_ENTRIES + 1];
        assert!(matches!(
            check_counts(&payload),
            Err(RedactifyError::ResourceLimitExceeded)
        ));
    }
}
