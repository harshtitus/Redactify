# Redactify — Recovery Container Format (`.rcpt`)

A reversible redaction produces a sanitised output document plus an encrypted `.rcpt` recovery
container. The original source document is never modified. This document specifies the exact
on-disk encoding. The format is versioned; any change must increment the version or document
backward compatibility (spec §16).

## Container layout

The container is a **binary envelope** followed by an AES-256-GCM ciphertext:

```text
offset  size        field
0       9           magic            "REDACTIFY" (ASCII, 9 bytes)
9       1           version          u8 container format version (currently 1)
10      16          kdf params       4 × u32 little-endian: time_cost, memory_cost,
                                     parallelism, reserved
26      16          salt             16 bytes, cryptographically random per container
42      12          nonce            12 bytes (96 bits, as AES-GCM is defined for)
54      4           payload length   u32 little-endian, byte length of the ciphertext
58      variable    ciphertext       AES-256-GCM ciphertext of the JSON payload
...     16          GCM tag          16-byte authentication tag
```

The envelope fields are the contract; the ciphertext is opaque. There is no plaintext anywhere in
the container (`recovery::tests::container_holds_no_plaintext`).

## Cryptography

| Property | Value |
|---|---|
| Cipher | AES-256-GCM (256-bit key) |
| Password KDF | Argon2id (`time_cost: 3`, `memory_cost: 19456` KiB, `parallelism: 1`) |
| Hash | SHA-256 (lowercase hex, streamed over 64 KiB blocks) |
| Nonce | 12 bytes, fresh and cryptographically random per encryption — never derived from the password, plaintext or a counter |
| Salt | 16 bytes, fresh and cryptographically random per container |
| Authentication | GCM tag verified before any plaintext is parsed |
| Key handling | Derived with Argon2id into a fixed-size array; zeroed when it goes out of scope |
| Password | Never stored, never logged |

KDF parameters are stored **in the header** so a future release can raise them without breaking
files written by an older one (TRD §41).

## Encrypted payload

The ciphertext decrypts to a JSON document, `RecoveryPayload`. Release 1 writes payload **format 3**
for every reversible job (below). Formats 1 and 2 are read only; format 4 is written only by a
`recovery-v4` build. The base shape shared by all formats is shown here as format 2:

```json
{
  "format_version": 2,
  "recovery_mode": "standard",
  "document": {
    "document_id": "document-<16 hex chars — derived from the original SHA-256>",
    "original_filename": "report.txt",
    "original_format": "txt",
    "original_sha256": "<64 hex chars — SHA-256 of the ORIGINAL document>",
    "redacted_sha256": "<64 hex chars — SHA-256 of the REDACTED document>"
  },
  "redactions": [
    {
      "id": "redaction-001",
      "rule_id": "preset:pii:ssn",
      "location": { "kind": "text_offset", "start": 42, "end": 54 },
      "original_value": "<the original sensitive value>",
      "replacement": "[RDT-SSN-0001]",
      "label": "SSN",
      "segment_id": "text"
    }
  ]
}
```

### Payload fields

- `format_version` — payload schema version. Formats 1–3 (envelope 1) and 4 (envelope 2) are
  accepted; any other is rejected with `INVALID_RECOVERY_FILE`. Version 1 entries (empty `replacement`) are
  still understood by restoration, which skips them (TRD §38.2).
- `document` — identity and integrity hashes. Both hashes are stored **inside** the authenticated
  payload, and the outer validation compares them with the decrypted copies (they must agree).
- `redactions[]` — one entry per restorable redaction, numbered in document order so the *n*-th
  occurrence of a replacement tag maps back to the *n*-th entry, even when the original values are
  identical.
  - `replacement` records the **exact text written in place of the original**, so restoration knows
    what to search for.
  - `label` records the labelled-mode label, so a report can name the kind of value without parsing
    the tag back out.
  - `location` — a `DocumentLocation`, currently `TextOffset { start, end }` (byte offsets in the
    document text).

Sensitive recovery information (original values) is stored **only** inside the authenticated
encryption — never in a log, an error message, or a second file.

