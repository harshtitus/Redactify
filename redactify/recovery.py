"""Recovery mapping and reconstruction (TRD sections 36-38, 43).

The recovery payload records, for every redaction, the original value *and* the
location that identifies which occurrence it was. A replacement tag alone is
insufficient (PRD section 7.5), and repeated identical values must remain
distinguishable, so each entry carries a stable ``entry_id`` plus its segment
and character range.

Restoration re-derives the positions from the redacted document rather than
trusting stored offsets blindly:

1. Validate the container header and version.
2. Derive the key and authenticate/decrypt the payload.
3. Compare the redacted document's SHA-256 against the stored value. A mismatch
   stops recovery (TRD section 43) unless the caller explicitly opts into the
   tolerant strategy.
4. Re-open the redacted document, locate each recorded region and substitute
   the original value.

Locating a region is done by searching for the recorded replacement text in
order. Because replacements are applied left-to-right and each entry records
its ordinal position, the *n*-th occurrence of a replacement tag maps back to
the *n*-th entry that used that tag. This is what makes repeated identical
values restorable in the right places.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, List, Optional, Sequence

from .crypto import (
    decrypt_payload,
    encrypt_payload,
    load_container,
    save_container,
    sha256_file,
)
from .errors import (
    InvalidRecoveryFileError,
    RecoveryHashMismatchError,
)
from .matcher import Span
from .models import Detection

PAYLOAD_FORMAT_VERSION = 1


@dataclass
class RecoveryEntry:
    """One restorable redaction (TRD section 38)."""

    entry_id: str
    rule_id: str
    location: Dict[str, Any]
    original_value: str
    replacement: str
    segment_id: Optional[str] = None
    start: Optional[int] = None
    end: Optional[int] = None

    def to_dict(self) -> Dict[str, Any]:
        return {
            "id": self.entry_id,
            "rule_id": self.rule_id,
            "location": self.location,
            "original_value": self.original_value,
            "replacement": self.replacement,
            "segment_id": self.segment_id,
            "start": self.start,
            "end": self.end,
        }

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "RecoveryEntry":
        return cls(
            entry_id=str(data.get("id", "")),
            rule_id=str(data.get("rule_id", "")),
            location=dict(data.get("location", {})),
            original_value=str(data.get("original_value", "")),
            replacement=str(data.get("replacement", "")),
            segment_id=data.get("segment_id"),
            start=data.get("start"),
            end=data.get("end"),
        )


@dataclass
class RecoveryPayload:
    """The logical payload that is encrypted into the container."""

    original_filename: str
    original_format: str
    original_sha256: str
    redacted_sha256: str
    entries: List[RecoveryEntry] = field(default_factory=list)
    format_version: int = PAYLOAD_FORMAT_VERSION

    def to_dict(self) -> Dict[str, Any]:
        return {
            "format_version": self.format_version,
            "document": {
                "original_filename": self.original_filename,
                "original_format": self.original_format,
                "original_sha256": self.original_sha256,
                "redacted_sha256": self.redacted_sha256,
            },
            "redactions": [entry.to_dict() for entry in self.entries],
        }

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "RecoveryPayload":
        if not isinstance(data, dict):
            raise InvalidRecoveryFileError(
                "Recovery payload is not a JSON object."
            )
        version = data.get("format_version")
        if version != PAYLOAD_FORMAT_VERSION:
            raise InvalidRecoveryFileError(
                f"Unsupported recovery payload version {version!r}; this build "
                f"supports version {PAYLOAD_FORMAT_VERSION}."
            )
        document = data.get("document")
        if not isinstance(document, dict):
            raise InvalidRecoveryFileError(
                "Recovery payload is missing its document section."
            )
        for required in ("original_sha256", "redacted_sha256"):
            if not isinstance(document.get(required), str):
                raise InvalidRecoveryFileError(
                    f"Recovery payload is missing {required!r}."
                )
        entries = [
            RecoveryEntry.from_dict(entry)
            for entry in data.get("redactions", [])
            if isinstance(entry, dict)
        ]
        return cls(
            original_filename=str(document.get("original_filename", "")),
            original_format=str(document.get("original_format", "")),
            original_sha256=document["original_sha256"],
            redacted_sha256=document["redacted_sha256"],
            entries=entries,
            format_version=version,
        )


def build_entries(
    spans_by_segment: Dict[str, Sequence[Span]],
    locations: Optional[Dict[str, Dict[str, Any]]] = None,
) -> List[RecoveryEntry]:
    """Build ordered recovery entries from the applied spans.

    Entries are numbered in document order so that the *n*-th occurrence of a
    replacement tag during restoration maps to the *n*-th entry, even when the
    original values are identical.
    """
    flat: List[tuple] = []
    for segment_id, spans in spans_by_segment.items():
        for span in spans:
            flat.append((segment_id, span))
    flat.sort(key=lambda item: (item[1].page or 1, item[1].start))

    entries: List[RecoveryEntry] = []
    for index, (segment_id, span) in enumerate(flat, start=1):
        location = dict(locations.get(segment_id, {})) if locations else {}
        location.setdefault("segment_id", segment_id)
        location.setdefault("start", span.start)
        location.setdefault("end", span.end)
        entries.append(
            RecoveryEntry(
                entry_id=f"redaction-{index:03d}",
                rule_id=span.rule.id,
                location=location,
                original_value=span.text,
                replacement=span.replacement,
                segment_id=segment_id,
                start=span.start,
                end=span.end,
            )
        )
    return entries


def create_recovery_file(
    destination: Path,
    payload: RecoveryPayload,
    password: str,
) -> Path:
    """Encrypt ``payload`` and write the container to ``destination``."""
    container = encrypt_payload(
        payload=payload.to_dict(),
        password=password,
        original_document_hash=payload.original_sha256,
        redacted_document_hash=payload.redacted_sha256,
    )
    save_container(destination, container)
    return destination


def read_recovery_file(path: Path, password: str) -> RecoveryPayload:
    """Authenticate, decrypt and parse a recovery container.

    Both the container's outer hash fields and the decrypted payload's copies
    are validated. The outer fields are what an attacker would edit to re-point
    a container at a different document, so they cannot be trusted merely
    because the payload decrypted.
    """
    container = load_container(path)

    for field in ("document_hash", "redacted_document_hash"):
        _require_sha256_hex(container.get(field), field)

    plaintext = decrypt_payload(container, password)
    payload = RecoveryPayload.from_dict(plaintext)

    # The outer and inner claims must agree; a mismatch means one was edited.
    if container["document_hash"] != payload.original_sha256:
        raise RecoveryHashMismatchError(
            "Recovery stopped: document hash mismatch. The recovery file's "
            "outer hash does not match the hash inside its encrypted payload, "
            "so the container has been modified."
        )
    if container["redacted_document_hash"] != payload.redacted_sha256:
        raise RecoveryHashMismatchError(
            "Recovery stopped: document hash mismatch. The recovery file's "
            "outer redacted-document hash does not match the value inside its "
            "encrypted payload, so the container has been modified."
        )
    return payload


def _require_sha256_hex(value: Any, field: str) -> None:
    """Raise a hash-mismatch error unless ``value`` is a SHA-256 hex digest."""
    if not isinstance(value, str) or len(value) != 64 or not all(
        char in "0123456789abcdef" for char in value
    ):
        raise RecoveryHashMismatchError(
            f"Recovery stopped: document hash mismatch. The recovery file "
            f"records a malformed or tampered {field}, so its integrity claims "
            f"cannot be trusted."
        )


def validate_against_document(
    payload: RecoveryPayload,
    redacted_path: Path,
    *,
    allow_modified_document: bool = False,
) -> None:
    """Verify the redacted document is the one the payload describes.

    TRD section 43: if the redacted document hash differs, recovery must stop by
    default. ``allow_modified_document`` opts into the tolerant strategy, which
    the caller must have tested separately.
    """
    actual = sha256_file(redacted_path)
    if actual == payload.redacted_sha256:
        return
    if allow_modified_document:
        return
    raise RecoveryHashMismatchError(
        "Recovery stopped: document hash mismatch. The selected document is "
        "not the one this recovery file was created for, or it has been "
        "modified since redaction."
    )
