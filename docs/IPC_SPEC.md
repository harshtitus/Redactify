# Redactify — IPC Specification

This document defines the Tauri commands available to the frontend, their request/response schemas, error conditions, and security considerations.

Every command is invoked through the Tauri IPC system and is subject to the capability grants defined in `src-tauri/capabilities/default.json`. The frontend receives no filesystem or network permissions; all paths are passed as strings and validated in the Rust core before any access occurs.

## Command Index

| Command | Purpose |
|---|---|
| `open_document` | Open a document and return its metadata |
| `choose_work_folder` | Show the native folder picker; the chosen folder becomes the only place paths may lie (D-179) |
| `get_work_folder` | The chosen work folder, or `null` before one is chosen (D-179) |
| `close_document` | Clear the currently open document |
| `analyse_document` | Alias for `open_document` (metadata without opening a session) |
| `get_document_preview` | Get a preview of the document's segments, detected values masked |
| `read_original_docx` | The open Word document's bytes, for the Original print preview (D-150) |
| `build_redacted_preview` | Redact into a temporary folder and hold the result for viewing (D-150) |
| `render_redacted_page` | One page of the held redacted result as a PNG (D-150) |
| `scan_candidates` | Propose candidate values for the user to add as rules (TRD 1.4 §3.3.1, §17) |
| `suggest_label` | Suggest a semantic label for an unlabelled rule (TRD 1.4 §13.1) |
| `validate_rule` | Validate a rule pattern without storing it |
| `add_rule` | Add a single rule to the active set |
| `set_rules` | Replace the entire active rule set |
| `list_rules` | List the currently registered rules |
| `load_presets` | Return the built-in presets as a JSON structure |
| `open_presets_folder` | Show the folder of the user's words files in the system's file manager (D-172) |
| `save_custom_preset` | Store a custom preset (name → rule list) |
| `list_custom_presets` | List the names of all custom presets |
| `delete_custom_preset` | Delete a custom preset (PRD FR-015) |
| `rename_custom_preset` | Rename a custom preset (PRD FR-015) |
| `import_custom_preset` | Import a custom preset from a JSON file (PRD FR-015) |
| `export_custom_preset` | Export a custom preset to a JSON file (PRD FR-015) |
| `scan_document` | Scan a document and report matches without writing output |
| `apply_redactions` | Apply redactions and write the redacted document (and optionally a recovery file) |
| `cancel_job` | Cancel an in-flight job: a scan, a redaction or a verification |
| `save_redacted_document` | Copy a redacted document to a user-chosen location |
| `create_recovery_file` | Create a recovery file for an already-redacted document |
| `restore_document` | Restore the original document from a redacted document and its recovery file |
| `check_restore_match` | Report whether a document matches its container exactly and whether the container is rehydration-capable |
| `upgrade_recovery_file` | Upgrade a recovery container to format 4 as a new file (refused while the format 4 writer is disabled) |
| `recovery_v4_writer_enabled` | Whether this build writes recovery format 4 (read-only capability query) |
| `get_application_settings` | Read the current application settings |
| `update_application_settings` | Persist application settings |
| `verify_redaction` | Re-open an exported document and re-run the active rules to verify nothing remains |
| `reconcile_document` | Reconcile a returned document against its rehydration-capable container |
| `preview_rehydration` | Masked approval preview of a returned document, grouped by category (TRD 1.4 §46.6, DEV-2) |
| `ai_assisted_restore` | Rehydrate a returned document with validated decisions |
| `rehydrate_document` | Alias of `ai_assisted_restore` (D-66) |
| `set_manual_regions` | Replace the drawn regions for a PDF or image (D-143) |
| `clear_manual_regions` | Empty the drawn regions for a document (D-143) |
| `render_page_preview` | Render one page as a PNG for drawing regions (D-143) |

The application registers exactly these 51 commands (`src-tauri/src/lib.rs`, `generate_handler!`; TRD 1.4 §8), counted from the code on 2027-01-01.

## Command Details

### open_document

- **Purpose**: Open a document and return its metadata (PRD FR-001, FR-003).
- **Request**: `{ path: string }`
- **Response**: `OpenDocument` struct:
  ```text
  {
    path: string,              // absolute path to the opened file
    filename: string,          // file name only
    file_type: string,         // format name (e.g., "PDF", "DOCX")
    file_size: u64,            // size in bytes
    segment_count: usize,      // number of segments (for multi-segment formats)
    page_count: u32,           // number of pages (for paged formats)
    warnings: string[]         // unsupported-content warnings from the adapter
  }
  ```
- **Errors**: 
  - `UNSUPPORTED_FILE_TYPE`
  - `INVALID_DOCUMENT`
  - `CORRUPTED_DOCUMENT`
  - `PATH_NOT_PERMITTED` (if the path is outside the authorised root; the shipped app never sets one, so this and every "within the authorised root" below is not in effect yet, see STATUS "Known faults" 9)
  - `IO_ERROR` (underlying filesystem error)
- **Permissions**: Requires that the path be within the root authorised via the file picker (or previously set root). The command itself does not add new permissions; it relies on the existing authorised root stored in the session.
- **Sensitive data crosses IPC?** No. The response contains only metadata and warnings; no original document text is included.
- **Cancellation**: No `cancel_job` token — TRD section 21 makes scanning, OCR, redaction analysis, large conversions and verification cancellable, not this command. The command runs on a background thread (`#[tauri::command(async)]`), so opening a large document does not block the UI (UI spec section 30).
- **Progress events**: None.

