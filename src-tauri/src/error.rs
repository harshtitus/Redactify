//! Structured error types (TRD section 56).
//!
//! Every variant carries a stable machine-readable code so the frontend can
//! branch on it, and a message that is safe to display. No variant ever
//! contains a matched value, a password or a key (PRD SEC-024).

use serde::Serialize;
use thiserror::Error;

/// Result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, RedactifyError>;

/// Every error the backend can return.
#[derive(Debug, Error)]
pub enum RedactifyError {
    #[error("The file type is not supported.")]
    UnsupportedFileType,

    #[error("The document is not valid for its declared format.")]
    InvalidDocument,

    #[error("The document is corrupted or truncated.")]
    CorruptedDocument,

    #[error("The redaction rule is not valid: {0}")]
    InvalidRule(String),

    /// A settings value is unusable.
    ///
    /// Distinct from [`RedactifyError::InvalidRule`] because the two are
    /// rejected in different places: a rule is refused by the rule editor,
    /// while a settings value (a tag prefix, a replacement tag) is refused
    /// when the setting or the job request is validated. TRD section 12.1
    /// names this variant for a bad tag prefix.
    #[error("The setting is not valid: {0}")]
    InvalidSettings(String),

    /// A save destination names no file type.
    ///
    /// The extension is what identifies the saved file — to the user, to other
    /// applications, and to the format detector when the file is opened again.
    /// The interface refuses a name without one (see `services/savePath.ts`);
    /// this is the same rule at the point the bytes are actually written,
    /// because the command layer must not depend on the frontend having applied
    /// it (TRD section 9).
    #[error("The destination has no file type. Add one, for example \"report.pdf\".")]
    MissingFileType,

    /// The requested replacement mode cannot be used for this job.
    ///
    /// No format refuses a mode today: a reversible job accepts `Blank`,
    /// `Fixed` or `Labelled` for every format it supports (TRD sections 35.3
    /// and 36). The variant is kept because the interface defines the error
    /// code, and a format that cannot put a variable-length tag back must
    /// refuse the combination rather than produce a document that silently
    /// cannot be restored.
    #[error("{0} cannot be used for this document.")]
    UnsupportedReplacementMode(String),

    #[error("Invalid regex: {0}")]
    RegexError(String),

    #[error("Encryption failed.")]
    EncryptionError,

    /// A reversible job was started without a password.
    ///
    /// Distinct from [`RedactifyError::EncryptionError`] because the two need
    /// different responses: this one is a missing input the user can supply,
    /// while an encryption failure is a fault with no user action. Reporting
    /// the first as the second produced the unhelpful "Encryption failed."
    /// with nothing to act on.
    #[error(
        "A recovery password is required for reversible redaction. Enter one in the Recovery & Password section, then try again."
    )]
    PasswordRequired,

    #[error("Authentication failed. The password is incorrect, or the file has been modified.")]
    AuthenticationFailed,

    #[error("The recovery file is not valid.")]
    InvalidRecoveryFile,

    #[error("Recovery stopped: document hash mismatch. The selected document is not the one this recovery file was created for, or it has been modified since redaction.")]
    RecoveryHashMismatch,

    /// The operation needs an AI-assisted recovery container, but the
    /// container supplied is a standard one (TRD 1.3 section 48.3: a
    /// standard container is never silently interpreted as an AI-assisted
    /// one).
    #[error("The recovery file is not an AI-assisted recovery container.")]
    RecoveryModeMismatch,

    /// The document supplied for reconciliation or restoration is not in the
    /// format the recovery package was written for (TRD 1.3 section 44.2).
    #[error("The document's format does not match this recovery file.")]
    RecoveryFormatMismatch,

    /// A restoration request is not valid (TRD 1.3 section 46.4): a decision
    /// names an unknown placeholder, repeats one, invents a candidate, or
    /// confirms an ambiguous association.
    #[error("The restoration request is not valid: {0}")]
    InvalidRestorationRequest(String),

    /// WP2 / D-E A: rehydration is limited to the first-release formats
    /// (DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX, XLSX; D-116, D-128); every other format fails closed.
    #[error("Rehydration is not supported for this format yet. Supported formats: DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX, XLSX.")]
    RehydrationFormatNotSupported,

    #[error("A filesystem operation failed.")]
    IoError,

    #[error("OCR failed.")]
    OcrError,

    #[error("Verification failed: {0}")]
    VerificationFailed(String),

    #[error("The operation was cancelled.")]
    Cancelled,

    #[error("The requested resource is larger than the configured limit.")]
    ResourceLimitExceeded,

    #[error("Access denied: the path is outside the authorised directory.")]
    PathNotPermitted,

    #[error("The requested command is not permitted.")]
    CommandNotPermitted,
}

