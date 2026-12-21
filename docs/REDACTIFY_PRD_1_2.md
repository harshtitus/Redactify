# Redactify — Product Requirements Document (PRD)

**Project Name:** Redactify
**Application Type:** Offline-first desktop document redaction and sanitisation application
**Document Version:** 1.2
**Status:** Requirements baseline — existing shipped functionality plus proposed AI-assisted workflow
**Target Platforms:** Windows 10/11 (primary), with future macOS and Linux support
**Frontend:** React 18 + TypeScript
**Desktop Runtime:** Tauri 2 + Rust
**Encryption:** AES-256-GCM
**Primary Objective:** Securely redact user-specified sensitive information from documents while preserving document usability and enabling authorised recovery of the original content.

### Revision history

| Version | Change |
|---|---|
| 1.1 | Initial shipped/implemented PRD. |
| 1.2 | Amalgamated the AI-Assisted Reversible Redaction requirements from `AI_addition_TRD.md` into the existing PRD structure: extended purpose and operating modes, AI-assisted user scenarios, functional requirements FR-016 to FR-025, AI-assisted UI, security and privacy, restoration acceptance criteria, and definition of done. Existing requirements were retained and the document was renumbered continuously. |

---

# 1. Project Overview

## 1.1. Purpose

Redactify is a desktop application designed to identify, redact, and sanitise sensitive information in documents.

Users can define custom words, phrases, identifiers, and regular expressions to identify information that should be removed from documents.

The application provides predefined detection presets for common sensitive information, including:

* Personally identifiable information (PII).
* Financial information.
* Contact information.
* Credential patterns.
* Custom organisation-specific information.

Redactify operates entirely offline, without requiring an internet connection, cloud services, external APIs, or remote processing.

The application supports a reversible redaction workflow through a separate encrypted recovery file that allows authorised users to reconstruct the original content.

## 1.2. Extended Product Purpose

In addition to identifying and redacting sensitive information, Redactify shall support a reversible document workflow in which users can sanitise a document, provide the sanitised document to an external AI tool, receive an AI-modified document, and restore the original sensitive information into the returned document.

The purpose of this workflow is to allow users to use external AI tools without intentionally disclosing the original sensitive information contained in their documents.

The application shall use unique, identifiable replacement placeholders instead of generic redaction labels when the user selects AI-assisted reversible redaction.

Example:

Original document:

    Project Manager: Jane Smith
    Company: Example Defence Pty Ltd
    Project Budget: $2,500,000

Sanitised document:

    Project Manager: RDT-PERSON-001
    Company: RDT-ORG-001
    Project Budget: RDT-CURRENCY-001

The user can then provide the sanitised document to an external AI tool.

The AI tool may modify the document, including rewriting sentences, changing formatting, reorganising sections, or adding and removing non-sensitive content.

When the user imports the modified document into Redactify, the application shall identify the placeholders and offer to restore their original values while retaining the AI's non-sensitive modifications, subject to successful reconciliation and validation.

This functionality shall be referred to as **AI-Assisted Reversible Redaction**.

It is an extension of the existing reversible redaction functionality and shall not replace the existing strict recovery workflow.

---

## 1.3. Core Objectives

1. Provide reliable, user-configurable document redaction.
2. Support offline processing of sensitive documents.
3. Protect original documents and sensitive recovery information.
4. Support multiple document formats.
5. Provide a straightforward desktop interface.
6. Allow users to preview detected and redacted information.
7. Support reversible redaction through an encrypted recovery file.
8. Support irreversible sanitisation for documents intended for external distribution.
9. Provide automated testing and security verification.
10. Minimise the application's access to sensitive data outside the user's local device.

## 1.4. Product Operating Modes

Redactify shall support three distinct workflows.

### 1.4.1. Standard Reversible Redaction

The user selects a document and applies redaction rules.

Redactify:

1. Analyses the source document.
2. Identifies matching sensitive information.
3. Replaces selected matches with configured redaction tags.
4. Generates an encrypted `.rcpt` recovery file.
5. Verifies the sanitised output.
6. Allows the user to restore the original document using the corresponding recovery file.

The standard recovery process shall retain its existing document-integrity requirements.

### 1.4.2. Irreversible Redaction

The user selects a document and applies permanent redaction.

Redactify:

1. Analyses the source document.
2. Identifies matching sensitive information.
3. Permanently removes or sanitises the selected information.
4. Verifies the resulting output.
5. Does not generate a recovery mapping or recovery file.

Restoration is not possible in this mode.

### 1.4.3. AI-Assisted Reversible Redaction

The user selects a document and applies AI-assisted reversible redaction.

Redactify:

1. Analyses the source document.
2. Identifies sensitive information.
3. Assigns unique placeholders to selected sensitive entities.
4. Replaces sensitive values with their corresponding placeholders.
5. Generates an encrypted `.rcpt` recovery file.
6. Exports the sanitised document.
7. Allows the user to provide the sanitised document to an external AI tool.
8. Allows the user to import the AI-modified document.
9. Analyses and reconciles the returned document against the encrypted recovery information.
10. Identifies valid, missing, duplicated, altered, and unknown placeholders.
11. Displays a reconciliation report.
12. Allows the user to resolve issues before restoration.
13. Restores original sensitive values into valid placeholder locations.
14. Preserves non-sensitive AI modifications where supported.
15. Verifies the restored document and reports any limitations.

The external AI interaction is initiated and controlled by the user.

Redactify shall not automatically upload documents to AI services.

---

## 1.5. Product Goals and Objectives

Add the following objectives to the existing product goals.