### close_document

- **Purpose**: Clear the currently open document (PRD FR-002). Recovery files are not deleted automatically.
- **Request**: `{}` (empty object)
- **Response**: `{}` (empty object on success)
- **Errors**: `COMMAND_NOT_PERMITTED` if the session state is not managed (should not happen in normal operation).
- **Permissions**: None beyond the session being managed.
- **Sensitive data crosses IPC?** No.
- **Cancellation**: N/A.
- **Progress events**: None.

### analyse_document

- **Purpose**: Alias for `open_document`; returns metadata without altering the session state (PRD FR-003).
- **Request**: `{ path: string }`
- **Response**: Same as `open_document`.
- **Errors**: Same as `open_document`.
- **Permissions**: Same as `open_document`.
- **Sensitive data crosses IPC?** No.
- **Cancellation**: No `cancel_job` token (TRD section 21); runs on a background thread (`#[tauri::command(async)]`) so it does not block the UI (UI spec section 30).
- **Progress events**: None.

### get_document_preview

- **Purpose**: Return the document's segments for the preview (PRD section 9.5).
- **Request**: `{ path: string | null }`. `null` previews the open document; a path previews that file (the redacted output after a job). The path is validated against the authorised root.
- **Response**: `DocumentPreview`:
  ```text
  {
    filename: string,
    segments: PreviewSegment[]   // { segment_id, segment_type, page, content, hidden: {start, end}[] }
  }
  ```
- **Errors**: `INVALID_DOCUMENT` if `path` is null and no document is open; path errors from `validate_path`.
- **Permissions**: Requires an open document, or a path under the authorised root.
- **Sensitive data crosses IPC?** **Partly** (D-87, DEV-28). For the open source document, every match of the active rules and every value held by `scan_candidates` is replaced by `•`, one per character; text nothing has detected is sent as it is. For any other path, `content` is the file's text as written, so a value a redaction missed stays visible. The frontend re-fetches the source preview when the rules change and after a scan.
- **Cancellation**: No `cancel_job` token (TRD section 21); runs on a background thread (`#[tauri::command(async)]`) so it does not block the UI (UI spec section 30).
- **Progress events**: None.

### read_original_docx

- **Purpose**: Draw the open Word document with its layout for Original (D-150).
- **Request**: none. No path: only the open document can be read.
- **Response**: `string`, the file's bytes in base64.
- **Errors**: `INVALID_DOCUMENT` if no document is open; `UNSUPPORTED_FILE_TYPE` if it is not a Word document.
- **Sensitive data crosses IPC?** **Yes, the whole original.** Requested only while Original is shown; dropped when the user leaves it; never logged or stored.
- **Cancellation**: None; runs on a background thread.
- **Progress events**: None.

### build_redacted_preview

- **Purpose**: Show what the export would write, before exporting (D-150).
- **Request**: `{ request: RedactionRequest }`, the export's request. Only the extension of `output_path` is used. The job runs in the request's own mode, so its tags and numbering match the export, but no password is used and no recovery file is written.
- **Response**: `{ generation: number, kind: "pages" | "docx" | "text", docx_base64: string | null, segments: PreviewSegment[] }`. `pages`: draw with `render_redacted_page`. Each build gets a new `generation`; a build that finishes after a newer one started does not replace the held result.
- **Errors**: as `apply_redactions`; `INVALID_RULE` with no enabled rule or box.
- **Sensitive data crosses IPC?** No more than the export writes. The result is held in memory until the next build or until a document opens or closes; the temporary folder is deleted.
- **Cancellation**: None; a result the interface no longer wants is ignored.
- **Progress events**: None.

### render_redacted_page

- **Purpose**: One page of the held redacted result as a PNG (D-150).
- **Request**: `{ generation: number, page: number, maxWidthPx: number }`, `generation` from `build_redacted_preview`.
- **Response**: `PagePreview`, as `render_page_preview`.
- **Errors**: `INVALID_DOCUMENT` if no result is held or it is from another build; as `render_page_preview` otherwise.
- **Sensitive data crosses IPC?** No.
- **Cancellation**: None.
- **Progress events**: None.

### validate_rule

- **Purpose**: Validate a rule pattern without storing it (PRD FR-008).
- **Request**: `RedactionRule` (the rule to validate)
- **Response**: `RuleValidation`:
  ```text
  {
    valid: boolean,
    error: string | null   // message if invalid
  }
  ```
- **Errors**: None; validation errors are returned in the `RuleValidation` object.
- **Permissions**: None.
- **Sensitive data crosses IPC?** Yes, the request contains the rule pattern and label. However, the pattern and label are not considered sensitive (they are user‑provided search terms). The command does not return any sensitive data.
- **Cancellation**: N/A.
- **Progress events**: None.

### add_rule

- **Purpose**: Add a single rule to the active set.
- **Request**: `RedactionRule`
- **Response**: `{ rule_ids: string[] }` – the list of all rule IDs after the addition.
- **Errors**:
  - `INVALID_RULE` if the pattern is empty, the label is invalid, or the pattern fails to compile (for regex rules).
  - `INVALID_RULE` if a rule with the same ID already exists (to preserve deterministic overlap resolution).
- **Permissions**: None.
- **Sensitive data crosses IPC?** Yes, the request contains the rule pattern and label (same notes as `validate_rule`).
- **Cancellation**: N/A.
- **Progress events**: None.

