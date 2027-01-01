# Redactify architecture

Design priorities, in order: **1. fidelity, 2. maintainability, 3. security,
4. speed**. Speed is optimised only after correctness and reproducibility hold,
and never by weakening sanitisation or verification.

Redactify supports three workflows:

1. **Standard reversible redaction** — replace matches with configured tags and
   retain an encrypted recovery container for strict restoration.
2. **Irreversible redaction** — permanently sanitise selected content; no
   recovery mapping is created.
3. **AI-assisted reversible redaction** — replace selected sensitive entities
   with unique placeholders, export the sanitised document for manual external
   AI use, reconcile the returned document, and restore approved original
   values while preserving supported non-sensitive changes.

The AI-assisted workflow is an extension of the existing architecture, not a
replacement for it. Strict restoration and AI-assisted restoration remain
separate operations with separate validation policies.

## The four layers

```text
  React frontend             (a future CLI / local API calls the same service)
       |  typed Tauri IPC
  commands/       Tauri wrappers: payload <-> service call, error mapping
       |
  service/        application service: validation, permissions, typed results
       |
  +---------------+---------------------+----------------------------+
  | engine/       | formats/            | verification/              |
  | matching,     | one adapter per     | independent output         |
  | overlap,      | format (parse +     | inspection                 |
  | replacement,  | sanitise, in place) |                            |
  | pipeline,     |                     |                            |
  | placeholders, |                     |                            |
  | reconciliation|                     |                            |
  +---------------+---------------------+----------------------------+
  | crypto/ + recovery/  encrypted recovery container                   |
  +----------------------------------------------------------------------+
```

| Layer | Responsibility | Code |
|---|---|---|
| Application service | Validates requests, manages configuration, applies permissions, returns typed results | `src-tauri/src/service.rs` (re-exports the `*_impl` functions from `commands/`) |
| Job orchestration | Progress, cancellation, temporary files, job isolation | `engine/pipeline.rs` (`PipelineOptions`, `CancelToken`, per-job token in `Session::jobs`) |
| Redaction engine | Matches rules, resolves overlaps, produces redaction instructions | `engine/matcher.rs`, `engine/overlap.rs`, `engine/replacement.rs`, `engine/labelling.rs` |
| Placeholder manager | Generates, validates and tracks unique placeholders, entities and occurrences | `placeholder/` (`generator.rs`, `identifier.rs`, `mapping.rs`, `collision.rs`, `validation.rs`) |
| Reconciliation engine | Compares an imported AI-modified document with the encrypted placeholder mapping; analysis only, never restoration | `reconciliation/` (`analyse`, `PlaceholderStatus`, `ReconciliationReport`) |
| Restoration engine | Performs strict recovery (`recovery::restore_document`) or AI-assisted restoration through separate validation paths | `restoration/` (`ai_assisted_restore`, decisions and report); strict restoration stays in `recovery/` |
| Format adapters | Parse, sanitise, extract placeholders, restore placeholders and verify PDF, DOCX, XLSX, PPTX, images, HTML and text-family formats | `formats/` |
| Verification engine | Independently re-opens output and re-runs rules or placeholder checks against its sanitisation scope | `verification/` |
| Recovery subsystem | Encrypts, versions, authenticates and validates recovery information; original values never reach the GUI | `crypto/`, `recovery/` |

The subsystem boundaries above are logical. They may be implemented within
existing modules; the requirement is to reuse the existing engine, adapter,
verification, recovery and job infrastructure rather than duplicate it.

## System diagram

Verified against the source on 2026-12-02 (`src-tauri/src/lib.rs`, `src-tauri/Cargo.toml`,
`src/`, `redactify/`) and TRD 1.4 §3.1–§3.4. Where this page and the TRD differ, the TRD wins.

Redactify has two engines. Only the **Rust crate + React frontend** ships. The Python package is a
reference/test engine and is **not shipped** (STATUS.md, D-3, TRD §73).

### Shipped application (Tauri 2)

