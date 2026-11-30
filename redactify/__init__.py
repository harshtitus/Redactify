"""
Redactify - offline-first document redaction and sanitisation.

This package is the Python implementation of the Redactify core. It is the
library backend that ``tests/conftest.py`` drives through the
``--redactify-engine=library`` adapter (module name ``redactify``), and it is
also the reference for the Tauri/Rust core described in ``REDACTIFY_TRD.md``.

Public surface
--------------
``detect(input_path, job_spec)``
    Return a list of detection dictionaries for a document.

``redact(input_path, output_path, job_spec)``
    Redact a document, optionally writing an encrypted recovery container.

``recover(redacted_path, recovery_path, password, output_path)``
    Reconstruct the original document from a redacted document and its
    recovery container.

Design constraints taken from the PRD/TRD
-----------------------------------------
* Offline only. Nothing in this package opens a network connection.
* The original document is never modified.
* Sensitive original values never appear in plaintext on disk outside the
  encrypted recovery container, and never in logs or error messages.
* Redaction is real content removal, not a visual overlay.
* Overlapping matches resolve deterministically (rule priority, then longer
  match, then more specific match type, then earlier start, then rule id).
"""

from __future__ import annotations

from .errors import (
    RedactifyError,
    UnsupportedFileTypeError,
    InvalidDocumentError,
    CorruptedDocumentError,
    InvalidRuleError,
    RegexError,
    EncryptionError,
    AuthenticationFailedError,
    InvalidRecoveryFileError,
    RecoveryHashMismatchError,
    ResourceLimitError,
    CancelledError,
    VerificationFailedError,
)
from .engine import detect, redact, recover
from .models import (
    Detection,
    RedactionRule,
    RedactionResult,
    MatchType,
    RuleCategory,
)


class Redactify:
    """High-level Redactify API for test compatibility.
    
    This class wraps the functional API (detect, redact, recover) to provide
    an object-oriented interface expected by the test suite.
    """
    
    def __init__(self):
        self._rules = []
        self._replacement_mode = "char"
        self._replacement_text = None
    
    def add_rule(self, rule: dict) -> None:
        """Add a redaction rule to the engine."""
        self._rules.append(rule)
    
    def detect(self, input_path, replacement_mode: str = "char") -> list:
        """Detect sensitive content in a document."""
        from pathlib import Path
        job_spec = {"rules": self._rules, "replacement_mode": replacement_mode}
        return detect(Path(input_path), job_spec)
    
    def redact(self, input_path, output_path) -> object:
        """Redact a document and write to output path."""
        from pathlib import Path
        # Use "char" mode for default replacement character (█), not "fixed" mode
        job_spec = {"rules": self._rules, "replacement_mode": self._replacement_mode}
        if self._replacement_text is not None:
            job_spec["replacement"] = self._replacement_text
        result_dict = redact(Path(input_path), Path(output_path), job_spec)
        
        # Return a result-like object with success, replacement_count, error, and detections attributes
        class Result:
            def __init__(self, success, replacement_count, error=None, detections=None):
                self.success = success
                self.replacement_count = replacement_count
                self.error = error
                self.detections = detections if detections is not None else []
        return Result(
            success=result_dict.get("success", False),
            replacement_count=result_dict.get("replacement_count", 0),
            error=result_dict.get("error"),
            detections=result_dict.get("detections", [])
        )
    
    def set_replacement_mode(self, mode: str, replacement_text: str = None) -> None:
        """Set the replacement mode and optional custom replacement text."""
        self._replacement_mode = mode
        self._replacement_text = replacement_text
    
    def recover(self, redacted_path, recovery_path, password, output_path) -> None:
        """Recover original document from redacted document and recovery container."""
        from pathlib import Path
        recover(Path(redacted_path), Path(recovery_path), password, Path(output_path))

__version__ = "0.1.0"

__all__ = [
    "__version__",
    "detect",
    "redact",
    "recover",
    "Redactify",
    "Detection",
    "RedactionRule",
    "RedactionResult",
    "MatchType",
    "RuleCategory",
    "RedactifyError",
    "UnsupportedFileTypeError",
    "InvalidDocumentError",
    "CorruptedDocumentError",
    "InvalidRuleError",
    "RegexError",
    "EncryptionError",
    "AuthenticationFailedError",
    "InvalidRecoveryFileError",
    "RecoveryHashMismatchError",
    "ResourceLimitError",
    "CancelledError",
    "VerificationFailedError",
]