### set_rules

- **Purpose**: Replace the entire active rule set with the provided rules (PRD FR-005..FR-015).
- **Request**: `{ rules: RedactionRule[] }`
- **Response**: `{ rule_ids: string[] }` – the list of all rule IDs after the replacement.
- **Errors**:
  - `INVALID_RULE` if any rule in the set is invalid (pattern empty, invalid label, or fails to compile).
- **Permissions**: None.
- **Sensitive data crosses IPC?** Yes, the request contains the rule patterns and labels (same notes as above).
- **Cancellation**: N/A.
- **Progress events**: None.

### list_rules

- **Purpose**: Return the rules currently registered with the engine.
- **Request**: `{}` 
- **Response**: `{ rules: RedactionRule[] }` – the full list of active rules.
- **Errors**: None.
- **Permissions**: None.
- **Sensitive data crosses IPC?** No. The rules contain only user‑provided patterns and labels; no matched values or sensitive data.
- **Cancellation**: N/A.
- **Progress events**: None.

### load_presets

- **Purpose**: Return the built‑in presets as a JSON structure (PRD FR-011..FR-013).
- **Request**: `{}`
- **Response**: A JSON object where each key is a preset ID (`"pii"`, `"financial"`, `"credential"`) and the value is the preset definition (including `id`, `name`, `description`, `schema_version`, and `rules`). See `src-tauri/presets.rs::as_json()` for the exact shape.
  - D-144 additions: the top level carries `presets_folder` (the folder the user keeps their own word files in, created if missing). Each built-in preset carries `extra_words` (the number of the user's words merged in) and `extra_words_problem` (`null`, or a warning about that preset's file: its name, line, reason and how many saved words are used (D-146); it never repeats a word). A preset with words has extra rules `preset:<id>:extra-words-<n>` with `match_type: "regex"`, `label: "<ID>-TERM"` (or absent) and the preset's category. A preset rule may carry `match_type`; when it is absent the frontend uses `preset`.
- **Errors**: None.
- **Permissions**: None.
- **Sensitive data crosses IPC?** No. The presets contain only non‑sensitive patterns and labels.
- **Cancellation**: N/A.
- **Progress events**: None.

### open_presets_folder

- **Purpose**: Show the folder of the user's words files in the system's file manager (TRD §59.8, D-172). The folder is created if it is missing.
- **Request**: none. The frontend cannot name a folder.
- **Response**: none.
- **Errors**: `IO_ERROR` when the folder cannot be created or the file manager cannot be started.
- **Sensitive data crosses IPC?** No.

### save_custom_preset

- **Purpose**: Store a custom preset (name → rule list) (PRD FR-014).
- **Request**: `{ name: string, rules: RedactionRule[] }`
- **Response**: `{}` on success.
- **Errors**:
  - `INVALID_RULE` if the name matches a built‑in preset (protected presets cannot be modified).
  - `INVALID_RULE` if any rule in the list fails to compile.
- **Permissions**: None.
- **Sensitive data crosses IPC?** Yes, the request contains the rule patterns and labels (same notes as above).
- **Cancellation**: N/A.
- **Progress events**: None.

### list_custom_presets

- **Purpose**: List the names of all custom presets.
- **Request**: `{}`
- **Response**: `{ preset_names: string[] }`
- **Errors**: None.
- **Permissions**: None.
- **Sensitive data crosses IPC?** No.
- **Cancellation**: N/A.
- **Progress events**: None.

### delete_custom_preset

- **Purpose**: Delete a user-defined preset (PRD FR-015).
- **Request**: `{ name: string }`
- **Response**: `{}` on success.
- **Errors**:
  - `INVALID_RULE` if the name matches a built-in preset (protected presets cannot be deleted).
  - `INVALID_RULE` if no custom preset carries the name.
- **Permissions**: None (no plugin permission is involved; the command is registered in `invoke_handler`).
- **Sensitive data crosses IPC?** No: only the preset name.
- **Cancellation**: N/A.
- **Progress events**: None.

### rename_custom_preset

- **Purpose**: Rename a user-defined preset, keeping its rules (PRD FR-015).
- **Request**: `{ oldName: string, newName: string }`
- **Response**: `{}` on success.
- **Errors**:
  - `INVALID_RULE` if either name matches a built-in preset.
  - `INVALID_RULE` if the new name is empty or whitespace-only.
  - `INVALID_RULE` if no custom preset carries the old name, or the new name is already taken (a refused rename leaves the original untouched).
- **Permissions**: None.
- **Sensitive data crosses IPC?** No: only the two preset names.
- **Cancellation**: N/A.
- **Progress events**: None.

### import_custom_preset

- **Purpose**: Import a user-defined preset from a JSON file the user picked in the file dialog (PRD FR-015).
- **Request**: `{ path: string }`
- **Response**: the imported preset's name (`string`), which defaults to the file's stem when the file records none.
- **Errors**:
  - `PATH_NOT_PERMITTED` if the path carries a `.` or `..` component.
  - `INVALID_DOCUMENT` if the file is missing, is not a `.json` file, is not valid JSON, or carries no `rules` array.
  - `INVALID_RULE` if any imported rule fails to compile or carries an empty label (D-11), or the preset name matches a built-in preset.
- **Permissions**: None; the path is validated in Rust before it is read (PRD SEC-029). The frontend uses the already-granted `dialog:allow-open` to pick the file.
- **Sensitive data crosses IPC?** No: the file's rules never cross IPC; only the path does, and the response is the preset's name.
- **Cancellation**: N/A.
- **Progress events**: None.