## Validation sequence (spec §18)

Recovery performs, in order:

1. Validate magic/header.
2. Validate container format version.
3. Validate KDF parameters.
4. Derive the key (Argon2id).
5. Authenticate/decrypt — a wrong password or tampered ciphertext fails here, before any plaintext
   parsing.
6. Validate the decrypted JSON schema.
7. Validate the payload format version.
8. Calculate the redacted document SHA-256 (streamed).
9. Compare with the stored `redacted_sha256` — **if it differs, recovery stops by default** with
   `RECOVERY_HASH_MISMATCH`.
10. Validate the mapping.
11. Restore — entries are consumed in reverse document order so earlier offsets stay valid.
12. Verify the reconstructed output.

## Failure codes

| Error | Condition |
|---|---|
| `ENCRYPTION_ERROR` | Empty password |
| `AUTHENTICATION_FAILED` | Wrong password or tampered container |
| `INVALID_RECOVERY_FILE` | Malformed container, bad header, or unsupported payload version |
| `RECOVERY_HASH_MISMATCH` | The redacted document is not the one the recovery file was created for |

## Payload format 3 — the release 1 written format (TRD 1.4 §43.2, RFV-03, RFV-06)

Release 1 writes format 3 for **every** reversible job (owner decision D-69), on the same binary
envelope as formats 1 and 2 (suite `RCS-0`: unchanged magic, envelope byte 1, Argon2id parameters,
salt, nonce, AES-256-GCM ciphertext and tag). Its `recovery_mode` says which workflow it serves:

- `standard` — a fixed or blank job. No placeholder mapping; restoration is exact only.
- `rehydration_capable` — a labelled job. Carries the placeholder mapping for AI-assisted
  reconciliation and restoration (TRD 1.4 §§44–46).

A format 1 or 2 payload is never read as rehydration-capable. A format 3 payload in the `standard`
mode that carries a mapping or a placeholder configuration is refused; a `rehydration_capable` one
is validated in full (`recovery::read_recovery_file`, `recovery::validate_rehydration_payload`).

**Field set (frozen at release 1, RFV-03).** Optional fields marked † were added during development,
before release 1, and are part of the frozen set. `original_parts` is the last of them (RFV-03 as amended 2026-11-29, D-83);
any later change takes format 4.

```json
{
  "format_version": 3,
  "recovery_mode": "rehydration_capable",
  "recovery_id": "recovery-<first 16 hex chars of the original SHA-256>",
  "document": {
    "document_id": "document-<first 16 hex chars of the original SHA-256>",
    "original_filename": "report.docx",
    "original_format": "docx",
    "original_sha256": "<64 hex chars>",
    "redacted_sha256": "<64 hex chars — provenance only for rehydration>"
  },
  "placeholder_configuration": {
    "prefix": "RDT",
    "separator": "-",
    "sequence_width": 4,
    "categories": { "person": "PERSON", "default": "ENTITY" },
    "grouping_policy": "per_rule_value"
  },
  "placeholder_mapping": {
    "mapping_version": 1,
    "mapping_id": "mapping-<16 hex>",
    "document_id": "document-<16 hex>",
    "entities": [
      {
        "entity_id": "entity-001",
        "placeholder": "[RDT-PERSON-0001]",
        "category": "PERSON",
        "original_value": "<sensitive — payload only>",
        "occurrences": [
          {
            "occurrence_id": "occurrence-001",
            "location": { "kind": "word", "paragraph": 3, "run": 1 },
            "segment_id": "document.xml",
            "original_context_hash": null,
            "original_text": "<sensitive — this occurrence's own text>"
          }
        ]
      }
    ]
  },
  "format_metadata": { "adapter": "docx", "adapter_version": "1.0" },
  "job_nonce": "<random hex, non-sensitive>",
  "residual_warnings": ["<warning text, never quotes a value>"],
  "original_parts": [ { "name": "word/media/image2.jpeg", "redacted_sha256": "<64 hex>", "original": "<base64>" } ],
  "redactions": [ "… the same per-occurrence entries a format 2 payload carries" ]
}
```