```mermaid
flowchart TB
    subgraph FE["Frontend — React 18 + TypeScript + Vite (src/)"]
        direction TB
        Comp["Components<br/>Header · FileToolbar · RulesPanel · DocumentPreview<br/>RedactionPanel · ActionBar · AppFooter<br/>Settings / Recovery / AiAssist / Confirm dialogs"]
        App["App.tsx<br/>sequences scan → redact → verify<br/>holds recovery password in React state only"]
        Stores["Zustand stores<br/>application · document · rule · settings"]
        Svc["services/*<br/>document · redaction · recovery · aiAssisted<br/>rule · candidate · reference · job · settings"]
        Client["tauriClient.ts<br/>typed invoke + job-progress listener"]
        Comp --> App
        Comp --> Stores
        App --> Svc
        Stores --> Svc
        Svc --> Client
    end

    subgraph IPC["Tauri IPC boundary — capabilities/default.json allow-list"]
        Cmds["42 registered commands<br/>(lib.rs generate_handler!)"]
        Evt(["event: job-progress<br/>backend → frontend"])
        Dlg["tauri-plugin-dialog<br/>the only plugin granted"]
    end

    subgraph BE["Backend — Rust crate redactify_lib (src-tauri/src/)"]
        direction TB
        CmdL["commands/*<br/>thin wrappers over *_impl fns<br/>path + permission validation, ErrorPayload mapping"]
        Sess[("Session (in memory)<br/>open document · active rules · custom presets<br/>cancel tokens · job registry")]
        SvcL["service.rs<br/>re-exports *_impl under command names<br/>(same entry point for tests and examples)"]
        Pipe["engine::pipeline::run_pipeline<br/>load → detect type → adapter → extract → match →<br/>resolve overlaps → apply → sanitise metadata → write →<br/>rasterise PDF pages with a drawn box (D-181) → verify"]
        Eng["engine/<br/>matcher · normalize · overlap · replacement<br/>candidates · labelling · residual · semantic"]
        Fmt["formats/ adapters<br/>pdf · docx · xlsx · pptx · text · csv · json<br/>markdown · html · image"]
        OCR["formats/ocr.rs, ocr_detect.rs<br/>PP-OCRv6 tiny + ocrs on rten, bundled models<br/>(Cargo feature ocr, default on)"]
        Ph["placeholder/ · reconciliation/ · restoration/"]
        Rec["recovery/ + crypto/<br/>AES-256-GCM, key from Argon2id<br/>format 3 written; 1–4 read<br/>format 4 writer behind feature recovery-v4 (off)"]
        Ver["verification/<br/>re-open output, rescan, report"]
        Pre["presets.rs · storage/"]
        CmdL --> Sess
        CmdL --> SvcL
        SvcL --> Pipe
        Pipe --> Eng
        Pipe --> Fmt
        Fmt --> OCR
        Pipe --> Rec
        Pipe --> Ver
        CmdL --> Ph
        Ph --> Rec
        CmdL --> Pre
    end

    subgraph FS["Local filesystem — no network, no telemetry, no update check"]
        In[("Input documents<br/>PDF DOCX XLSX PPTX TXT CSV/TSV JSON MD HTML<br/>PNG JPEG TIFF BMP GIF")]
        Out[("Redacted output<br/>(never overwrites the source)")]
        Rcpt[("Recovery container<br/>.rcpt")]
        Cfg[("%APPDATA%/&lt;app dir&gt;<br/>settings.json · custom-presets.json")]
    end

    Client -->|invoke| Cmds
    Client -.->|listen| Evt
    Dlg -.->|open / save dialogs| Client
    Cmds --> CmdL
    Pipe -. progress .-> Evt
    Fmt --> In
    Pipe --> Out
    Rec --> Rcpt
    Pre --> Cfg
```

#### Libraries by role (from `src-tauri/Cargo.toml`)

| Role | Crates |
|---|---|
| Shell / IPC | `tauri` 2.12, `tauri-plugin-dialog` |
| PDF read / write | `lopdf` (edit), `flate2` + `weezl` (stream filters), `font-kit` (fonts) |
| PDF rehydration only | `pdfium-render` — PDFium is loaded at run time from `src-tauri/pdfium/`, not linked |
| OOXML / archives | `zip` |
| Text formats | `csv`, `html5ever` (HTML), plain adapters for TXT/JSON/Markdown |
| Images + OCR | `image` (PNG/JPEG/TIFF/BMP/GIF), `ocrs` (vendored, patched for per-character confidence) on `rten`; the PP-OCRv6 tiny model finds the text (D-171) |
| Matching | `regex`, `fancy-regex` (look-arounds), `unicode-normalization`, `rust-stemmers` |
| Crypto | `aes-gcm`, `argon2`, `sha2`, `hkdf`, `hmac`, `rand`, `zeroize` |