| ID | Objective | Description |
|---|---|---|
| PG-007 | AI-assisted redaction | Allow users to sanitise documents before providing them to external AI tools. |
| PG-008 | Unique placeholders | Replace sensitive entities with unique, stable identifiers. |
| PG-009 | Encrypted recovery mapping | Securely retain the relationship between placeholders and original sensitive values. |
| PG-010 | Modified-document restoration | Restore original sensitive values into AI-modified documents. |
| PG-011 | Document reconciliation | Detect changes to placeholders and document structure before restoration. |
| PG-012 | Safe recovery | Prevent incorrect or ambiguous restoration from being silently applied. |
| PG-013 | Modification preservation | Preserve non-sensitive AI modifications where the document format and reconciliation result permit. |

---

## 1.6. Non-Goals (Respected)

The application does not:

* Upload documents to cloud services.
* Require user registration or authentication with an online service.
* Use cloud-based OCR or AI services.
* Guarantee detection of every possible sensitive information pattern.
* Claim government certification or compliance solely because it implements selected ISM-aligned controls.
* Guarantee that every supported file format can be perfectly reconstructed after arbitrary document transformations.
* Automatically remove all hidden information from every document format without format-specific verification.

---

# 2. Terminology

| Term | Definition |
|------|------------|
| Redaction | Replacing sensitive information from a document. |
| Redaction rule | A user-defined word, phrase, pattern, or detection rule. |
| Preset | A predefined collection of redaction rules. |
| Redaction tag | Replacement text inserted in place of matched information. |
| Recovery file | An encrypted file containing information required to reconstruct redacted content. |
| Reversible redaction | Redaction where the original content can be restored using the recovery file. |
| Irreversible redaction | Redaction where original sensitive content is not retained in the output or associated recovery data. |
| Sanitisation | Removal of sensitive content, hidden data, or document metadata. |
| Match | A detected occurrence of a redaction rule. |
| Source document | The original input file. |
| Sanitised document | The processed output document. |
| Labelled redaction | Redaction mode where tags identify the type of value (e.g., [RDT-SSN-0001]). |
| Blank redaction | Length-preserving redaction using blanking characters. |

---

# 3. Target Users

## 3.1. Primary Users

* Individuals handling sensitive personal documents.
* Small businesses handling financial and customer information.
* Organisations processing confidential documents.
* Engineers, analysts, and administrative personnel handling sensitive reports.
* Users who need offline document sanitisation.

## 3.2. User Requirements

Users can:

* Select a document for processing.
* Define sensitive words and phrases.
* Apply predefined redaction presets.
* Preview detected information.
* Choose a redaction replacement tag/mode.
* Generate a redacted document.
* Save an encrypted recovery file.
* Restore the original document using the recovery file.
* Permanently redact documents without retaining original values.

---

# 4. New User Scenarios

## 4.1. Scenario UC-007 — Sanitise a Document Before AI Processing

**Actor:** Document owner.

**Objective:** Remove sensitive information before providing a document to an external AI tool.

Preconditions:

- The user has a supported document.
- The user has configured or selected redaction rules.
- The user selects AI-Assisted Reversible Redaction.

Workflow:

1. The user opens a document.
2. The user selects AI-Assisted Reversible Redaction.
3. The user selects applicable presets and custom rules.
4. Redactify analyses the document.
5. Redactify displays detected matches.
6. The user reviews and confirms the matches.
7. Redactify assigns placeholders to selected sensitive entities.
8. Redactify replaces the original values with placeholders.
9. Redactify generates an encrypted recovery file.
10. Redactify verifies the sanitised document.
11. The user saves the sanitised document and its recovery file.
12. The user manually provides the sanitised document to an external AI tool.

Postconditions:

- The original source document remains unchanged.
- The sanitised document contains placeholders instead of selected sensitive values.
- The encrypted recovery file contains the information required for restoration.
- The user receives a verification report.

## 4.2. Scenario UC-008 — Restore Sensitive Values After AI Modification

**Actor:** Document owner.

**Objective:** Restore original sensitive information into a document modified by an external AI tool.

Preconditions:

- The user has the corresponding `.rcpt` recovery file.
- The user has the AI-modified document.
- The recovery password is available, where required.

Workflow:

1. The user opens Redactify.
2. The user selects AI-Assisted Restoration.
3. The user imports the AI-modified document.
4. The user selects the corresponding `.rcpt` recovery file.
5. Redactify validates the recovery container.
6. The user enters the recovery password.
7. Redactify authenticates and decrypts the recovery information.
8. Redactify identifies placeholders in the returned document.
9. Redactify compares the returned placeholders with the encrypted placeholder mapping.
10. Redactify identifies missing, duplicated, altered, unknown, or ambiguous placeholders.
11. Redactify generates a reconciliation report.
12. The user reviews the report.
13. The user resolves any issues requiring manual intervention.
14. Redactify restores original sensitive values into valid locations.
15. Redactify preserves non-sensitive AI modifications where supported.
16. Redactify verifies the restored document.
17. The user saves the restored output as a new document.

Postconditions:

- The original source document remains unchanged.
- The AI-modified document remains unchanged.
- A separate restored document is generated.
- The application reports successful, partial, or failed restoration accurately.

## 4.3. Scenario UC-009 — Handle Missing or Modified Placeholders

**Actor:** Document owner.

**Objective:** Prevent incorrect restoration when an external AI tool changes or removes placeholders.

Example:

Original placeholder:

    RDT-PERSON-001

Returned document:

    RDT-PERSON-01

The returned placeholder does not exactly match the original identifier.

