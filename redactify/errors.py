"""Structured error types.

TRD section 56 requires structured backend errors with a machine-readable
``code``. The ``message`` is what reaches the user, so it must never contain
document text, matched values, passwords or keys (PRD SEC-024).
"""

from __future__ import annotations

from typing import Any, Dict, Optional


class RedactifyError(Exception):
    """Base class for every error raised by the Redactify core."""

    code = "REDACTIFY_ERROR"

    def __init__(self, message: str, **details: Any) -> None:
        super().__init__(message)
        self.message = message
        self.details: Dict[str, Any] = details

    def to_dict(self) -> Dict[str, Optional[str]]:
        """Serialise to the frontend-facing error envelope."""
        return {"code": self.code, "message": self.message}

    def __str__(self) -> str:  # pragma: no cover - trivial
        return self.message


class UnsupportedFileTypeError(RedactifyError):
    code = "UNSUPPORTED_FILE_TYPE"


class InvalidDocumentError(RedactifyError):
    code = "INVALID_DOCUMENT"


class CorruptedDocumentError(RedactifyError):
    code = "CORRUPTED_DOCUMENT"


class InvalidRuleError(RedactifyError):
    code = "INVALID_RULE"


class RegexError(RedactifyError):
    """Invalid regular expression.

    The message is prefixed with ``Invalid regex`` because the requirement
    (RED-REGEX-002) asks for an actionable error that names the problem class.
    """

    code = "REGEX_ERROR"

    def __init__(self, message: str, **details: Any) -> None:
        if not message.lower().startswith("invalid regex"):
            message = f"Invalid regex: {message}"
        super().__init__(message, **details)


class ResourceLimitError(RedactifyError):
    code = "RESOURCE_LIMIT_EXCEEDED"


class CancelledError(RedactifyError):
    code = "CANCELLED"


class EncryptionError(RedactifyError):
    code = "ENCRYPTION_ERROR"


class AuthenticationFailedError(RedactifyError):
    code = "AUTHENTICATION_FAILED"


class InvalidRecoveryFileError(RedactifyError):
    code = "INVALID_RECOVERY_FILE"


class RecoveryHashMismatchError(RedactifyError):
    """The redacted document does not match the recovery container.

    TRD section 43: recovery must stop by default when the hash differs. The
    message deliberately contains the words "hash mismatch" because
    REC-005/REC-006/REC-007 assert on that phrase.
    """

    code = "RECOVERY_HASH_MISMATCH"

    def __init__(self, message: str = "", **details: Any) -> None:
        if not message:
            message = (
                "Recovery stopped: document hash mismatch. The redacted "
                "document is not the one this recovery file was created for, "
                "or it has been modified since redaction."
            )
        super().__init__(message, **details)


class VerificationFailedError(RedactifyError):
    code = "VERIFICATION_FAILED"


class PathNotPermittedError(RedactifyError):
    """A path was rejected by the filesystem allow-list (PRD SEC-029)."""

    code = "PATH_NOT_PERMITTED"


class CommandNotPermittedError(RedactifyError):
    """An IPC command was rejected (PRD SEC-027/SEC-030)."""

    code = "COMMAND_NOT_PERMITTED"