### Python reference engine (not shipped)

```mermaid
flowchart LR
    CLI["python -m redactify<br/>cli.py"] --> Eng["engine.py"]
    Tests["pytest suite<br/>tests/"] --> Eng
    Eng --> Match["matcher.py · presets.py<br/>reference_lists.py · residual.py"]
    Eng --> Fmts["formats/*<br/>registry · base · text · csv · json · markdown<br/>html · docx · xlsx · pptx · pdf · image"]
    Eng --> Rec["recovery.py + crypto.py<br/>AES-GCM + Argon2id (cryptography)"]
    Eng --> Ver["verification.py"]
    Fmts --> Libs["python-docx · openpyxl · python-pptx<br/>pypdf · Pillow · pytesseract · zipfile"]
```

The two engines share no code. The Rust engine is authoritative for the product; the Python engine
is an independent oracle for the test suite.

### Redaction command path

Reproduce through the command path, never by calling `run_pipeline` directly (AGENTS.md):

`commands::redaction::apply_redactions` → `RedactionRequest::resolved_replacement_mode` →
`engine::pipeline::run_pipeline`.

## The application service

`redactify_lib::service` is the single entry point every interface shares. The
React GUI reaches it through the thin `#[tauri::command]` wrappers in
`commands/`, which add nothing but the IPC boundary: payload deserialisation
and error mapping into `ErrorPayload`.

Every service function:

- takes plain, owned or borrowed values — **no Tauri types** — and a `&Session`
  that holds the authorised root (never set by the shipped app, STATUS "Known faults" 9), the active rule set, the in-flight jobs and
  the recovery mappings;
- validates its input and enforces the permission model itself
  (`validate_path` / `validate_output_path` against the session's authorised
  root), so the checks travel with the service to any future interface;
- returns `Result<TypedValue>`, never a serialised GUI-specific shape.

The operation names are the IPC specification's names, so a command and its
service function correspond one to one.

| Operation (`commands::<module>::<name>_impl`; re-exported by `service::` where marked *) | Tauri command | TRD 1.4 |
|---|---|---|
| `open_document`*, `close_document`*, `analyse_document`*, `get_document_preview`* | same | 8, 12, 61 |
| `choose_work_folder`, `get_work_folder` | same | 61, D-179 |
| `scan_candidates` | same | 3.3.1, 17 |
| `add_rule`*, `validate_rule`*, `set_rules`*, `list_rules`*, `suggest_label` | same | 13, 13.1 |
| `load_presets`*, `open_presets_folder`, `save_custom_preset`*, `list_custom_presets`*, `delete_custom_preset`, `rename_custom_preset`, `import_custom_preset`, `export_custom_preset` | same | 57, 59, 60 |
| `scan_document`*, `apply_redactions`*, `cancel_job`*, `save_redacted_document`* | same | 20, 22, 61.3 |
| `create_recovery_file`*, `restore_document`*, `check_restore_match`, `upgrade_recovery_file`, `recovery_v4_writer_enabled` | same | 43, 44, 48.5 |
| `reconcile_document`, `ai_assisted_restore`, `rehydrate_document` (alias) | same | 45, 46 |
| `verify_redaction`* | same | 69 |
| `get_application_settings`*, `update_application_settings`* | same | 56 |
| `list_reference_lists`, `import_reference_list`, `clear_reference_list`, `get_match_evidence` | same | DEF-3, DEF-4 (IPC_SPEC) |
| `list_jobs`, `get_job_status` | same | D-119, D-121 (IPC_SPEC) |
| `inspect_preset_file`, `trust_preset_file`, `untrust_preset_hash`, `preview_rehydration` | same | D-126, D-129 (IPC_SPEC) |
| `read_original_docx`*, `build_redacted_preview`*, `render_redacted_page`* | same | D-150 (IPC_SPEC) |
| `set_manual_regions`*, `clear_manual_regions`*, `render_page_preview`* | same | D-143 (IPC_SPEC) |