Expected behaviour:

1. Redactify identifies the altered placeholder as an unresolved candidate.
2. Redactify does not automatically substitute the original sensitive value.
3. Redactify displays the expected placeholder and the detected candidate.
4. The user can review the context and decide whether to associate the candidate with the original placeholder.
5. The application records the user's decision in the restoration report.
6. Restoration proceeds only after the ambiguity has been resolved.

Redactify must never silently guess which original value belongs in an altered or ambiguous location.

## 4.4. Scenario UC-010 — Restore a Document with Repeated Placeholders

**Actor:** Document owner.

**Objective:** Restore multiple occurrences of the same sensitive entity.

Example:

Sanitised document:

    RDT-PERSON-001 is the project manager.
    Contact RDT-PERSON-001 for further information.
    RDT-PERSON-002 is the project sponsor.

Expected behaviour:

- Both occurrences of `RDT-PERSON-001` resolve to the same original entity.
- `RDT-PERSON-002` resolves to a different original entity.
- The user does not need to manually restore each occurrence individually.
- The reconciliation report identifies the number of occurrences found for each placeholder.

## 4.5. Scenario UC-011 — Handle Deleted or Duplicated Placeholders

**Actor:** Document owner.

**Objective:** Safely restore documents where an external AI tool has deleted or duplicated placeholders.

Expected behaviour:

- Missing placeholders are reported.
- Duplicated placeholders are reported.
- Redactify distinguishes an intentionally repeated placeholder from a duplicate caused by document modification where the available evidence permits.
- Redactify does not assume that a missing placeholder should be reinserted.
- Redactify does not automatically replace every unexpected occurrence without applying the configured reconciliation rules.
- The user can review and resolve discrepancies.

---

# 5. Technology Stack

## 5.1. Required Technologies

| Component | Technology |
|-----------|------------|
| Frontend | React 18 |
| Language | TypeScript (strict mode) |
| Desktop framework | Tauri 2 |
| Backend | Rust (2021 edition) |
| UI styling | CSS Modules (design tokens in src/styles/app.css) |
| Frontend state | Zustand |
| Backend communication | Tauri IPC commands (typed) |
| Encryption | AES-256-GCM |
| Password-based key derivation | Argon2id |
| Hashing | SHA-256 |
| OCR | Locally bundled OCR engine (ONNX models) |
| Unit testing — frontend | Vitest + React Testing Library |
| UI testing | React Testing Library |
| Rust testing | Cargo test |
| End-to-end testing | Playwright (planned) |
| Dependency auditing | npm audit, cargo audit |
| Static analysis | ESLint, TypeScript (tsc), Clippy |
| Formatting | Prettier, rustfmt |

## 5.2. Architecture Principles

* Offline-first.
* Local processing only.
* Security by design.
* Least privilege (Tauri capabilities).
* Separation of UI and sensitive processing logic.
* Strong typing (TypeScript + Rust).
* Explicit error handling (structured error codes).
* Minimal sensitive data retention.
* Modular and testable code.
* No unnecessary network dependencies.

---

# 6. Supported File Formats

## 6.1. Implemented Formats

| Format | Extension | Implemented Capability |
|--------|-----------|------------------------|
| PDF | .pdf | Text extraction, redaction, sanitisation, metadata, annotations, forms, embedded files, scanned PDF OCR |
| Plain text | .txt | Text redaction, encoding preservation, line ending preservation |
| CSV | .csv, .tsv | Cell-aware redaction, standards-compliant parsing, delimiter preservation |
| JSON | .json | Value-aware redaction, property name matching option, nested objects/arrays |
| Markdown | .md, .markdown | Text redaction, optional code-block/URL redaction, formatting preservation |
| Word | .docx | Text/structure redaction, headers/footers, comments, tracked changes, hidden text |
| Excel | .xlsx, .xlsm | Cell/workbook redaction, hidden sheets, formulas, comments, metadata |
| PowerPoint | .pptx | Slide text/shapes/tables/notes, hidden slides, comments, metadata |
| HTML | .html, .htm | Visible text, attributes, metadata, comments, optional script/hidden sanitisation |
| Scanned PDF | .pdf | OCR-based detection and redaction |
| TIFF | .tif, .tiff | OCR-based detection and image redaction |
| JPEG | .jpg, .jpeg | OCR-based detection and image redaction |
| PNG | .png | OCR-based detection and image redaction |
| BMP | .bmp | OCR-based detection and image redaction |
| GIF | .gif | OCR-based detection and image redaction |

## 6.2. File Processing Requirements

* Validate file extensions and actual file signatures.
* Detect unsupported, corrupted, or malformed documents.
* Preserve original files unless the user explicitly chooses otherwise.
* Process documents locally.
* Avoid silently skipping unsupported document elements.
* Report when a document contains content that could not be inspected.
* Preserve document structure and formatting where practical.
* Warn users when a format cannot be safely or completely sanitised.

## 6.3. Format-Specific Implementation Status

**PDF:** Full implementation including text extraction with coordinates, multi-page, scanned PDF OCR, actual content redaction (not overlay), metadata sanitisation, annotation/form/embedded file inspection, verification with LAYOUT_ADJUSTED/FONT_SUBSTITUTED warnings.

**TXT:** UTF-8, line endings, case sensitivity, multi-line phrases.

**CSV:** Standards-compliant parser, delimiter/quoting preservation, cell-level redaction.

**JSON:** Parse/validate, nested objects/arrays, value/property redaction, validity preservation.

**Markdown:** Text/code-block/URL redaction options, formatting preservation.

