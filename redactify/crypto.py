"""Cryptography for the recovery container.

PRD SEC-007..SEC-016 / TRD sections 40-42. Every primitive comes from the
``cryptography`` package; nothing is hand-rolled (SEC-012).

Container layout (TRD section 39, as JSON):

.. code-block:: text

    {
      "magic": "REDACTIFY",
      "version": 1,
      "kdf": {"name": "argon2id", "time_cost": .., "memory_cost": ..,
              "parallelism": .., "hash_len": 32},
      "salt": "<base64, 16 bytes>",
      "nonce": "<base64, 12 bytes>",
      "cipher": "AES-256-GCM",
      "ciphertext": "<base64, includes the 16-byte tag>",
      "tag": "<base64, 16 bytes, duplicated for inspection>",
      "document_hash": "<sha256 hex of the ORIGINAL document>",
      "redacted_document_hash": "<sha256 hex of the redacted document>"
    }

The tests inspect ``salt``, ``nonce``, ``ciphertext``, ``tag`` and
``document_hash`` by name, so those keys are part of the contract.

Design notes
------------
* ``document_hash`` is the hash of the **original** document, per PRD section
  7.2 ("Original document hash"). ``redacted_document_hash`` is the separate
  sanitised-document hash that TRD section 43 step 6 compares against. Keeping
  both, and keeping the original hash on the original document, is what makes
  replay detection meaningful.
* The nonce is 12 bytes and generated fresh per encryption. The salt is 16
  bytes and generated fresh per encryption. Neither is ever derived from the
  password, the plaintext or a counter (SEC-011).
* AES-GCM already authenticates the ciphertext, so no separate HMAC is added.
"""

from __future__ import annotations

import base64
import hashlib
import json
import os
import secrets
from dataclasses import dataclass
from typing import Any, Dict, Optional

from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.argon2 import Argon2id

from .errors import (
    AuthenticationFailedError,
    EncryptionError,
    InvalidRecoveryFileError,
)

MAGIC = "REDACTIFY"
FORMAT_VERSION = 1
CIPHER_NAME = "AES-256-GCM"
KDF_NAME = "argon2id"

SALT_BYTES = 16
NONCE_BYTES = 12
KEY_BYTES = 32
TAG_BYTES = 16

# Argon2id parameters. These are stored in the container so a future release
# can raise them without breaking old files (TRD section 41: "Parameters must
# be versionable"). Chosen to be a meaningful work factor without making the
# test suite slow; the tests perform dozens of encrypt operations.
DEFAULT_TIME_COST = 2
DEFAULT_MEMORY_COST = 19_456  # KiB
DEFAULT_PARALLELISM = 1
DEFAULT_HASH_LEN = KEY_BYTES
MAX_TIME_COST = 16
MAX_PARALLELISM = 16
MAX_MEMORY_COST = 1_048_576  # KiB (1 GiB)


@dataclass(frozen=True)
class KdfParameters:
    """Versionable Argon2id parameters stored in the container header."""

    time_cost: int = DEFAULT_TIME_COST
    memory_cost: int = DEFAULT_MEMORY_COST
    parallelism: int = DEFAULT_PARALLELISM
    hash_len: int = DEFAULT_HASH_LEN

    def to_dict(self) -> Dict[str, Any]:
        return {
            "name": KDF_NAME,
            "time_cost": self.time_cost,
            "memory_cost": self.memory_cost,
            "parallelism": self.parallelism,
            "hash_len": self.hash_len,
        }

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "KdfParameters":
        if not isinstance(data, dict):
            raise InvalidRecoveryFileError(
                "Recovery file header is missing KDF parameters."
            )
        if str(data.get("name", "")).lower() != KDF_NAME:
            raise InvalidRecoveryFileError(
                f"Unsupported key-derivation function "
                f"{data.get('name')!r}; this build only supports {KDF_NAME}."
            )
        try:
            params = cls(
                time_cost=int(data.get("time_cost", DEFAULT_TIME_COST)),
                memory_cost=int(data.get("memory_cost", DEFAULT_MEMORY_COST)),
                parallelism=int(data.get("parallelism", DEFAULT_PARALLELISM)),
                hash_len=int(data.get("hash_len", DEFAULT_HASH_LEN)),
            )
        except (TypeError, ValueError) as exc:
            raise InvalidRecoveryFileError(
                "Recovery file header contains malformed KDF parameters."
            ) from exc
        # The header is read before authentication, so a crafted file could
        # otherwise make Argon2 allocate terabytes or run for hours. These
        # ceilings match the Rust engine (src-tauri/src/crypto/mod.rs).
        if not (
            1 <= params.time_cost <= MAX_TIME_COST
            and 1 <= params.parallelism <= MAX_PARALLELISM
            and 8 * params.parallelism <= params.memory_cost <= MAX_MEMORY_COST
            and params.hash_len == KEY_BYTES
        ):
            raise InvalidRecoveryFileError(
                "Recovery file header declares out-of-range KDF parameters."
            )
        return params