These 51 commands are the whole IPC surface (TRD 1.4 §8, `lib.rs` `generate_handler!`). The 1.3 conceptual
commands (`generate_placeholders`, `import_ai_modified_document`,
`restore_ai_modified_document` and the rest) were never registered; TRD 1.4 §10
maps them to the shipped commands.

`src-tauri/tests/service_api.rs` drives the complete standard workflow — open,
set rules, scan, preview, redact reversibly, verify, restore, cancel — through
the service functions only, from outside the crate, with no Tauri runtime. The
AI-assisted workflow must receive equivalent service-level integration tests:
placeholder generation, sanitised export, import, reconciliation, conflict
resolution, restoration and restored-output verification.

## AI-assisted data flow

```text
Source document
      |
      v
Redaction review / entity selection
      |
      v
Placeholder Manager
  - generate unique placeholder
  - detect collisions
  - create entity and occurrence records
      |
      v
Format adapter: replace sensitive values with placeholders
      |
      +--> sanitised document
      |
      +--> encrypted .rcpt recovery container
              - recovery mode: AI-assisted reversible
              - placeholder mapping
              - original values and occurrence locations
              - original / sanitised document hashes
      |
      v
Independent verification of sanitised output
      |
      v
User manually provides sanitised document to external AI
      |
      v
User imports AI-modified document
      |
      v
Reconciliation Engine
  - validate recovery container and mode
  - extract supported document content
  - identify returned placeholders
  - classify exact / missing / unknown / altered / duplicated
  - produce reconciliation report
      |
      v
User conflict review
      |
      v
Restoration Engine
  - restore only approved, valid mappings
  - preserve supported non-sensitive AI modifications
  - write a separate restored document
      |
      v
Independent verification of restored output
```

## Placeholder model

A placeholder replaces a sensitive entity; it must never contain or reveal that
entity's original value.

- An **entity** is one selected sensitive value or logical identity.
- An **occurrence** is one location where that entity appears.
- Repeated occurrences of the same selected entity normally use the same
  placeholder.
- Different entities receive different placeholders, even when their original
  text is identical.
- Entity grouping is an explicit redaction-review or configuration decision;
  identical text must not automatically imply the same identity.

The default identifier shape is `RDT-CATEGORY-SEQUENCE`, for example
`RDT-PERSON-001`, `RDT-ORG-001` or `RDT-CURRENCY-001`. Prefix, separator,
sequence width and category labels are configurable, subject to collision
detection and validation.

`PlaceholderEntity`, `PlaceholderOccurrence` and `PlaceholderMapping` are
backend data models. The original value is sensitive recovery data: it remains
in the Rust backend and is serialised only into the authenticated encrypted
recovery payload. The frontend receives a sanitised `PlaceholderSummary` containing
at most the placeholder, category and occurrence count.

## Recovery and restoration

The `.rcpt` container remains encrypted, authenticated, versioned and
tamper-evident. AI-assisted recovery uses the existing cryptographic design:
AES-256-GCM, Argon2id and SHA-256; cryptographic primitives are not implemented
manually.

The recovery payload distinguishes:

- `standard` — a reversible fixed or blank job: exact restoration only.
- `rehydration_capable` — a reversible labelled job: exact restoration, and
  rehydration of a document that may have been modified externally.

There are only two redaction modes, `Reversible` and `Irreversible` (TRD 1.4
§38); the 1.3 `ai_assisted_reversible` mode is withdrawn.

### Strict restoration

Strict restoration retains its existing document-integrity contract:

1. Validate and authenticate the recovery container.
2. Decrypt the recovery payload.
3. Hash the supplied sanitised document.
4. Compare it with the recorded sanitised-document hash.
5. Reject restoration on mismatch, subject only to an explicitly documented and
   separately tested recovery policy.
6. Restore using the recorded recovery strategy.
7. Verify the reconstructed output.

Strict restoration must not silently accept a modified document.

### AI-assisted restoration

AI-assisted restoration must not treat the original sanitised-document hash as
an equality requirement. A returned document is expected to have changed
because the external AI tool may rewrite, reorder, reformat, delete or
duplicate content.

Instead, it:

1. Validates and authenticates the recovery container.
2. Validates the recovery mode, schema and document association.
3. Extracts supported content from the returned document.
4. Identifies expected and returned placeholders.
5. Reconciles the two sets.
6. Produces a reconciliation report before restoration.
7. Restores only valid, approved mappings.
8. Preserves supported non-sensitive AI modifications.
9. Writes a separate restored document.
10. Reopens and independently verifies that output.

The original source document and the imported AI-modified document must remain
unchanged; restoration produces a separate output file.

## Reconciliation engine

Reconciliation and restoration are separate operations. Reconciliation
classifies placeholders and produces a report; it does not restore sensitive
values.

| Status | Meaning | Automatic restoration |
|---|---|---|
| `ExactMatch` | Returned identifier exactly matches a mapping entry | Eligible, subject to occurrence and format validation |
| `Missing` | Mapping entry is absent from the returned document | No |
| `Unknown` | Returned identifier is not in the mapping | No |
| `Altered` | Returned identifier may be a modified expected identifier | No; requires explicit user confirmation |
| `DuplicateOccurrence` | Additional occurrence of a valid identifier | May be eligible when the identifier and location are valid |
| `Ambiguous` | More than one plausible association or insufficient evidence | No |
| `UnsupportedLocation` | Adapter cannot safely inspect or modify the location | No |

Exact matching is deterministic. Candidate matching for altered identifiers may
use prefix, category, sequence similarity, edit distance and non-sensitive
context, but it is advisory only: fuzzy matching must never independently
authorise restoration.

The frontend-facing reconciliation report contains identifiers, statuses,
occurrence counts, locations where supported, candidate identifiers and review
requirements. It must not contain original sensitive values.

## Format adapter contract

Every format adapter must support placeholder-aware operations in addition to
its existing parse, sanitise and verify responsibilities:

```rust
trait DocumentAdapter {
    fn detect(path: &Path) -> Result<bool, RedactifyError>;
    fn inspect(&mut self) -> Result<DocumentInspection, RedactifyError>;
    fn extract_content(&mut self) -> Result<Vec<ContentSegment>, RedactifyError>;
    fn apply_redactions(&mut self, redactions: ResolvedRedaction) -> Result<(), RedactifyError>;
    fn extract_placeholders(&mut self) -> Result<Vec<PlaceholderOccurrence>, RedactifyError>;
    fn restore_placeholders(&mut self, replacements: ApprovedPlaceholderReplacement) -> Result<(), RedactifyError>;
    fn sanitise_metadata(&mut self) -> Result<(), RedactifyError>;
    fn save(&self, destination: &Path) -> Result<(), RedactifyError>;
    fn verify(&mut self, rules: &[RedactionRule]) -> Result<VerificationReport, RedactifyError>;
}
```

This is a conceptual contract: existing adapters should be extended rather than
rewritten. Adapters must:

- preserve placeholder strings exactly during extraction and restoration;
- use format-aware structural locations rather than treating raw byte offsets
  as universally reliable;
- detect and report unsupported embedded objects, annotations, attachments,
  hidden content or other structures;
- validate output after replacement;
- avoid claiming complete restoration when unsupported content remains.

For images and scanned PDFs, placeholder recognition depends on locally
extracted OCR text. OCR confidence is retained; low-confidence recognition
requires review and must not be silently restored.

## Security boundary

The Rust backend remains authoritative for recovery authentication, placeholder
mapping, reconciliation, conflict validation, restoration and verification.

The React frontend must not:

- decrypt recovery containers or generate cryptographic keys;
- receive decrypted recovery mappings;
- store original sensitive values in persistent browser storage;
- perform placeholder-to-original-value replacement independently;
- supply original sensitive values as restoration instructions;
- access unrestricted filesystem paths or execute arbitrary commands;
- communicate automatically with an external AI service.

The external AI tool is outside Redactify's trust boundary. Redactify does not
upload documents, require an AI account or API key, or automatically transfer
the sanitised document. The user performs that transfer manually and is
responsible for reviewing the destination service's data-handling terms.

Placeholders reduce direct disclosure of selected values but do not guarantee
anonymity: surrounding context, metadata, document structure or unique facts
may still identify a person or organisation.

## Jobs and cancellation

There is no job manager or job-operation type (TRD 1.4 §21, DEF-8). Each
long command (`scan_document`, `apply_redactions`, `verify_redaction`,
`ai_assisted_restore`) takes a `jobId` and registers a `CancelToken` through
`commands::JobGuard`; `cancel_job` reaches it.