A `standard` payload has the same shape without `recovery_id`, `placeholder_configuration`,
`placeholder_mapping` and `job_nonce`.

Field notes:

- `recovery_mode` — `standard` or `rehydration_capable` (see above).
- `recovery_id`, `document.document_id` — stable identifiers derived from the original document's
  hash, so they need no separate store (TRD 1.4 §48.2). The mapping's `document_id` must equal the
  payload's.
- `document.original_format` — the original document's **file extension**. Restoration compares it
  with the adapter reading the document by format name, so `md` matches the `markdown` adapter and
  `jpg` the `image` adapter (`formats::document_format_matches`, TRD 1.4 §52 step 8). A container
  that recorded no extension cannot be checked and is accepted.
- `placeholder_configuration` — the identifier format the job ran with. Reconciliation recognises
  identifier shapes from **this** copy, never from a caller-supplied one. The prefix may be empty
  (tags then read `[PERSON-0001]`) and is at most 32 characters (TRD 1.4 §13.0.1, D-71).
- `placeholder_mapping.entities[].placeholder` — the bracketed tag of TRD 1.4 §40.2, for example
  `[RDT-PERSON-0001]`. Containers written before 2026-11-28 hold the unbracketed form
  (`RDT-PERSON-0001`); they still restore, because restoration looks identifiers up by the exact
  stored string. One entity per **value key** (D-71): case variants of a value under a
  case-insensitive rule share one entity, numbered from one counter in document order.
- `occurrences[].original_text` † — the exact text each occurrence replaced, so restoration returns
  each occurrence's own case (TRD 1.4 §41.2). Absent in older containers, where every occurrence of
  an entity had identical text; restoration then uses the entity's `original_value`.
- `format_metadata` — the adapter that produced the redacted document. Reconciliation warns when it
  differs from the adapter reading the returned document (TRD 1.4 §44.3).
- `job_nonce` † — a random, non-sensitive job identifier surfaced in the reconciliation report (D-F). The decided length is 256 bits (64 hex characters, D-80); the writer produces 256 bits (D-101, closing DEV-13); containers written earlier carry 128 bits (32 hex characters). A reader accepts both lengths.
- `residual_warnings` † — the residual-risk warnings the job raised (TRD 1.4 §59.7).
- `original_parts` † — for a reversible DOCX, PPTX or XLSX job, the original bytes of every image
  (`*/media/*`, P2) and document-properties part (`docProps/*`, P3) the job changed or removed:
  `[{ "name", "redacted_sha256", "original" }]`, `original` in standard base64 (RFC 4648),
  `redacted_sha256` the SHA-256 of what redaction left there (empty when it removed the part).
  Restore — exact and rehydration — writes a part back only when the document still holds exactly
  that, and reports the rest as not restored (D-74, D-75). Absent when nothing applies; an older
  reader ignores it. Like every original value, it exists only inside the encrypted payload.
- `redacted_sha256` — required to match for **exact** restoration (TRD 1.4 §52 steps 6–7);
  **provenance only** for rehydration, because the returned document is expected to have changed
  (TRD 1.4 §44.2).

Failure codes beyond the base set: `RECOVERY_MODE_MISMATCH` (a standard container used where a
rehydration-capable one is required), `RECOVERY_FORMAT_MISMATCH` (the document's format does not
match the package), `INVALID_RESTORATION_REQUEST` (a decision names an unknown placeholder, repeats
one, invents a candidate, or confirms an ambiguous association).

## Payload format 4 — suite RCS-1 (TRD 1.4 §48.5; D-69, D-70, D-73)

Format 4 is **always readable**. It is **written only** by a build with the Cargo feature
`recovery-v4`, which stays off until the independent cryptographic review is recorded (RFV-07). The
default release 1 build therefore writes format 3; the "Upgrade Recovery File" action is disabled
in it (the interface asks the backend through `recovery_v4_writer_enabled`).

### Envelope