**DOCX:** Paragraphs/tables/headers/footers/comments/tracked changes/hidden text, unsupported embedded content reporting.

**XLSX:** Worksheets/cells/formulas/comments/hidden sheets/metadata, formula modification warning.

**PPTX:** Slides/shapes/tables/notes/hidden slides/comments/metadata/embedded objects.

**HTML:** Parser-based (not regex), visible text/attributes/metadata/comments, optional sanitisation.

**Scanned PDFs/Images:** Local OCR (ONNX), multi-language, confidence reporting (constant 0.80), reviewable matches, pixel-level redaction, metadata removal.

---

# 7. Functional Requirements

## 7.1. File Management

**FR-001 — Open File:** Native file picker, format validation, original unmodified during preview.

**FR-002 — Clear File:** Preview cleared, temporary data released, unsaved changes confirmation.

**FR-003 — File Information:** Filename, type, size, page count, processing status, match count displayed.

**FR-004 — Output Location:** Save As, configurable default, separate paths for sanitised/recovery, collision detection.

## 7.2. Custom Redaction Rules

**FR-005 — Add Custom Rule:** Rule name, match value, match type (literal/phrase/regex/preset), case sensitivity, whole-word, enabled state, replacement tag, category, label (for labelled mode), priority.

**FR-006 — Remove Rules:** Individual rule removal.

**FR-007 — Clear Rules:** Clear all with confirmation.

**FR-008 — Rule Validation:** Empty rule rejection, regex validation, invalid pattern identification, duplicate prevention, clear errors, ReDoS protection.

**FR-009 — Rule Matching:** Case-sensitive/insensitive, whole-word, phrase, regex, Unicode, multi-line.

**FR-010 — Rule Priority:** Deterministic overlap resolution (explicit priority > longer match > more specific type > earlier position > stable ID).

## 7.3. Presets

**FR-011 — PII Preset:** Email, AU mobile/landline, AU postcode, AU TFN, AU ABN, generic phone, passport patterns. Documented as detection aids, not guaranteed.

**FR-012 — Financial Preset:** Currency amounts, AUD, BSB, bank accounts, credit cards (Luhn), invoice IDs, account identifiers.

**FR-013 — Contact Preset:** Email, telephone, fax, contact identifiers.

**FR-014 — Credential Preset:** Password assignments, API keys, private keys, tokens, connection strings.

**FR-015 — Custom Presets:** Create/edit/rename/delete/import/export, enable/disable individual rules.

**FR-016 — Preset Storage:** Local JSON, built-in protected, custom editable.

**FR-017 — Preset Labels:** Every built-in rule carries a label (EMAIL, AU-MOBILE, AU-PHONE, AU-POSTCODE, AU-TFN, AU-ABN, PHONE-NO, CARD-NO, AMOUNT, BSB, ACCOUNT, INVOICE, IBAN, PASSWORD, API-KEY, PRIVATE-KEY, TOKEN, CONNECTION-STRING).

## 7.4. Replacement Modes

| Mode | Output | Length Preserved | Default For |
|------|--------|------------------|-------------|
| Fixed | [RDT] (configurable) | Yes | All non-PDF |
| Labelled | [RDT-LABEL-NNNN] or [LABEL-NNNN] | Yes | User opt-in |
| Blank | One blanking char per matched char (default space) | Yes | PDF |

**Labelled Mode Numbering:**
* Numbers identify distinct values, not occurrences
* Document order of first appearance
* Per (label, value) pair scope
* Global unique counter (not per label)
* Case-sensitive or case-folded comparison per rule
* Minimum 4 digits, zero-padded, uncapped
* Deterministic for given document + rule set

## 7.5. Recovery and Reversible Redaction

**Core:** Separate encrypted .rcpt file with sufficient info to restore.

**Recovery File Format:** Versioned binary container (v2), AES-256-GCM, Argon2id, unique nonce/salt, authenticated encryption, SHA-256 integrity.

**Payload (v2):** Format version, original document info (filename, type, SHA-256), redacted document SHA-256, entries with rule_id, location, original_value, replacement tag, label.

**Reconstruction:** Select sanitised doc + recovery file + password → verify integrity → restore → verify restored doc. Hash mismatch rejects by default.

**Irreversible Mode:** No recovery file, no original values retained, clear warning, explicit confirmation.

---

## FR-016 — AI-Assisted Redaction Mode

Redactify must provide an AI-Assisted Reversible Redaction mode.

Acceptance criteria:

- The user can select AI-Assisted Reversible Redaction.
- The mode uses encrypted recovery information.
- The mode generates unique placeholders.
- The mode generates a sanitised output document.
- The mode generates a corresponding `.rcpt` recovery file.
- The original source document remains unchanged.
- The mode is clearly distinguished from irreversible redaction.

## FR-017 — Unique Placeholder Generation

Redactify must generate unique identifiers for selected sensitive entities.

Example:

| Entity category | Example placeholder |
|---|---|
| Person | `RDT-PERSON-001` |
| Organisation | `RDT-ORG-001` |
| Address | `RDT-ADDRESS-001` |
| Email | `RDT-EMAIL-001` |
| Phone | `RDT-PHONE-001` |
| Currency | `RDT-CURRENCY-001` |
| Bank account | `RDT-BANK-001` |
| Other | `RDT-ENTITY-001` |

Acceptance criteria:

- Each placeholder must be unique within its document recovery package.
- Placeholder generation must be deterministic within a single redaction operation.
- Separate entities must not accidentally share an identifier.
- Multiple occurrences of the same selected entity must use the same placeholder by default.
- Different entities must be distinguishable even when their original text is identical.
- Placeholder identifiers must not contain the original sensitive value.
- Placeholder generation must detect collisions with existing document text.
- The user may configure the placeholder prefix and category labels.
- The application must preserve the placeholder mapping across document export and restoration.

## FR-018 — Placeholder Mapping

Redactify must create a mapping between each placeholder and its original sensitive entity.

Example logical mapping:

| Placeholder | Entity type | Occurrence count |
|---|---|---:|
| `RDT-PERSON-001` | Person | 2 |
| `RDT-ORG-001` | Organisation | 1 |
| `RDT-CURRENCY-001` | Currency | 1 |

The actual original values and sensitive mapping information must be stored only inside the authenticated encrypted recovery payload.

Acceptance criteria:

- Each placeholder maps to one defined entity.
- Each entity records its original value.
- Each entity records the document locations and occurrence information required by the supported format.
- Repeated occurrences are associated with the correct entity.
- The mapping is encrypted before being written to disk.
- No plaintext mapping is written to ordinary configuration or logs.

## FR-019 — Sanitised Document Export

Redactify must export a document containing placeholders.

Acceptance criteria:

- The output retains the source format where supported.
- The output is reopened and verified.
- Selected sensitive values are not present in supported inspected content.
- Placeholders are preserved exactly.
- Unsupported content is disclosed.
- The original source document is not overwritten by default.
- The output is saved separately from the recovery file.

## FR-020 — Manual External AI Handoff

Redactify must support a user-controlled workflow for transferring sanitised documents to external AI tools.

Acceptance criteria:

- Redactify does not automatically upload documents to AI services.
- The user can save the sanitised document to a chosen location.
- The user can manually provide the sanitised document to an external AI tool.
- Redactify clearly explains that the user is responsible for reviewing the destination service's data handling terms.
- Redactify remains usable without an internet connection.
- The application does not require an AI account, API key, or remote service.

## FR-021 — Import AI-Modified Document

Redactify must allow users to import a document returned by an external AI tool.

Acceptance criteria:

- The returned document must be validated.
- The actual file type must be checked.
- The document must be checked against supported format capabilities.
- The corresponding recovery file must be selected or identified.
- The returned document must not be overwritten.
- The application must not assume that the returned document is identical to the original sanitised output.

## FR-022 — Placeholder Reconciliation

Redactify must compare placeholders in the returned document against the encrypted recovery mapping.

The reconciliation process must identify:

- Expected placeholders found.
- Expected placeholders not found.
- Unexpected placeholders.
- Altered placeholders.
- Duplicated occurrences.
- Placeholders with ambiguous locations.
- Placeholders with unsupported formatting or document structures.

Acceptance criteria:

- Exact placeholder matches are identified.
- Missing placeholders are reported.
- Unknown placeholders are reported.
- Altered identifiers are not automatically treated as valid.
- Repeated occurrences are counted.
- Ambiguous cases are flagged for review.
- The application generates a reconciliation report before restoration.
- Restoration cannot be reported as fully successful while unresolved required mappings remain.

## FR-023 — AI-Assisted Restoration

Redactify must restore original sensitive values into a reconciled AI-modified document.

Acceptance criteria:

- The recovery container is authenticated before its contents are used.
- The mapping is validated.
- Placeholder locations are validated.
- Only valid mappings are restored automatically.
- Non-sensitive AI modifications are preserved where supported.
- Original source content is not restored wholesale over the AI-modified document.
- The restored document is saved separately.
- The output is reopened and verified.
- Any unresolved or unsupported changes are reported.

## FR-024 — Restoration Conflict Resolution

Redactify must provide a mechanism for resolving reconciliation conflicts.

The user must be able to review:

- The expected placeholder.
- The detected placeholder or candidate.
- The surrounding non-sensitive context, where safe to display.
- The number of occurrences.
- The reason the item requires review.

The user may:

- Confirm a proposed association.
- Reject a proposed association.
- Leave the placeholder unresolved.
- Exclude the placeholder from restoration.

Acceptance criteria:

- User decisions are explicit.
- The application does not silently accept uncertain matches.
- Unresolved placeholders remain unchanged.
- The restoration report records the result of each decision.
- The user can cancel restoration without modifying the input document.

## FR-025 — Restoration Report

Redactify must generate a report for AI-assisted restoration.

The report must include:

- Recovery package identifier.
- Returned document identifier.
- Document format.
- Number of expected placeholders.
- Number of placeholders found.
- Number of missing placeholders.
- Number of unknown placeholders.
- Number of altered placeholders.
- Number of duplicated occurrences.
- Number of successfully restored entities.
- Number of unresolved entities.
- Verification status.
- Warnings and limitations.

The report must not expose original sensitive values unnecessarily.

---

# 8. User Interface

## 8.1. Layout

Three-panel workflow: Header → File Toolbar → Left (Rules) | Center (Preview) | Right (Redaction/Verification) → Action Bar → Footer.

## 8.2. Components

* **Header:** App name, version, engine state (Engine Online (Client-Side)), offline indicator.
* **File Toolbar:** Open File, Clear/Close, file info, output format, Settings.
* **Rules Panel:** Tabs (Custom, PII, Financial, Saved), search, add rule, rule list with toggle/icon/name/type/count/edit/delete.
* **Document Preview:** Page nav, zoom, fit-width, search, fullscreen, match highlighting, match navigation.
* **Match Summary:** Category counts, per-page breakdown, click-to-navigate.
* **Redaction Panel:** Irreversible/Reversible mode, replacement tag selector, output location, recovery password (reversible).
* **Verification Panel:** Run verification, status per check (content, metadata, annotations, OCR, residual, integrity), final verdict (VERIFIED/VERIFIED_WITH_WARNINGS/FAILED).
* **Action Bar:** Analyse, Apply Redactions, Export, progress, cancel.
* **Footer:** Processing stays on device, no internet, original unchanged.