Long-running reconciliation and restoration must not block the UI thread.
Progress and cancellation remain available where safe. A cancelled restoration
must not leave a final output file that appears complete; temporary files must
be cleaned up.

Job state must be validated before user decisions are accepted. A stale
reconciliation result must not be applied to a different document or recovery
package.

## Errors and verification

AI-assisted errors are distinct from ordinary redaction errors:

| Error family | Examples | Required behaviour |
|---|---|---|
| Recovery | Invalid container, unsupported version, authentication failure, recovery/document association failure | Reject safely, stop processing, or warn/block restoration |
| Placeholder | Collision, invalid format, duplicate entity identifier, invalid mapping | Generate an alternative, request review, or reject the mapping |
| Reconciliation | Missing, unknown, altered, ambiguous or unsupported location | Report accurately; never silently restore |
| Restoration | Invalid decision, unresolved conflict, verification failure | Reject the decision, stop the affected replacement, or withhold full-success status |

Verification remains independent. After AI-assisted redaction, verification
confirms that expected placeholders are present and selected sensitive values
are absent from supported inspected content. After restoration, it reopens the
saved output and confirms that approved placeholders were replaced, unknown and
unresolved placeholders were not changed, the output is structurally valid, and
supported non-sensitive AI modifications remain.

Verification must not rely solely on the success of replacement operations.

## Operational flows

Verified against `src/App.tsx`, `src/components/*`, `src-tauri/src/commands/*` and
`src-tauri/src/engine/pipeline.rs` on 2026-12-02. The spec of record is `docs/REDACTIFY_TRD_1_4.md`.
Four charts: what unlocks each control, open/analyse/convert, recovery and restoration, and settings.

### Gating: what unlocks each control

Every button in the action bar has a precondition. This is the part the previous chart omitted.

```mermaid
flowchart LR
    Open["Open File<br/>(dialog, validate path, preview)"] --> Doc{{"Document open"}}
    Rules["Enable at least one rule<br/>(custom, preset, reference list)"] --> HasRule{{"Usable rule"}}
    Mode["Redaction mode"] --> Rev{"Reversible?"}
    Rev -- "yes" --> Pwd["Password valid + confirmed<br/>(min length, held in memory only)"]
    Rev -- "no (irreversible)" --> NoPwd["No password needed"]

    Doc --> CanA["Analyse Document enabled"]
    HasRule --> CanA
    Doc --> CanC["Convert File enabled"]
    HasRule --> CanC
    Pwd --> CanC
    NoPwd --> CanC

    CanC --> Out{{"Output written"}}
    Out --> CanSave["Save Recovery File enabled<br/>(reversible jobs)"]
    Out --> CanVer["Verify Redaction enabled"]
    CanVer --> Gate{"Verification verdict"}
    Gate -- "VERIFIED or VERIFIED_WITH_WARNINGS" --> CanExp["Export enabled"]
    Gate -- "not run" --> NoRun["Export disabled<br/>note: Run Verify Redaction before exporting."]
    Gate -- "FAILED" --> NoFail["Export disabled<br/>note: Verification failed, so Export is blocked.<br/>Review the verification report."]
```

A disabled Export or Verify Redaction always says why (GUI evaluation H1;
`exportBlockedReason` and `verifyBlockedReason` in `ActionBar.tsx`). The reason is the
button's `title`. After a conversion it is also shown as a visible note linked to Export with
`aria-describedby`. The reasons, in the order they are checked:

| State | Export reason | Verify Redaction reason |
|---|---|---|
| A job is running | Export is unavailable while a job is running. | Verification is unavailable while a job is running. |
| No output yet | Export is available after you convert a document. | Verify Redaction is available after you convert a document. |
| Verification failed | Verification failed, so Export is blocked. Review the verification report. | none |
| Verification not run | Run Verify Redaction before exporting. | none |
| VERIFIED or VERIFIED_WITH_WARNINGS | none (enabled) | none |

The visible note appears only after a conversion and only while no job is running; before any
output exists, and while busy, the reason is the button title alone.