### export_custom_preset

- **Purpose**: Write a user-defined preset to a JSON file the user chose in the save dialog (PRD FR-015).
- **Request**: `{ name: string, path: string }`
- **Response**: `{}` on success. The file holds `{ "schema": 1, "kind": "redactify-preset", "name": ..., "rules": RedactionRule[] }`.
- **Errors**:
  - `INVALID_RULE` if the name matches a built-in preset, or no custom preset carries the name.
  - `PATH_NOT_PERMITTED` if the path carries a `.` or `..` component or is a directory.
  - `IO_ERROR` if the file cannot be written.
- **Permissions**: None; the frontend uses the already-granted `dialog:allow-save` to choose the file.
- **Sensitive data crosses IPC?** No: the rules are read from the backend's own store; only the name and destination path cross IPC.
- **Cancellation**: N/A.
- **Progress events**: None.

### set_manual_regions

- **Purpose**: Hold the rectangles the user drew on a PDF or image (D-143, draft TRD amendment section 2.2 and 2.4).
- **Request**: `{ document_id: string, regions: Region[] }` where `Region = { page: number, x: number, y: number, width: number, height: number }`. `page` is 1-based; the other four are fractions of the page, origin top left.
- **Response**: `number`, the count of regions held.
- **Errors**: `InvalidRule` for a region that is not finite, is outside the page, has no area, names a page past the end, or when more than 500 are given; `UnsupportedFileType` when the document is not a PDF or an image. A refusal stores nothing.
- **Notes**: replaces the whole set for that document. Held in memory only.

### clear_manual_regions

- **Request**: `{ document_id: string }`. **Response**: `null`.

### render_page_preview

- **Purpose**: Return one page as a PNG so the user can draw on it (D-143, section 2.3).
- **Request**: `{ document_id: string, page: number, max_width_px: number }`; `max_width_px` is clamped to 200 through 2000.
- **Response**: `{ page, page_count, width_px, height_px, png_base64 }`.
- **Notes**: the image holds original content. It is sent only on this command, never logged, cached or written by the backend, and the frontend releases it when the drawing view closes.

### scan_document

- **Purpose**: Scan a document and report matches without writing any output (PRD FR-009).
- **Request**: `{ path: string, jobId: string }` (requires that the path be within the authorised root). `jobId` is the caller's handle for the job: the frontend names it *before* the call, so `cancel_job` can reach a scan that is still running. An id generated by the backend could not do this, because it arrives with the response, by which time there is nothing left to cancel.
- **Response**: `ScanResult`:
  ```text
  {
    job_id: string,            // the job id the caller supplied
    matches: MatchResult[],    // array of matches, each: {
                                 //   match_id: string,
                                 //   rule_id: string,
                                 //   location: { segment_id: string, byte_offset: usize, length: usize },
                                 //   replacement: string (empty for scan),
                                 //   confidence: f32 | null
                                 // }
    warnings: string[]         // unsupported-content warnings from the adapter
  }
  ```
- **Errors**:
  - `UNSUPPORTED_FILE_TYPE`
  - `INVALID_DOCUMENT`
  - `CORRUPTED_DOCUMENT`
  - `PATH_NOT_PERMITTED`
  - `IO_ERROR`
- **Permissions**: Requires that the path be within the authorised root.
- **Sensitive data crosses IPC?** No. The `MatchResult` does not contain the original matched text; it only contains location information and a confidence score. The `replacement` field is empty for a scan operation.
- **Cancellation**: Yes (TRD section 21). The command runs on a background thread and registers a token under the caller's `jobId` before it starts, so `cancel_job` reaches a scan that is still running; the scan is checked per segment and returns `CANCELLED`, writing nothing.
- **Progress events**: None.

### apply_redactions