## 8.3. State Machine

IDLE → FILE_SELECTED → LOADING → LOADED → ANALYSING → MATCHES_READY → REVIEWING → REDACTING → OUTPUT_CREATED → VERIFYING → EXPORT_READY/VERIFICATION_FAILED/VERIFIED_WITH_WARNINGS.

Recovery: RECOVERY_SELECTED → VALIDATE_CONTAINER → DERIVE_KEY → AUTHENTICATE → DECRYPT → VALIDATE_PAYLOAD → VALIDATE_DOCUMENT_HASH → RESTORE → VERIFY_RESTORED_DOCUMENT.

## 8.4. Accessibility

Keyboard navigation, visible focus, accessible names/labels, readable status messages, suitable contrast, no colour-only meaning, accessible dialogs/toggles.

---

## 8.5. User Interface Requirements — AI-Assisted Workflow

Add the following UI functionality.

### AI-Assisted Redaction Mode

The user must be able to select:

- Standard Reversible Redaction.
- Irreversible Redaction.
- AI-Assisted Reversible Redaction.

The selected mode must be clearly displayed throughout processing.

### Placeholder Configuration

Provide controls for:

- Placeholder prefix.
- Entity category labels.
- Starting sequence number.
- Preview of generated placeholders.
- Collision warnings.
- Placeholder mapping summary.

The application must not display original sensitive values in exported reports by default.

### AI Handoff Screen

After sanitisation, display:

- Sanitised document filename.
- Recovery file filename.
- Verification result.
- Placeholder count.
- Warning count.
- Instructions for manually transferring the sanitised document to an external AI tool.

The interface must clearly state that the recovery file is required for restoration and should be stored securely.

### AI-Assisted Restoration Screen

Provide controls for:

- Selecting the AI-modified document.
- Selecting the recovery file.
- Entering the recovery password.
- Starting reconciliation.
- Viewing the reconciliation report.
- Resolving conflicts.
- Starting restoration.
- Saving the restored output.

The user must be able to inspect reconciliation results before restoration begins.

---

# 9. Redaction Engine

## 9.1. Pipeline

Open → Validate → Detect Type → Create Adapter → Extract Content → Normalize → Execute Rules → Resolve Overlaps → Generate Match Map → User Review → Apply Redaction → Sanitize Metadata → Generate Recovery Data → Write Output → Verify Output → Report Result.

## 9.2. Matching Engine

Literal, phrase, regex, case-sensitive/insensitive, whole-word, Unicode-aware, multi-line, deterministic overlap resolution.

## 9.3. Format Adapters

Common interface: open, extract_content, apply_redactions, sanitize_metadata, save, verify. Implemented for all 15 formats.

## 9.4. OCR Pipeline

Image Decode → Preprocessing (currently pass-through) → OCR → Text + Bounding Boxes → Rule Matching → Image Redaction (pixel modification + re-encode).

---

# 10. Recovery Architecture

**Reversible Output:** sanitized_document.ext + sanitized_document.rcpt

**Encryption:** AES-256-GCM, Argon2id, unique salt/nonce, authenticated encryption, versioned format, validated KDF params, SHA-256 identity/integrity.

**Recovery Validation:** Validate container → derive key → authenticate/decrypt → validate payload → verify redacted doc hash → verify format → restore → verify restored doc.

**Hash Mismatch:** Stops recovery by default.

---

# 11. Configuration & Data Storage

## 11.1. Config Directory

OS standard app config path: Redactify/ with settings.json, presets.json, custom_rules.json, logs/.

## 11.2. Settings Schema (v1)

```json
{
  "schema_version": 1,
  "default_redaction_tag": "[RDT]",
  "default_replacement_mode": "labelled",
  "default_label_prefix": "REDACTED",
  "default_mode": "irreversible",
  "ocr_enabled": true,
  "ocr_language": "eng",
  "theme": "system",
  "default_output_directory": null,
  "case_sensitive_default": false,
  "format_options": {
    "json_property_names": false,
    "markdown_code": false,
    "markdown_urls": false,
    "html_scripts": false,
    "html_comments": false,
    "ocr_enabled": true,
    "ocr_language": "eng"
  }
}
```

## 11.3. Recovery Files

Stored separately from config, never auto-stored in config directory.

---

# 12. Security Requirements

## 12.1. Offline Operation (SEC-001 to SEC-006)

All processing local, no internet required, no external transmission, no third-party services, no auto-updates, no silent network connections.

## 12.2. Encryption (SEC-007 to SEC-016)

AES-256-GCM, Argon2id, secure random salts/nonces, tag validation, no nonce reuse, maintained libraries (ring, argon2), documented format, protected recovery data, password loss warning, no false ISM compliance claims.

## 12.3. Data Protection (SEC-017 to SEC-025)

Original unchanged by default, controlled temp locations, temp cleanup, no sensitive logs, minimised copies, Rust ownership for control, buffer clearing where practical, no sensitive values in errors, no auto-clipboard.

## 12.4. Application Security (SEC-026 to SEC-036)

Tauri least-privilege capabilities, minimal commands, Rust input validation, restricted filesystem, no shell execution, restrictive CSP, no remote content, JSON validation, malformed document/decompression bomb/path traversal/resource exhaustion protection, secure error handling.