Always available while idle: **Document Restoration**, **Settings**, theme toggle.
**Upgrade Recovery File** is disabled unless the build has the `recovery-v4` writer (RFV-07).
While a job runs, every action except **Cancel** is disabled.

### Open, analyse and convert

```mermaid
flowchart TD
    Start(["App starts"]) --> Init["initialise(): probe IPC bridge<br/>load settings.json, load presets"]
    Init -->|"bridge reachable"| Ready["Status: Engine Ready"]
    Init -->|"no bridge"| Unavail["Status: Engine unavailable"]

    Ready --> Pick["Open File: native dialog"]
    Pick --> Validate["open_document: validate path,<br/>detect type by content signature,<br/>clear reference lists"]
    Validate -->|"error"| Err["Error banner (code + message)<br/>Dismiss"]
    Validate -->|"ok"| Preview["Preview of source text<br/>values matched by active rules are masked (D-87)<br/>warnings: unsupported content, extension mismatch"]

    Preview --> Rules["Rules panel: custom, Auto-Detect candidates,<br/>PII / Financial / Saved presets, reference lists"]
    Rules -->|"rule change"| Preview

    Preview --> Analyse["Analyse Document<br/>scan_document (job id, cancellable)"]
    Analyse --> Matches["Matches, counts by category and page<br/>(no matched value is sent to the UI)"]

    Preview --> ConvertClick["Convert File"]
    ConvertClick --> Irrev{"Irreversible mode?"}
    Irrev -- "yes" --> Consent["Confirm dialog: cannot be reversed<br/>focus starts on Cancel"]
    Consent -- "Cancel" --> Preview
    Consent -- "Continue" --> Scan
    Irrev -- "no" --> Scan["scan_document first"]
    Scan --> Save["Save dialog: suggested name .redacted.ext"]
    Save -->|"cancelled"| Preview
    Save -->|"no file type"| ErrType["Error: MISSING_FILE_TYPE"]
    Save -->|"type differs from document"| Mismatch["Confirm: Save anyway?"]
    Mismatch -->|"cancel"| Preview
    Mismatch -->|"Save anyway"| Apply
    Save -->|"ok"| Apply["apply_redactions (RedactionRequest)"]

    Apply --> Pipe["run_pipeline<br/>extract, match, resolve overlaps, apply replacement,<br/>sanitise metadata, write, verify"]
    Pipe -->|"reversible"| Container["Recovery container .rcpt written beside the output<br/>(AES-256-GCM, Argon2id)"]
    Pipe -->|"cancelled"| Cancelled["No partial output left behind"]
    Pipe -->|"error"| Err
    Pipe --> Report["Output path + verification report<br/>password cleared from memory"]
    Container --> Report
    Report --> ShowOut["Preview switches to the redacted output<br/>AI hand-off panel if the job was reversible or labelled"]
    ShowOut --> Verdict{"Verdict"}
    Verdict -- "VERIFIED or WITH_WARNINGS" --> Export["Export: save dialog, copy output"]
    Verdict -- "FAILED" --> Blocked["Export blocked; read the report"]
    ShowOut --> Verify["Verify Redaction: re-open output,<br/>rescan, residual-risk warnings W1-W3"]
    Verify --> Verdict

    Err --> Preview
```

Progress comes from `job-progress` events (segments done / total). The bar is indeterminate until
a total is known. **Cancel** calls `cancel_job` with the job id; the pipeline checks the token
between stages.

### Recovery file and restoration

```mermaid
flowchart TD
    Save["Save Recovery File<br/>(needs an output from a reversible job)"] --> Pw1["Enter the job password"]
    Pw1 --> Copy["create_recovery_file:<br/>open the job container with the password,<br/>copy it byte for byte to the chosen path"]

    Rest["Document Restoration"] --> Pick["Choose recovery file + document to restore"]
    Pick --> Check["check_restore_match:<br/>document identity (hash) vs container"]
    Check -->|"match"| Pw2["Enter password"]
    Pw2 -->|"wrong password"| Fail["Error, nothing written"]
    Pw2 --> Exact["restore_document: exact restoration"]
    Check -->|"mismatch: document was edited,<br/>e.g. by an external AI tool"| Offer["Offer rehydration instead (TRD 44.2.1)"]
    Offer --> AI

    subgraph AI["AI-assisted rehydration (labelled mode, rated formats)"]
        direction TB
        Rec["reconcile_document:<br/>missing, unknown, altered, duplicated placeholders"] --> Prev["preview_rehydration:<br/>per-occurrence decisions"]
        Prev --> Appr{"User approves?"}
        Appr -- "no" --> Stop(["Nothing written"])
        Appr -- "yes" --> Reh["rehydrate_document / ai_assisted_restore:<br/>write a separate output and re-verify"]
    end

    Up["Upgrade Recovery File"] --> Up2["upgrade_recovery_file: write a new format 4 copy<br/>original kept (enabled only with recovery-v4)"]
```