```text
+--------------------------------------------------------------+
| magic            "REDACTIFY" (9 bytes)                       |
| envelope         u8 = 2   (1 is the RCS-0 envelope, formats 1-3) |
| header length    u32 LE   (at most 4096)                      |
| header           canonical JSON (sorted keys, no whitespace)  |
| header MAC       HMAC-SHA-256, 32 bytes                       |
| ciphertext       AES-256-GCM, 16-byte tag appended            |
+--------------------------------------------------------------+
```

The header:

```json
{"format_version":4,"kdf":{"m":47104,"p":1,"t":3},"kdf_profile":"a2id-1","manifest":{"mapping":"redactify.recovery.mapping/1","payload":"redactify.recovery.payload/2","rehydration":"redactify.recovery.rehydration/1"},"nonce":"<24 hex>","salt":"<32 hex>","suite":"RCS-1"}
```

The bytes on disk must **be** the canonical serialisation; a reordered or padded header is refused.

### Keys and integrity

- **Master key:** Argon2id (profile `a2id-1`) over the password and the container salt. Minimum
  m = 46 MiB, t = 1, p = 1 (D-70); the writer raises the time cost to about 0.5 s on the writing
  machine and records it. Below the minimum, or above the reader ceilings (1 GiB, t 16, p 16), is
  refused before any key derivation (D-72).
- **Purpose keys:** HKDF-SHA-256, salt = the container salt, info
  `redactify:rcs1:payload-enc:1` (AES-256-GCM key) and `redactify:rcs1:record-mac:1` (HMAC key)
  (D-73).
- **Header MAC:** HMAC-SHA-256 over everything before it (magic, envelope byte, header length,
  header), verified in constant time **before** decryption, so an edited or downgraded manifest
  fails early. The same bytes are the AES-GCM additional data.
- **Nonce:** 96-bit random, under a per-file key that encrypts exactly one message, so nonce reuse
  under one key cannot happen.
- **Fail closed (§48.5.4):** an unknown format number, suite, KDF profile or manifest combination is
  refused as `INVALID_RECOVERY_FILE`. A wrong password and a tampered container both fail as
  `AUTHENTICATION_FAILED`, indistinguishably.
- A payload number must match its envelope: format 4 only in envelope 2, formats 1–3 only in
  envelope 1 (RFV-01).

### Payload

Known gaps (TRD 1.4 DEV-18): the format 4 payload is serialised with ordinary `serde_json` (the header is canonical, the payload is not), and the manifest declares `redactify.recovery.mapping/1` while the validator requires `mapping_version` 1. Both must be fixed before the RFV-07 review.

The format 3 field set with `format_version: 4` and a `rehydration` record:

```json
"rehydration": { "supported": false, "reason": "legacy_container" }
```

`reason` is `standard_job` for a fixed or blank job, `legacy_container` for a container migrated
from format 1 or 2, and absent when rehydration is supported.

### Migration (§48.5.5, D-70)

`upgrade_recovery_file` (IPC) / `recovery::upgrade_recovery_file` runs only as an explicit user
action. It never upgrades in place: it refuses an existing destination or the source itself,
authenticates and validates the source, writes a temporary `.rcpt.partial` beside the destination,
reads it back and checks semantic equivalence (document identity, redactions, recovery mode,
mapping, job nonce), then publishes with a rename. Any failure removes the temporary file and leaves
the original untouched. Refused with `COMMAND_NOT_PERMITTED` while the format 4 writer is disabled.

Still open before the writer is enabled (§48.5.6): the audit checkpoint storage and recovery
procedure, and the independent review itself.

## Implementation references

- Envelope and crypto: `src-tauri/src/crypto/mod.rs` (RCS-0), `src-tauri/src/crypto/v4.rs` (RCS-1)
- Payload, restoration and migration: `src-tauri/src/recovery/mod.rs`
- Format check: `src-tauri/src/formats/mod.rs` (`document_format_matches`)
- Tests: `recovery::tests` (round-trip, tamper, wrong password, plaintext absence, modified
  document, labelled restoration, version validation, format 3 standard mode, format 4 migration,
  envelope mismatch) and `crypto::v4::tests` (RFC 5869 and RFC 4231 vectors, header MAC, fail-closed
  manifest, canonical header, KDF floor)