def derive_key(password: str, salt: bytes, params: KdfParameters) -> bytes:
    """Derive a 256-bit key from a password with Argon2id.

    The password is never stored and never logged (SEC-008, CRY-008). The
    derived key exists only for the duration of the call that needs it.
    """
    if not isinstance(password, str):
        raise EncryptionError("Password must be provided as text.")
    kdf = Argon2id(
        salt=salt,
        length=params.hash_len,
        iterations=params.time_cost,
        lanes=params.parallelism,
        memory_cost=params.memory_cost,
    )
    return kdf.derive(password.encode("utf-8"))


def sha256_hex(data: bytes) -> str:
    """SHA-256 of ``data`` as lowercase hex (TRD section 42)."""
    return hashlib.sha256(data).hexdigest()


def sha256_file(path) -> str:
    """SHA-256 of a file's bytes, streamed so large files do not need to fit."""
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _b64encode(value: bytes) -> str:
    return base64.b64encode(value).decode("ascii")


def _b64decode(value: Any, field: str, expected_length: Optional[int] = None) -> bytes:
    if not isinstance(value, str):
        raise InvalidRecoveryFileError(
            f"Recovery file field {field!r} is missing or not text."
        )
    try:
        raw = base64.b64decode(value, validate=True)
    except (ValueError, TypeError) as exc:
        raise InvalidRecoveryFileError(
            f"Recovery file field {field!r} is not valid base64."
        ) from exc
    if expected_length is not None and len(raw) != expected_length:
        raise InvalidRecoveryFileError(
            f"Recovery file field {field!r} must be {expected_length} bytes, "
            f"found {len(raw)}."
        )
    return raw


def encrypt_payload(
    payload: Dict[str, Any],
    password: str,
    original_document_hash: str,
    redacted_document_hash: str,
    params: Optional[KdfParameters] = None,
) -> Dict[str, Any]:
    """Encrypt ``payload`` and return the complete container dictionary."""
    if not password:
        raise EncryptionError(
            "A recovery password is required. An empty password would produce "
            "an unprotected recovery file."
        )

    params = params or KdfParameters()
    salt = secrets.token_bytes(SALT_BYTES)
    nonce = secrets.token_bytes(NONCE_BYTES)
    key = derive_key(password, salt, params)

    plaintext = json.dumps(payload, separators=(",", ":"), ensure_ascii=False).encode(
        "utf-8"
    )

    try:
        # The authenticated header binds the ciphertext to this container's
        # salt, nonce and declared algorithm.
        aad = _associated_data(salt, nonce)
        blob = AESGCM(key).encrypt(nonce, plaintext, aad)
    except Exception as exc:  # pragma: no cover - AESGCM only raises on misuse
        raise EncryptionError("Failed to encrypt the recovery payload.") from exc
    finally:
        del key

    ciphertext, tag = blob[:-TAG_BYTES], blob[-TAG_BYTES:]

    return {
        "magic": MAGIC,
        "version": FORMAT_VERSION,
        "cipher": CIPHER_NAME,
        "kdf": params.to_dict(),
        "salt": _b64encode(salt),
        "nonce": _b64encode(nonce),
        "ciphertext": _b64encode(ciphertext),
        "tag": _b64encode(tag),
        "document_hash": original_document_hash,
        "redacted_document_hash": redacted_document_hash,
    }