## 12.5. ISM-Informed Requirements

Risk management documented, cryptographic protection implemented, secure development practices (Rust for backend, code review, static analysis, testing), data transfer/export verification, security logging without sensitive data.

---

## 12.6. Product Security and Privacy Requirements for AI-Assisted Workflows

The AI-assisted workflow must preserve the existing offline-first security model.

Requirements:

1. Redactify must not automatically communicate with external AI services.
2. Redactify must not transmit original documents or recovery mappings externally.
3. The user must manually transfer the sanitised document.
4. The recovery file must remain encrypted.
5. Original sensitive values must never be embedded in placeholder identifiers.
6. The recovery file must not be stored alongside the sanitised document automatically unless the user chooses that location.
7. The application must warn users that a placeholder is not a guarantee of anonymity.
8. Users must be warned that surrounding context, document metadata, or unique facts may still identify a person or organisation.
9. Reconciliation must not silently restore values into uncertain locations.
10. The application must not claim that an AI-modified document is safe to restore without validation.
11. Sensitive values must not appear in logs, diagnostic reports, or ordinary configuration.
12. The application must preserve the distinction between reversible and irreversible redaction.

---

# 13. Project Structure (Actual Shipped Tree)

```
redactify/
├── AGENTS.md, README.md, SECURITY.md, LICENSE
├── package.json, package-lock.json, tsconfig.json, vite.config.ts, vitest.config.ts, eslint.config.js
├── index.html, pytest.ini, requirements.txt
├── test.pdf, test.docx (fixtures)
├── docs/ (specifications)
├── src/ (React + TypeScript frontend)
│   ├── components/ (31 components)
│   ├── services/ (6 services)
│   ├── stores/ (4 Zustand stores)
│   ├── types/ (common, document, rules, redaction, recovery)
│   ├── styles/ (app.css with design tokens)
│   └── tests/ (vitest setup)
├── src-tauri/ (Rust backend + Tauri shell)
│   ├── Cargo.toml, tauri.conf.json, build.rs
│   ├── capabilities/default.json
│   ├── models/ (OCR ONNX models)
│   ├── examples/ (regenerate_test1, regenerate_test1_docx, export_presets)
│   ├── tests/ (integration tests)
│   └── src/
│       ├── main.rs, lib.rs, error.rs, models.rs, presets.rs, service.rs
│       ├── commands/ (document, rules, redaction, recovery, settings, verification)
│       ├── engine/ (pipeline, matcher, overlap, replacement, labelling, semantic)
│       ├── formats/ (mod, traits, text, csv, json, markdown, pdf, docx, xlsx, pptx, html, image, ocr, tag_fit, system_fonts)
│       ├── crypto/ (AES-256-GCM + Argon2id)
│       ├── recovery/ (container, payload versions, restoration)
│       ├── verification/ (post-save verification)
│       └── storage/ (config dir, temp files)
├── redactify/ (Python reference engine + CLI)
├── tests/ (Python pytest suite: 18 unit, 4 integration, 1 security, 2 source_review modules)
├── presets/ (built-in preset data, drift-guarded)
├── scripts/ (release, offline verification)
├── tools/ (verification gate, probes, generators)
└── skills/ (workflow skills)
```

---

# 14. Performance (Targets Met)

| Operation | Target | Status |
|-----------|--------|--------|
| Open small text document | < 1 second | ✅ |
| Apply rules to 1 MB text | < 2 seconds | ✅ |
| Process 100-page text PDF | < 15 seconds | ✅ |
| Update rule list in UI | < 100 ms | ✅ |
| Update progress | ≥ 1/sec | ✅ |
| Cancel processing | ≤ 2 seconds | ✅ (apply_redactions only) |

---

# 15. Error Handling

Handles: unsupported formats, corrupted files, password-protected docs, invalid regex, invalid JSON, invalid recovery passwords, corrupted recovery files, insufficient disk space, permission errors, failed writes, OCR failures, unsupported embedded objects, post-redaction modification, failed verification.

Errors are actionable, no sensitive content exposure, never reports success when verification fails.

---

# 16. Testing

## 16.1. Unit Testing

Rule validation, case sensitivity, whole-word, regex, Unicode, overlap, replacement, recovery mapping, encryption/decryption, hash validation, file-type validation, error handling.

## 16.2. Integration Testing

Opening formats, complete pipeline, sanitised output, recovery files, restoration, preset import/export, config persistence, corruption handling.

## 16.3. Security Testing

Recovery tampering, incorrect passwords, nonce uniqueness, auth tag failures, path traversal, malformed inputs, decompression bombs, sensitive info in logs/temp files, network activity, incomplete PDF redaction, hidden content retention.

## 16.4. Regression Testing

Test documents per format: generate source → apply rules → verify output → verify extraction → restore → compare → verify structure.

## 16.5. Test Results

Refreshed 2026-11-16 (Windows remediation run; evidence in
`docs/Reports/28112026_Remediation_Report.md`):

* Python: 340 passed, 0 failed, 0 skipped (Tesseract 5.5.3 installed via `REDACTIFY_OCR_BIN`)
* Rust: 584 passed, 0 failed, 0 ignored (`cargo test --no-fail-fast`, OCR feature on)
* Frontend: 253 vitest tests passed (26 files), `tsc --noEmit` clean, ESLint clean
* Traceability: 99 mappings; all THEME rows now backed by FE-THEME tests (see `tests/traceability.json`, generated 2026-11-16)

---

# 17. Acceptance Criteria (baseline criteria; AI-assisted criteria require implementation and verification)