Restoration formats: exact restoration for every format; rehydration for DOCX, TXT, Markdown, CSV,
JSON, HTML, PPTX and XLSX, with PDF handled by `pdf_rehydrate.rs` (PDFium) per D-138 (see the
`RATED_FORMATS` list in `RedactionPanel.tsx` and TRD §37.5).

### Settings

```mermaid
flowchart LR
    S["Settings dialog"] --> T["Theme: light, dark, system"]
    S --> M["Default mode and replacement tag"]
    S --> O["Default output folder<br/>(a suggestion; the save dialog still confirms)"]
    S --> F["Per-format search options: Markdown, JSON, HTML"]
    S --> X["OCR on or off, residual warnings and threshold, match evidence"]
    T --> P["update_application_settings -> settings.json<br/>in the OS config directory"]
    M --> P
    O --> P
    F --> P
    X --> P
    P --> Next["Applies to the next job (travels with each request)"]
```

## Why this shape

- **A bug fix benefits every interface.** The engine, adapters, verification
  and recovery code are shared; a new interface only translates requests.
- **Tests target the engine without the GUI.** Rust unit tests and service
  integration tests run headless; frontend component tests run in Vitest.
- **The GUI can change without touching document processing.** The Tauri
  wrappers are the only Tauri-coupled code.
- **A future API needs no second implementation.** It would own a `Session`,
  call `service::`, and add its own transport; the permission model transfers
  unchanged.
- **No network surface.** Nothing in the crate links an HTTP client; the only
  connection is the in-process Tauri IPC bridge.
- **Restoration safety is mode-specific.** Strict recovery keeps its hash
  equality requirement; AI-assisted recovery uses authenticated recovery
  association, reconciliation and explicit conflict resolution instead.

## Adding an interface later (CLI / local API)

1. Create the binary (or a second Tauri-free crate) that depends on
   `redactify_lib`.
2. Own a `service::Session` for the process, or per invocation for a CLI.
3. Map incoming requests onto the relevant request types and call the service
   functions; render typed results.
4. Do not reimplement matching, permissions, reconciliation, restoration or
   verification — the service already validates and enforces them.

A local API, when there is a concrete consumer, should be versioned, bound to
loopback only, and bounded in request and job size. Recovery mappings stay
in-process exactly as they are today: they hold original values and must never
leave the backend.

## Performance budget (priority 4)

Measured only after fidelity, maintainability and security hold. The standing
rules and where the code stands:

1. **No unnecessary conversions.** The PDF adapter rewrites content streams in
   place; nothing serialises to Markdown or re-parses for normalisation.
2. **No gratuitous copies.** Adapters clone page streams once per operation and
   write back once; buffers are not passed between processes.
3. **Streaming.** Large archives (DOCX/XLSX/PPTX) are read as ZIP members;
   streaming PDF content streams is possible but is not currently needed at the
   document sizes the tool targets.
4. **Bounded concurrency.** Jobs are tracked per id in `Session::jobs` with a
   `CancelToken`; a job cancels cooperatively between segments. Independent
   files could be processed in parallel later without changing the service
   contract.
5. **GUI responsiveness.** Long jobs run off the UI thread; the frontend
   polls and cancels through `cancel_job`. Reconciliation and AI-assisted
   restoration use the same job infrastructure.
6. **Per-format benchmarks.** Parsing, redaction, placeholder generation,
   reconciliation, restoration, rewriting, verification and recovery encryption
   can be measured separately behind the service functions. No benchmark
   harness exists yet; add one only with a concrete optimisation need.

Verification is deliberately independent: it re-opens the output. If it is ever
the slowest stage, optimise its implementation or parser reuse — never its
independence.