impl RedactifyError {
    /// Stable, machine-readable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedFileType => "UNSUPPORTED_FILE_TYPE",
            Self::InvalidDocument => "INVALID_DOCUMENT",
            Self::CorruptedDocument => "CORRUPTED_DOCUMENT",
            Self::InvalidRule(_) => "INVALID_RULE",
            Self::InvalidSettings(_) => "INVALID_SETTINGS",
            Self::MissingFileType => "MISSING_FILE_TYPE",
            Self::UnsupportedReplacementMode(_) => "UNSUPPORTED_REPLACEMENT_MODE",
            Self::RegexError(_) => "REGEX_ERROR",
            Self::EncryptionError => "ENCRYPTION_ERROR",
            Self::PasswordRequired => "PASSWORD_REQUIRED",
            Self::AuthenticationFailed => "AUTHENTICATION_FAILED",
            Self::InvalidRecoveryFile => "INVALID_RECOVERY_FILE",
            Self::RecoveryHashMismatch => "RECOVERY_HASH_MISMATCH",
            Self::RecoveryModeMismatch => "RECOVERY_MODE_MISMATCH",
            Self::RecoveryFormatMismatch => "RECOVERY_FORMAT_MISMATCH",
            Self::InvalidRestorationRequest(_) => "INVALID_RESTORATION_REQUEST",
            Self::RehydrationFormatNotSupported => "REHYDRATION_FORMAT_NOT_SUPPORTED",
            Self::IoError => "IO_ERROR",
            Self::OcrError => "OCR_ERROR",
            Self::VerificationFailed(_) => "VERIFICATION_FAILED",
            Self::Cancelled => "CANCELLED",
            Self::ResourceLimitExceeded => "RESOURCE_LIMIT_EXCEEDED",
            Self::PathNotPermitted => "PATH_NOT_PERMITTED",
            Self::CommandNotPermitted => "COMMAND_NOT_PERMITTED",
        }
    }
}

/// The payload the frontend receives (TRD section 56).
#[derive(Debug, Serialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    /// The TRD 1.4 section 68 diagnostic identifier, where one applies
    /// (DEF-10 option A, D-124).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<&'static str>,
}

impl From<RedactifyError> for ErrorPayload {
    fn from(error: RedactifyError) -> Self {
        Self {
            code: error.code().to_string(),
            message: error.to_string(),
            diagnostic: error.diagnostic(),
        }
    }
}

impl RedactifyError {
    /// The section 68 identifier for this error (D-124). REC-002 (an
    /// unsupported version) and PH-002 to PH-004 are reported as
    /// `INVALID_RECOVERY_FILE`, so they share REC-001.
    pub fn diagnostic(&self) -> Option<&'static str> {
        match self {
            Self::InvalidRecoveryFile => Some("REC-001"),
            Self::AuthenticationFailed => Some("REC-003"),
            Self::RecoveryModeMismatch | Self::RecoveryFormatMismatch | Self::RecoveryHashMismatch => Some("REC-004"),
            Self::InvalidRestorationRequest(_) => Some("RST-001"),
            Self::VerificationFailed(_) => Some("RST-003"),
            _ => None,
        }
    }
}

impl Serialize for RedactifyError {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        ErrorPayload::from(RedactifyError::from_code_and_message(
            self.code(),
            self.to_string(),
        ))
        .serialize(serializer)
    }
}

impl RedactifyError {
    /// Build an error carrying an already-computed code and message.
    ///
    /// Only used by `Serialize`; kept separate so the enum stays exhaustive.
    fn from_code_and_message(code: &str, message: String) -> Self {
        match code {
            "UNSUPPORTED_FILE_TYPE" => Self::UnsupportedFileType,
            "INVALID_DOCUMENT" => Self::InvalidDocument,
            "CORRUPTED_DOCUMENT" => Self::CorruptedDocument,
            "INVALID_SETTINGS" => Self::InvalidSettings(message),
            "MISSING_FILE_TYPE" => Self::MissingFileType,
            "UNSUPPORTED_REPLACEMENT_MODE" => Self::UnsupportedReplacementMode(message),
            "ENCRYPTION_ERROR" => Self::EncryptionError,
            "PASSWORD_REQUIRED" => Self::PasswordRequired,
            "AUTHENTICATION_FAILED" => Self::AuthenticationFailed,
            "INVALID_RECOVERY_FILE" => Self::InvalidRecoveryFile,
            "RECOVERY_HASH_MISMATCH" => Self::RecoveryHashMismatch,
            "RECOVERY_MODE_MISMATCH" => Self::RecoveryModeMismatch,
            "RECOVERY_FORMAT_MISMATCH" => Self::RecoveryFormatMismatch,
            "INVALID_RESTORATION_REQUEST" => Self::InvalidRestorationRequest(message),
            "REHYDRATION_FORMAT_NOT_SUPPORTED" => Self::RehydrationFormatNotSupported,
            "IO_ERROR" => Self::IoError,
            "OCR_ERROR" => Self::OcrError,
            "CANCELLED" => Self::Cancelled,
            "RESOURCE_LIMIT_EXCEEDED" => Self::ResourceLimitExceeded,
            "PATH_NOT_PERMITTED" => Self::PathNotPermitted,
            "COMMAND_NOT_PERMITTED" => Self::CommandNotPermitted,
            _ => Self::InvalidRule(message),
        }
    }
}

impl From<std::io::Error> for RedactifyError {
    fn from(_: std::io::Error) -> Self {
        // The underlying OS message can contain a path, which may itself be
        // sensitive, so it is deliberately discarded.
        Self::IoError
    }
}