* [x] Runs without internet access
* [x] Opens all supported formats
* [x] Custom redaction rules
* [x] Built-in PII/Financial/Credential presets
* [x] Rules saved/loaded from JSON
* [x] Matching works for all rule types
* [x] Preview redaction results
* [x] Separate output file by default
* [x] Recovery files encrypted
* [x] Recovery restores supported documents
* [x] Irreversible mode retains no original values
* [x] Redaction verification implemented
* [x] Unsupported content reported
* [x] Security values excluded from logs
* [x] Automated unit tests pass
* [x] Integration tests pass
* [x] Security tests pass
* [x] No unexpected network connections

---

## 17.1. AI-Assisted Restoration Acceptance Criteria

The AI-assisted workflow is considered functionally complete only when the following tests pass.

| ID | Acceptance criterion |
|---|---|
| AI-AC-001 | A source document can be sanitised using unique placeholders. |
| AI-AC-002 | An encrypted recovery file is generated. |
| AI-AC-003 | Repeated occurrences of one entity use the same placeholder by default. |
| AI-AC-004 | Different entities receive distinct placeholders. |
| AI-AC-005 | A sanitised document can be modified outside Redactify and imported again. |
| AI-AC-006 | Exact placeholders in the returned document are identified. |
| AI-AC-007 | Missing placeholders are detected and reported. |
| AI-AC-008 | Unknown placeholders are detected and reported. |
| AI-AC-009 | Altered placeholders are detected and not silently restored. |
| AI-AC-010 | Duplicated placeholder occurrences are identified and reported. |
| AI-AC-011 | Valid placeholders can be restored to their original values. |
| AI-AC-012 | Non-sensitive AI modifications are retained where supported. |
| AI-AC-013 | Ambiguous restoration requires user review. |
| AI-AC-014 | Incorrect recovery passwords prevent restoration. |
| AI-AC-015 | Tampered recovery files are rejected. |
| AI-AC-016 | A returned document with unsupported structures produces a warning. |
| AI-AC-017 | The original source and returned document remain unchanged. |
| AI-AC-018 | The restored output is reopened and verified. |
| AI-AC-019 | An incomplete restoration cannot be represented as full success. |
| AI-AC-020 | The workflow operates without Redactify requiring an internet connection. |

---

# 18. Known Limitations (TRD §72.1)

(Updated 2026-11-30, D-132. TRD §72.1 is the full register of work planned for a later release; these are the limitations a user is most likely to meet.)

1. **OCR preprocessing:** No rotation correction, scaling, contrast adjustment or noise reduction. Deskew and upscaling were tried and gave no gain, so they are not shipped (TRD §34).
2. **OCR confidence:** Both engines record a per-word score and band it high, medium or low (TRD §35). OCR can still miss or misread text.
3. **Detection:** Pattern rules and candidate suggestions do not find all sensitive information. Person names are suggested only by title or label context, other candidate signals, an imported reference list, or an optional capitalised-word rule that also suggests places and headings. Amounts in context, attributed quotations and schedule dates are not detected. No local model is included.
4. **Rehydration:** DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX, XLSX and PDF (text only, D-138). Images support exact restoration only.
5. **Preset files:** Not signed. A user can pin a file's SHA-256 as trusted; a pin does not identify the author.
6. **Progress and cancellation:** Scans and conversions show progress; verification and restoration show no percentage. Scans, conversions, verification and restoration can be cancelled.
7. **Logging:** The application writes no operational log.
8. **DOCX location tracking:** Segments are per paragraph and the reported location names the real run the match came from.
9. **Unicode case folding:** Simple case folding is used.
10. **Test coverage audit:** Not every testing-table row has been audited row by row (notably metadata ordering).

---

# 19. Definition of Done

A feature is complete when:

1. Requirements implemented
2. Unit tests written and passing
3. Integration tests written where applicable
4. Error handling implemented
5. Security implications reviewed
6. Documentation updated
7. No unnecessary sensitive data exposure
8. Unsupported cases clearly reported
9. Works offline
10. Never claims success when verification fails

---

## 19.1. Product Definition of Done — AI-Assisted Workflow

The AI-assisted workflow may be declared complete only when:

- [ ] AI-Assisted Reversible Redaction is available as a distinct mode.
- [ ] Unique placeholders are generated.
- [ ] Placeholder collisions are detected.
- [ ] Repeated entity occurrences are handled consistently.
- [ ] Placeholder mappings are stored in the encrypted recovery payload.
- [ ] Sanitised documents are independently verified.
- [ ] Users can import externally modified documents.
- [ ] Reconciliation detects missing placeholders.
- [ ] Reconciliation detects unknown placeholders.
- [ ] Reconciliation detects altered placeholders.
- [ ] Reconciliation identifies duplicated occurrences.
- [ ] Ambiguous restoration requires user intervention.
- [ ] Valid placeholders can be restored.
- [ ] Non-sensitive AI changes are preserved where supported.
- [ ] Restoration output is independently verified.
- [ ] Unsupported document structures are reported.
- [ ] Recovery integrity and authentication tests pass.
- [ ] No automatic external AI communication exists.
- [ ] Original and imported source documents remain unchanged.
- [ ] Unit, integration, security, and end-to-end tests pass.

---

# 20. Reference Materials

* Australian Signals Directorate — ISM: https://www.cyber.gov.au/business-government/asds-cyber-security-frameworks/ism
* Tauri: https://tauri.app/
* React: https://react.dev/
* Rust: https://www.rust-lang.org/

---

**End of Document**