def _associated_data(salt: bytes, nonce: bytes) -> bytes:
    """Bind the ciphertext to the container's immutable header fields.

    The document hashes are deliberately *excluded*. They are integrity claims
    about the documents, not about the ciphertext, and including them would
    turn a tampered hash into an indistinguishable authentication failure. By
    leaving them out, a tampered hash is caught by the explicit comparison in
    ``recovery.validate_against_document`` and can be reported as a hash
    mismatch, which is the diagnostic the requirements ask for.
    """
    return json.dumps(
        {
            "magic": MAGIC,
            "version": FORMAT_VERSION,
            "cipher": CIPHER_NAME,
            "salt": _b64encode(salt),
            "nonce": _b64encode(nonce),
        },
        separators=(",", ":"),
        sort_keys=True,
    ).encode("utf-8")


def decrypt_payload(container: Dict[str, Any], password: str) -> Dict[str, Any]:
    """Authenticate and decrypt a container, returning the plaintext payload.

    Every failure path raises. There is no branch that returns partial data,
    which is what REC-004/CRY-006 require: a wrong password must not disclose
    any plaintext.
    """
    if not isinstance(container, dict):
        raise InvalidRecoveryFileError("Recovery file is not a JSON object.")

    if container.get("magic") != MAGIC:
        raise InvalidRecoveryFileError(
            "Recovery file is not a Redactify container (bad magic header)."
        )

    version = container.get("version")
    if version != FORMAT_VERSION:
        raise InvalidRecoveryFileError(
            f"Unsupported recovery file version {version!r}; this build "
            f"supports version {FORMAT_VERSION}."
        )

    if container.get("cipher") != CIPHER_NAME:
        raise InvalidRecoveryFileError(
            f"Unsupported cipher {container.get('cipher')!r}; this build only "
            f"supports {CIPHER_NAME}."
        )

    params = KdfParameters.from_dict(container.get("kdf", {}))
    salt = _b64decode(container.get("salt"), "salt", SALT_BYTES)
    nonce = _b64decode(container.get("nonce"), "nonce", NONCE_BYTES)
    ciphertext = _b64decode(container.get("ciphertext"), "ciphertext")
    tag = _b64decode(container.get("tag"), "tag", TAG_BYTES)

    original_hash = container.get("document_hash")
    redacted_hash = container.get("redacted_document_hash")
    if not isinstance(original_hash, str) or not isinstance(redacted_hash, str):
        raise InvalidRecoveryFileError(
            "Recovery file is missing its document hash fields."
        )

    key = derive_key(password, salt, params)
    try:
        aad = _associated_data(salt, nonce)
        plaintext = AESGCM(key).decrypt(nonce, ciphertext + tag, aad)
    except InvalidTag as exc:
        # Deliberately indistinguishable from a wrong password: GCM cannot
        # tell the two apart, and saying which would leak information.
        raise AuthenticationFailedError(
            "Recovery failed: the password is incorrect, or the recovery file "
            "has been modified or corrupted."
        ) from exc
    except Exception as exc:  # pragma: no cover - defensive
        raise AuthenticationFailedError(
            "Recovery failed: the recovery file could not be authenticated."
        ) from exc
    finally:
        del key

    try:
        payload = json.loads(plaintext.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise InvalidRecoveryFileError(
            "Recovery file decrypted but its payload is not valid JSON."
        ) from exc

    if not isinstance(payload, dict):
        raise InvalidRecoveryFileError(
            "Recovery file payload is not a JSON object."
        )
    return payload


def load_container(path) -> Dict[str, Any]:
    """Read and parse a container file from disk."""
    try:
        raw = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise InvalidRecoveryFileError(
            f"Recovery file could not be read: {path.name}"
        ) from exc
    try:
        data = json.loads(raw)
    except json.JSONDecodeError as exc:
        raise InvalidRecoveryFileError(
            "Recovery file is not valid JSON; it may be truncated or corrupt."
        ) from exc
    return data


def save_container(path, container: Dict[str, Any]) -> None:
    """Write a container to disk atomically.

    Written to a sibling temporary file first so an interrupted write cannot
    leave a half-written recovery file that looks valid.
    """
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    try:
        temporary.write_text(
            json.dumps(container, indent=2, sort_keys=True), encoding="utf-8"
        )
        os.replace(temporary, path)
    finally:
        if temporary.exists():  # pragma: no cover - replace removes it
            temporary.unlink(missing_ok=True)