- **Purpose**: Apply the active rules and write the redacted document (PRD section 8.1). Optionally creates a recovery file if the mode is `Reversible`.
- **Request**: `RedactionRequest` (see `src-tauri/src/commands/redaction.rs` for the full definition):
  ```text
  {
    document_id: string,      // path to the input document (must be within authorised root)
    mode: RedactionMode,      // "Fixed", "Labelled", or "Reversible"
    replacement_tag: string,  // used when `replacement_mode` is absent (legacy) or for Fixed mode
    output_path: string,      // where to write the redacted document
    password: string | null,  // required for Reversible mode; ignored otherwise
    ocr_enabled: boolean,     // the single OCR switch (TRD §46); a missing value means on
    format_options: FormatOptions,   // per‑format search overrides (optional)
    replacement_mode: ReplacementMode | null,  // if present, overrides `replacement_tag` and legacy behaviour
    placeholder_config: PlaceholderConfig | null  // reversible labelled jobs only (TRD 1.4 §40.2; non-default values are DEV-12); default when absent
  }
  ```
  Where `RedactionMode` is one of `"reversible"`, `"irreversible"` (the 1.3 `ai_assisted_reversible` mode is withdrawn; a reversible job with an explicit `labelled` mode is rehydration-capable, TRD 1.4 §38.3) and `ReplacementMode` is one of:
  - `Fixed { value: string }`
  - `Labelled` (uses the rule's `label` field)
  - `Blank { fill: char }` (a single Unicode code point, typically a space)
- **Response**: `RedactionResponse`:
  ```text
  {
    job_id: string,                // identifier for this job
    match_count: usize,            // number of matches that were replaced
    warning_count: usize,          // number of unsupported‑content warnings
    status: string,                // e.g., "Completed"
    verification: VerificationReport | null,  // optional, if verification was requested (see `verify_redaction`)
    placeholders: PlaceholderSummary[]        // rehydration-capable jobs only (TRD 1.4 §41.4); empty otherwise
  }
  ```
- **Errors**:
  - `UNSUPPORTED_FILE_TYPE`
  - `INVALID_DOCUMENT`
  - `CORRUPTED_DOCUMENT`
  - `PATH_NOT_PERMITTED`
  - `IO_ERROR`
  - `INVALID_RULE` (if the rule set is empty)
  - `ENCRYPTION_ERROR` (if Reversible mode is selected with an empty password)
- **Permissions**: Requires that `document_id` and `output_path` be within the authorised root.
- **Sensitive data crosses IPC?** No. The request contains only the paths (which are validated in Rust) and non‑sensitive rule‑related fields. The response contains no original matched values.
- **Cancellation**: Yes. The command runs on a background thread and registers a token under the caller's `jobId` before it starts, so `cancel_job` reaches a job that is still running; the job checks the token between stages and returns `CANCELLED` without leaving a partial output.
- **Progress events**: Not currently implemented; the job runs to completion or cancellation. (Future work could add progress reporting via a separate IPC mechanism or by extending the job status.)

### cancel_job

- **Purpose**: Cancel an in‑flight job (TRD section 21).
- **Request**: `{ jobId: string }`
- **Response**: `{ success: boolean }` – `true` if a job with that ID was found and cancelled, `false` otherwise.
- **Errors**: `COMMAND_NOT_PERMITTED` if the session state is not managed.
- **Permissions**: None beyond the session being managed.
- **Sensitive data crosses IPC?** No.
- **Cancellation**: N/A.
- **Progress events**: None.

### save_redacted_document

- **Purpose**: Copy a redacted document to a user‑chosen location (PRD FR-004).
- **Request**: `{ source: string, destination: string }`
- **Response**: `{ output_path: string }` – the absolute path to the copied file.
- **Errors**:
  - `INVALID_DOCUMENT` if source and destination are the same.
  - `PATH_NOT_PERMITTED` if either path is outside the authorised root.
  - `IO_ERROR` (underlying filesystem error).
- **Permissions**: Requires that both `source` and `destination` be within the authorised root.
- **Sensitive data crosses IPC?** No. The command only copies bytes; it does not interpret the file content.
- **Cancellation**: No `cancel_job` token (TRD section 21); runs on a background thread (`#[tauri::command(async)]`) so copying a large document does not block the UI (UI spec section 30).
- **Progress events**: None.

### create_recovery_file

- **Purpose**: "Save Recovery File": save a copy of the recovery container a reversible job wrote beside its output (`<output>.<ext>.rcpt`). TRD 1.4 §53, D-91: the session keeps no mapping, so the copy is the job's own container, byte for byte.
- **Request**: `{ redacted_path: string, recovery_path: string, password: string }`. The password must be the job's: it opens the job's container (the decrypted payload is dropped and its values wiped) before anything is written.
- **Response**: `string`: the absolute path of the copy.
- **Errors**:
  - `ENCRYPTION_ERROR` if the password is empty.
  - `AUTHENTICATION_FAILED` if the password does not open the job's container; nothing is written.
  - `INVALID_RECOVERY_FILE` if the job's container is missing or holds no redactions.
  - `PATH_NOT_PERMITTED` if either path is outside the authorised root.
  - `IO_ERROR` if the destination already exists (never overwritten) or the copy fails (a partial copy is removed).
- **Permissions**: Requires that both paths be within the authorised root.
- **Sensitive data crosses IPC?** No. The request carries the password (a `Secret`, zeroized on drop) and paths; the response is a path.
- **Cancellation**: No `cancel_job` token (TRD section 21); runs on a background thread (`#[tauri::command(async)]`) so it does not block the UI (UI spec section 30).
- **Progress events**: None.

### recovery_v4_writer_enabled

- **Purpose**: Tell the interface whether this build writes recovery format 4 (TRD 1.4 RFV-07, owner decision D-69), so the "Upgrade Recovery File" action is offered only where it can succeed.
- **Request**: none.
- **Response**: `boolean`. `false` in the default build, until the independent cryptographic review is recorded and the `recovery-v4` feature is enabled.
- **Errors**: none. Reads no file and holds no data.

### upgrade_recovery_file

- **Purpose**: Upgrade a recovery container to format 4 (suite RCS-1) as an explicit user action (TRD 1.4 section 48.5.5; owner decisions D-69, D-70). Writes a NEW container and keeps the original; never upgrades in place and never overwrites.
- **Request** (arguments):
  ```text
  {
    recovery_path: string,   // the existing .rcpt container (format 1, 2 or 3)
    output_path: string,     // where to write the format 4 container; must not exist
    password: string         // the container password
  }
  ```
- **Response**: `string`, the absolute path of the new container.
- **Behaviour**: authenticates and validates the source; writes to a temporary `.rcpt.partial` beside the destination; reads it back and checks semantic equivalence (document identity, redactions, recovery mode, mapping, job nonce); publishes with a rename. A migrated format 1 or 2 container records `rehydration.supported = false` with reason `legacy_container`.
- **Errors**:
  - `COMMAND_NOT_PERMITTED` while the format 4 writer is disabled (RFV-07): the default build, until the independent cryptographic review is recorded.
  - `PATH_NOT_PERMITTED` if a path is outside the authorised root.
  - `AUTHENTICATION_FAILED` for a wrong password or tampered container.
  - `INVALID_RECOVERY_FILE` if the source is malformed, or the destination exists or equals the source.
  - `IO_ERROR`

### restore_document

- **Purpose**: Restore the original document from a redacted document and its recovery file (PRD FR-008, TRD section 43).
- **Request**: `RestoreRequest`:
  ```text
  {
    redacted_path: string,   // path to the redacted document
    recovery_path: string,   // path to the .rcpt container
    password: string,        // password used to encrypt the recovery container
    output_path: string      // where to write the restored original
  }
  ```
- **Response**: `RestoreResponse`:
  ```text
  {
    restored_count: usize,   // number of redactions that were reversed
    output_path: string      // absolute path to the restored file
  }
  ```
- **Errors**:
  - `ENCRYPTION_ERROR` if the password is empty.
  - `PATH_NOT_PERMITTED` if any path is outside the authorised root.
  - `IO_ERROR`
  - `INVALID_RECOVERY_FILE` (if the container is malformed)
  - `AUTHENTICATION_FAILED` (wrong password or tampered container)
  - `RECOVERY_HASH_MISMATCH` (if the redacted document has changed since the recovery file was created)
- **Permissions**: Requires that all three paths (`redacted_path`, `recovery_path`, `output_path`) be within the authorised root.
- **Sensitive data crosses IPC?** No. The request contains the password (zeroed after use); the response contains only counts and paths. No original matched values are transmitted.
- **Cancellation**: No `cancel_job` token (TRD section 21); runs on a background thread (`#[tauri::command(async)]`) so restoring a large document does not block the UI (UI spec section 30).
- **Progress events**: None.

### get_application_settings

- **Purpose**: Read the current application settings (PRD FR-004).
- **Request**: `{}`
- **Response**: `ApplicationSettings`:
  ```text
  {
    settings: Settings,          // see `src-tauri/src/storage/` for the full type
    config_directory: string | null   // absolute path to the application config directory
  }
  ```
- **Errors**: None.
- **Permissions**: None.
- **Sensitive data crosses IPC?** No. The `Settings` type deliberately contains no passwords, keys, or document values (see `src-tauri/src/storage/`).
- **Cancellation**: N/A.
- **Progress events**: None.

### update_application_settings

- **Purpose**: Persist application settings (PRD section 10.2).
- **Request**: `{ settings: Settings }`
- **Response**: `{}` on success.
- **Errors**: None; however, the command invokes `validate_settings` which will return an `INVALID_RULE` error if the settings would weaken a security control (e.g., empty default redaction tag or unsupported schema version).
- **Permissions**: None.
- **Sensitive data crosses IPC?** No. The `settings` object contains no sensitive material.
- **Cancellation**: N/A.
- **Progress events**: None.

### verify_redaction

- **Purpose**: Re‑open an exported document and re‑run the active rules to verify that nothing remains (TRD section 57). A document is only reported as verified when the verification step finds no matches.
- **Request**: `{ path: string, jobId: string }` (path to the exported document; must be within the authorised root). `jobId` is the caller's handle, named before the call so the verification can be cancelled while it runs.
- **Response**: `VerificationReport`:
  ```text
  {
    passed: boolean,         // true if no matches were found
    residual_matches: MatchResult[],   // empty if passed is true
    // Note: the MatchResult here is the same as in scan_document, but the
    // replacement field is empty because we are only scanning.
  }
  ```
- **Errors**:
  - `UNSUPPORTED_FILE_TYPE`
  - `INVALID_DOCUMENT`
  - `CORRUPTED_DOCUMENT`
  - `PATH_NOT_PERMITTED`
  - `IO_ERROR`
- **Permissions**: Requires that `path` be within the authorised root.
- **Sensitive data crosses IPC?** No. The verification step scans the output and returns only location information for any residual matches; no original values are included.
- **Cancellation**: Yes (TRD section 21). The command runs on a background thread and registers a token under the caller's `jobId`, so `cancel_job` reaches a verification that is still running; it is checked between segments, between metadata fields and between container objects, and returns `CANCELLED`.
- **Progress events**: None.
### reconcile_document

- **Purpose**: Analyse a document returned by an external AI tool against a rehydration-capable recovery container and produce a reconciliation report, without restoring anything (TRD 1.3 §45; PRD FR-022).
- **Request**:
  ```text
  {
    request: {
      returned_path: string,   // the modified document the external tool returned
      recovery_path: string,   // the .rcpt container created with the sanitised document
      password: string         // the recovery password
    }
  }
  ```
- **Response**: `{ report: ReconciliationReport }` — counts plus one `PlaceholderReconciliationResult` per identifier, each with a status (`exact_match`, `missing`, `unknown`, `altered`, `duplicate_occurrence`, `ambiguous`, `unsupported_location`), occurrence counts, advisory candidates and a `requires_user_review` flag. The report never contains an original value (TRD 1.3 §45.9).
- **Errors**:
  - `AUTHENTICATION_FAILED` / `INVALID_RECOVERY_FILE` — the container did not authenticate or failed schema validation
  - `RECOVERY_MODE_MISMATCH` — the container is a standard one (format 1 or 2, or a format 3 fixed/blank job), not rehydration-capable
  - `RECOVERY_FORMAT_MISMATCH` — the returned document's format does not match the package
  - `UNSUPPORTED_FILE_TYPE`, `PATH_NOT_PERMITTED`
- **Cancellation**: No (analysis is read-only and fast).
- **Sensitive data crosses IPC?** No.

### ai_assisted_restore

- **Purpose**: Restore approved placeholders into a document an external AI tool modified, writing a separate output (TRD 1.3 §46; PRD FR-023 to FR-025).
- **Request**:
  ```text
  {
    request: {
      returned_path: string,
      recovery_path: string,
      password: string,
      output_path: string,          // the restored document; must differ from `returned_path`
      decisions: [                  // one per reviewed placeholder; placeholders only, never values
        { placeholder: string, candidate: string | null, decision: ConflictDecision }
      ],
      approval: {                   // TRD 1.4 §46.6 (DEV-2). Absent = nothing approved = nothing restored
        categories: string[],           // categories (rule labels) whose tags may be restored
        high_risk_categories: string[], // separate approval for each high-risk category; each must be in `categories`
        marked_high_risk: string[]      // categories the user marked high-risk in this review
        excluded_placeholders?: string[] // token-group approval (D-95): placeholders unticked inside an approved category
      }
    },
    jobId: string                   // names the cancellation token (TRD 1.3 §46.4)
  }
  ```
  Where `ConflictDecision` is one of `confirm_association`, `reject_association`, `leave_unresolved`, `exclude_from_restoration`.
- **Response**: `{ report: RestorationReport, output_path: string }` — the report carries the status (`complete`, `complete_with_warnings`, `partial`, `failed`; `cancelled` is defined but not yet produced, TRD 1.4 DEV-20), counts per PRD FR-025, the verification verdict and a record of every decision. When nothing was approved, no output is written and the report says so.
- **Approval (DEV-2)**: an exact, extra or confirmed-altered tag is restored only when its category is in `approval.categories`, and, for a high-risk category (fixed table or `marked_high_risk`), also in `approval.high_risk_categories`. Restorable tags left unapproved are counted in `report.unapproved_entities`.
- **Eligibility and token groups (D-95)**: a category in `restoration::INELIGIBLE_LABELS` (PASSWORD, API-KEY, TOKEN, SECRET, PRIVATE-KEY, CONNECTION-STRING) is never restored, approved or not, and is counted in `ineligible_entities`; `preview_rehydration` marks its group `eligible: false` and masks its values fully. A placeholder in `excluded_placeholders` stays a tag and is counted in `excluded_entities`; one the mapping does not hold is refused with `INVALID_RESTORATION_REQUEST`. The report's `extra_occurrences` lists every tag found more often than recorded (`{ placeholder, expected, actual }`).
- **Errors**:
  - As `reconcile_document`, plus `INVALID_RESTORATION_REQUEST` (a decision names an unknown placeholder, repeats one, invents a candidate, or confirms an ambiguous association; or an approval names a category the mapping lacks, or approves a high-risk category that is not itself approved) and `PATH_NOT_PERMITTED` (the output equals the returned document).
- **Cancellation**: Yes (TRD 1.3 §46.4). The command registers a job-scoped token under the caller's `jobId`, so `cancel_job` reaches a running restoration; it is checked between segments, and a cancelled run writes nothing — the inputs are untouched.
- **Sensitive data crosses IPC?** No. The restored values go only into the output document.

### scan_candidates

- **Purpose**: Propose candidate values in the open document for the user to review and add as rules (TRD 1.4 §3.3.1, §17).
- **Request**: `{ options: { min_score: number, kinds: CandidateKind[], max_results: number } }`
- **Response**: `CandidateDto[]`: `{ index, rule_id, kind, score, count, reasons, suggested_label, group, value_length, variant_count, excerpts }`. `rule_id` is a sealed id `candidate-<scan>-<index>`; `excerpts` holds up to 3 windows of 40 characters each side, with every candidate value and variant replaced by `•`, one per character.
- **Sensitive data crosses IPC?** **No candidate value** (D-86, DEV-1). The backend keeps each value in `Session.candidate_values` until the app exits. The text around a value in an excerpt is the document's own text, as `get_document_preview` sends it (DEV-28).
- **Sealed rules**: a ticked candidate is sent to `validate_rule`, `add_rule`, `set_rules` or `save_custom_preset` with `id = rule_id` (the rule store may add `-<n>`) and an empty `pattern`; the backend fills the pattern in, and refuses an unknown sealed id with `INVALID_RULE`. `list_rules` returns the pattern blank again. A saved custom preset stores the value on disk and returns it when presets are loaded.
- **Cancellation**: No.

### suggest_label

- **Purpose**: Derive a semantic label for a rule pattern (TRD 1.4 §13.1).
- **Request**: `{ pattern: string, context: string }`
- **Response**: `string | null`; one of the eleven labels of TRD 1.4 §13.1, or null when no stage decides.
- **Sensitive data crosses IPC?** The pattern and context are supplied by the frontend; nothing new is returned.

### check_restore_match

- **Purpose**: Before restoration, report whether the document matches its container exactly and whether the container supports rehydration (TRD 1.4 §6.3, §44.2.1).
- **Request**: `{ redactedPath: string, recoveryPath: string, password: string }`
- **Response**: `{ matches: boolean, rehydration_capable: boolean }`
- **Errors**: `AUTHENTICATION_FAILED`, `INVALID_RECOVERY_FILE`, `PATH_NOT_PERMITTED`.
- **Sensitive data crosses IPC?** No.

### preview_rehydration

- **Purpose**: Build the approval preview for a returned document (TRD 1.4 §46.6 items 1 and 5; DEV-2, D-85). Read-only; nothing is written.
- **Request**: `{ request: { returned_path: string, recovery_path: string, password: string } }` (same as `reconcile_document`).
- **Response**: `{ preview: { groups: [{ category, high_risk, placeholders: [{ placeholder, status, expected_occurrences, actual_occurrences, masked_value, value_length, excerpts }] }], reconciliation: ReconciliationReport } }`.
  `masked_value` is the first character of the value followed by one `•` per remaining character (owner decision D-85); `excerpts` are at most 3 windows of up to 40 characters on each side of the tag, taken from the returned document. `high_risk` follows the fixed table `restoration::HIGH_RISK_LABELS`.
- **Errors**: as `reconcile_document`, plus `REHYDRATION_FORMAT_NOT_SUPPORTED`.
- **Sensitive data crosses IPC?** The first character and the length of each value only (D-85). No other part of a value.
- **Cancellation**: No.

### rehydrate_document

- **Purpose**: The CONOPS-named alias of `ai_assisted_restore`; identical request, response, errors and cancellation (D-66).

## Reference lists and match evidence (DEF-3, DEF-4, D-115)

### import_reference_list

- **Purpose**: Import a job-scoped reference list (TRD 1.4 §10.1, §59.6; D-B A).
- **Request**: `{ request: { path: string, label: string } }`. `path` is a plain `.txt` (one value per line) or `.csv` (first column, quotes honoured) file; no `..`. `label` is upper-cased; letters, digits and hyphens, at most 32 characters, and must not print any value.
- **Response**: `{ name, label, count }`. Never the values.
- **Errors**: `INVALID_DOCUMENT` (no document open, wrong file type, empty list), `RESOURCE_LIMIT_EXCEEDED` (file over 64 MiB, more than 100,000 values, a value over 512 characters), `INVALID_RULE` (bad or disclosing label), `PATH_NOT_PERMITTED`.
- **Sensitive data crosses IPC?** Inbound path only. The values are read in Rust, held in `Session.reference_lists` for the open document, cleared when a document opens or closes, never written or logged. Each value becomes a literal rule `reference:<name>:<position>` in scans, jobs, verification and the source-preview mask.

### clear_reference_list

- **Request**: `{ name: string }`. **Response**: the remaining `{ name, label, count }[]`.

### list_reference_lists

- **Request**: `{}`. **Response**: `{ name, label, count }[]`.

### get_match_evidence

- **Purpose**: Supporting evidence for one match of the last `scan_document` (TRD 1.4 §17.1).
- **Request**: `{ matchId: string }`. **Response**: `MatchEvidence { match_id, rule_id, pattern_kind, pattern, validator, validator_passed, context_excerpt, ocr_confidence }`.
- **Sensitive data crosses IPC?** No value. A literal or phrase rule's pattern is withheld (`pattern: null`, it is the value); the excerpt is at most 40 characters each side with every match in the segment replaced by `•`. Evidence is replaced by each scan and cleared when a document opens or closes. The interface asks only when the `show_match_evidence` setting is on.
- **Errors**: `INVALID_RULE` if the match id is not from the last scan.

`scan_document` matches now also carry `preset_id`, `category`, `rule_version`, `confidence_band` (`high` ≥ 0.90, `medium` ≥ 0.75, `low`) and `confidence_kind` (`rule` or `validator`); a preset rule with a validator takes 0.95 when it passes and 0.75 when it fails.

## Jobs, diagnostics and candidate options (D-119, D-121, D-123, D-124)

| Command | Request | Response |
|---|---|---|
| `get_job_status` | `{ job_id }` | `JobStatus` or `null` |
| `list_jobs` | none | `JobStatus[]`: running jobs and the last 32 finished |

`JobStatus` is `{ job_id, operation: "scan" \| "redact" \| "verify" \| "restore", state: "running" \| "completed" \| "failed" \| "cancelled", done, total }`. `done` and `total` count segments; `total` is 0 while unknown. The backend emits the event `job-progress` with a `JobStatus` at most once per percent and when a job ends. No document content is carried.

Error payloads gain an optional `diagnostic` (a TRD §68 identifier such as `REC-003`). `PlaceholderReconciliationResult`, `ReconciliationReport` and `RestorationReport` gain an optional `diagnostic` (RCN-001 to RCN-005, REC-004, RST-003).

`scan_candidates` options gain `keyword_window` (default 4, at most 12, 0 off), `extra_keywords` (at most 100, each at most 64 characters) and `name_sequences` (default false). Candidates gain the kind `address` (label `ADDRESS`) and the reasons `keyword-window`, `street-address` and `name-sequence`.

## Preset trust pins and per-occurrence restore (D-126, D-129)

| Command | Request | Response |
|---|---|---|
| `inspect_preset_file` | `{ path }` | `{ sha256, trusted }` |
| `trust_preset_file` | `{ path }` | `{ sha256, trusted: true }` |
| `untrust_preset_hash` | `{ sha256 }` | none |

`RestorationApproval` gains `excluded_occurrences: { placeholder, index }[]`, the document-order index of an occurrence kept as a tag.
