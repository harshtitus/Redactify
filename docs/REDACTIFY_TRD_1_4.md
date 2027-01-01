# Redactify — Technical Requirements Document (TRD)

**Project Name:** Redactify  
**Document Type:** Technical Requirements Document  
**Version:** 1.4  

**How to read this document.** This is the technical source of truth for the shipped Rust/Tauri application. It was re-checked against the repository on 2026-11-29. Where it describes shipped behaviour, that behaviour is normative. Two kinds of statement are marked explicitly:

- **Deferred (DEF-n).** A requirement that is not part of release 1. Each is listed in section 72.1. Nothing deferred may be presented to a user as supported.
- **Owner decision (D-x).** Decisions are recorded in section 79, which is the authoritative register for the letters D-A to D-Q, and in `docs/IMPLEMENTATION_DECISIONS.md` (numbered D-n).

Redactify has exactly two redaction modes: Irreversible Sanitisation and Reversible + Encrypted Recovery. Rehydration of a document returned from an external AI service is a restoration path of the reversible mode, not a third mode. Strict restoration retains its hash checks; rehydration uses authenticated recovery association and reconciliation and must not silently bypass strict-mode validation. The embedded local language model and a replacement OCR model are out of scope (section 79, D-D).

**Related Documents:** 
 - `REDACTIFY_PRD_1_2.md`
 - `REDACTIFY_CONOPS.md`
 - `REDACTIFY_UI_UX_IMPLEMENTATION_SPEC.md`
 - `REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md`
 - `RECOVERY_FORMAT.md`, 
 - `IPC_SPEC.md`, 
 - `ARCHITECTURE.md`, 
 - `SECURITY_MODEL.md`, 
 - `IMPLEMENTATION_DECISIONS.md`

**Reference convention:** Historical revision entries retain their original section references. For legacy bare-number references in retained baseline prose, use the section migration map below; explicit section references have been updated.

## About this document

**What Redactify is.** A desktop application for people who need to share a document without sharing the sensitive values in it: for example before sending it to a colleague, a third party or an external AI tool. It runs entirely on the user's computer. It finds values using the user's own words and patterns, built-in presets, imported name lists and reviewable suggestions, replaces them, writes a new file and re-reads that file to check the result. The original file is never changed.

**The two modes.** *Irreversible* keeps nothing that could bring a value back. *Reversible* also writes an encrypted, password-protected recovery file (`.rcpt`). That file can restore the redacted document exactly (not available for standalone images, 37.5). When the job used labelled tags and a supported format (37.5), it can also **rehydrate** a copy that someone else has edited, putting the approved values back where the tags are.

**What it is designed to guarantee.**
- No network use: no uploads, telemetry or update checks (54.6).
- The interface is not sent detected values in plain form (17, 46.6), except the print preview of 54.6 (D-150): the redacted result, and the whole original of an open Word document while the user views it. Text that nothing detected is shown in the preview as it is, and a saved preset returns the words the user put in it (17).
- Recovery files are encrypted with AES-256-GCM, with an Argon2id password key (49, 50).
- Verification reopens the output and searches it again. Where it knows it could not inspect something, the output is not reported as passed (69, 70).

**What it does not guarantee.**
- It does not find all sensitive information, and it does not make a document anonymous. The user decides what to redact and must review the result.
- Verification searches for what the rules describe. A value no rule describes passes unnoticed, and OCR can misread or miss text.
- Some formats and features are limited: images cannot be rehydrated (a PDF can, with limits, 37.5), preset files are not signed, and no operational log is written. Work for a later release is in 72.1.
- The recovery file is only as safe as its password, and it cannot be recovered if the password is lost. It must never be uploaded or shared with the document.

**How a job flows.** The numbers in each box are the sections that describe it.

```mermaid
%%{init: {"themeVariables": {"fontSize": "16px"}, "flowchart": {"useMaxWidth": true, "nodeSpacing": 40, "rankSpacing": 40}}}%%
flowchart TD
    subgraph APP["How the app's parts connect"]
        direction LR
        UI["<b>React interface</b><br/>displays and asks"] <-- "Tauri commands<br/>8-10" --> BE["<b>Rust backend</b><br/>all file, matching<br/>and encryption work"]
    end

    subgraph RED["Redacting a document"]
        direction TB
        A["<b>Original file</b><br/>never changed"] --> B["<b>Open and read</b><br/>format adapter reads text and structure<br/>11, 24-37"]
        R["<b>Rules</b><br/>your rules, presets, reference lists,<br/>accepted suggestions<br/>13-17, 59-60"] --> C
        B --> C["<b>Scan and review</b><br/>you check the matches and give consent"]
        C --> D["<b>Redact</b><br/>match, resolve overlaps, write tags,<br/>sanitise<br/>18-20, 38-42"]
        D --> E["<b>Redacted file</b>"]
        E --> F["<b>Verify</b><br/>reopen and search the output again<br/>69-71"]
        D -. "reversible mode only" .-> G["<b>Recovery file (.rcpt)</b><br/>encrypted with your password<br/>43, 47-53"]
    end

    subgraph BACK["Getting values back (reversible mode only)"]
        direction TB
        Q{"Has the redacted file<br/>been edited?"}
        Q -- "No" --> X["<b>Exact restore</b><br/>file checked by hash<br/>44"]
        X --> Y["<b>Original content restored</b>"]
        Q -- "Yes" --> M["<b>Reconcile</b><br/>compare the tags with those the job wrote<br/>45"]
        M --> N["<b>You approve</b><br/>what may be restored<br/>46"]
        N --> O["<b>Rehydrate</b><br/>approved values go into a new file<br/>46"]
    end

    APP ~~~ RED
    G -- "with your password" --> Q
```

Getting values back needs the recovery file and its password. Rehydration works only for a job with labelled tags in a supported format (37.5). It never starts unless you ask for it.

**Where to look in the code.** `src/` is the interface; `src-tauri/src/commands/` is its only way into the backend; `engine/` matches and redacts; `formats/` reads and writes each file type; `recovery/`, `crypto/`, `reconciliation/` and `restoration/` handle getting values back; `verification/` checks outputs (3.4, 5). `redactify/` is a Python reference engine that is not shipped (73).

**How to read it.** Sections 1 to 7 cover purpose and architecture; 8 to 23 interfaces, rules and jobs; 24 to 37 file formats; 38 to 53 redaction, recovery and restoration; 54 to 61 security, settings and presets; 62 to 71 testing, errors and verification; 72 to 79 later work, constraints and decisions. "Must" and "shall" state requirements. Text marked **Current behaviour** states what the shipped code does and is also normative; `D-n` points to the decision behind it, and `DEF-n` to later work.

## Glossary

| Term | Meaning |
|---|---|
| Rule | A word, phrase or pattern that says what to redact |
| Preset | A named set of rules; built in, or saved or imported by the user |
| Reference list | A user's list of values (for example staff names), held in memory for the open document |
| Candidate | A suggestion of something sensitive that does nothing until the user turns it into a rule |
| Label | A short word for the kind of value, such as `EMAIL` |
| Tag (placeholder) | The text written in place of a value, such as `[RDT-EMAIL-0001]` |
| Entity / occurrence | One distinct value / one place it appears |
| Segment | One piece of text a format adapter reads and can write back |
| Adapter | The code that reads and writes one file format |
| Recovery file / container | The encrypted `.rcpt` file of a reversible job |
| Exact restoration | Rebuilding from the unchanged redacted file, checked by hash |
| Reconciliation | Comparing an edited document with the tags the job wrote |
| Rehydration | Putting approved values back into an edited document |
| Verification | Reopening the output and searching it again |
| OCR | Reading text from images, locally |
| IPC | The command calls between the interface and the backend |
| KDF | The function that turns a password into an encryption key |
| D-n, DEF-n | A recorded decision; an item for a later release |

## Contents

- [1. Purpose](#1-purpose)
- [2. Technology Stack](#2-technology-stack)
- [3. Technical Architecture](#3-technical-architecture)
- [4. Architectural Principles](#4-architectural-principles)
- [5. Project Structure](#5-project-structure)
- [6. Frontend Technical Requirements](#6-frontend-technical-requirements)
- [7. Frontend State Model](#7-frontend-state-model)
- [8. Backend Command Interface](#8-backend-command-interface)
- [9. IPC Request and Response Requirements](#9-ipc-request-and-response-requirements)
- [10. Tauri IPC Requirements](#10-tauri-ipc-requirements)
- [11. Document Abstraction](#11-document-abstraction)
- [12. Content Segment Model](#12-content-segment-model)
- [13. Redaction Rule Model](#13-redaction-rule-model)
- [14. Rule Match Types](#14-rule-match-types)
- [15. Rule Categories](#15-rule-categories)
- [16. Pattern Matching Engine](#16-pattern-matching-engine)
- [17. Match Result Model](#17-match-result-model)
- [18. Overlapping Matches](#18-overlapping-matches)
- [19. Regular Expression Security](#19-regular-expression-security)
- [20. Redaction Pipeline](#20-redaction-pipeline)
- [21. Processing Job Model](#21-processing-job-model)
- [22. Cancellation](#22-cancellation)
- [23. Processing Job Requirements](#23-processing-job-requirements)
- [24. Supported Document Formats](#24-supported-document-formats)
- [25. TXT Processing](#25-txt-processing)
- [26. CSV Processing](#26-csv-processing)
- [27. JSON Processing](#27-json-processing)
- [28. Markdown Processing](#28-markdown-processing)
- [29. PDF Processing](#29-pdf-processing)
- [30. DOCX Processing](#30-docx-processing)
- [31. XLSX Processing](#31-xlsx-processing)
- [32. PPTX Processing](#32-pptx-processing)
- [33. HTML Processing](#33-html-processing)
- [34. OCR Processing](#34-ocr-processing)
- [35. OCR Confidence](#35-ocr-confidence)
- [36. Image Redaction](#36-image-redaction)
- [37. Document Adapter Requirements](#37-document-adapter-requirements)
- [38. Redaction Modes](#38-redaction-modes)
- [39. Reversible Redaction](#39-reversible-redaction)
- [40. Placeholder Management](#40-placeholder-management)
- [41. Placeholder and Recovery Data Models](#41-placeholder-and-recovery-data-models)
- [42. Irreversible Redaction](#42-irreversible-redaction)
- [43. Recovery Architecture](#43-recovery-architecture)
- [44. Document Hashing and Restoration Modes](#44-document-hashing-and-restoration-modes)
- [45. Reconciliation Engine](#45-reconciliation-engine)
- [46. Restoration Engine](#46-restoration-engine)
- [47. Recovery Container](#47-recovery-container)
- [48. Recovery Container Extension](#48-recovery-container-extension)
- [49. Encryption Requirements](#49-encryption-requirements)
- [50. Password-Based Key Derivation](#50-password-based-key-derivation)
- [51. Hashing](#51-hashing)
- [52. Recovery Validation](#52-recovery-validation)
- [53. Secure Memory Handling](#53-secure-memory-handling)
- [54. Security Requirements — Rehydration Workflow](#54-security-requirements--rehydration-workflow)
- [55. Configuration Storage](#55-configuration-storage)
- [56. Settings Schema](#56-settings-schema)
- [57. Preset Schema](#57-preset-schema)
- [58. Custom Rule Schema](#58-custom-rule-schema)
- [59. Built-In PII Presets](#59-built-in-pii-presets)
- [60. Financial Presets](#60-financial-presets)
- [61. File Validation](#61-file-validation)
- [62. Testing Requirements](#62-testing-requirements)
- [63. Testing Requirements — Rehydration Workflow](#63-testing-requirements--rehydration-workflow)
- [64. Compatibility](#64-compatibility)
- [65. Temporary Files](#65-temporary-files)
- [66. Logging](#66-logging)
- [67. Error Model](#67-error-model)
- [68. Error Handling](#68-error-handling)
- [69. Output Verification](#69-output-verification)
- [70. Verification Report](#70-verification-report)
- [71. Verification Requirements](#71-verification-requirements)
- [72. Deferrals and history](#72-deferrals-and-history)
- [73. The Python engine](#73-the-python-engine)
- [74. Acceptance Criteria — Technical Implementation](#74-acceptance-criteria--technical-implementation)
- [75. Implementation Priorities](#75-implementation-priorities)
- [76. Technical Constraints](#76-technical-constraints)
- [77. Definition of Done](#77-definition-of-done)
- [78. Coding Agent Implementation Directive](#78-coding-agent-implementation-directive)
- [79. Owner decisions](#79-owner-decisions)
- [80. Manual region redaction](#80-manual-region-redaction)
- [Appendices: project process](#appendices-project-process)

### Revision history

| Version | Change |
|---|---|
| 1.0 | Initial draft. |
| 1.1 | Configurable tag prefix (35.1, 35.2). Numbering comparison follows rule case sensitivity (35.2.1). Document order defined per format (35.2.1). Written tags recognised by recorded position, not prefix (35.2.2). Metadata and raw-object verification (27, 57). Variable-length replacement in PDF, `LAYOUT_ADJUSTED`, and the PDF reversible-mode restriction (27.1, 35.3, 36, 53). Editorial corrections (22, 35.1, 35.3, 38, 52–54). |
| 1.2 | Re-derived from the shipped code; supersedes `REDACTIFY_TRD_1_1.md`. **Output destinations** — the file-type rule every save destination follows (51.3). **Error model** — the five variants the code raises that 1.1 omitted (56). **Reversible PDF** — 1.1 contradicted itself; 38.3 now agrees with 35.3, 36 and 53. **Project structure** — 5 now records the shipped tree, and the decision that the document follows the code. **New sections** — the service layer (3.2), semantic label derivation (12.2), format options (25.1), the verification report's real shape (58.1), the Python engine (60). **Known deviations** — a new section listing every place the code and this document still disagree, as the change request for the next revision (59). Corrections to 22, 29, 32, 33, 46 and 54. |
| 1.3 | Amalgamated the AI-Assisted Reversible Redaction requirements from `AI_addition_TRD.md` into the existing TRD structure: extended purpose and architecture, AI-assisted IPC and job requirements, document adapter requirements, redaction-mode model, placeholder management and data models, recovery-container extension, document hashing and restoration modes, reconciliation and restoration engines, AI-assisted security, verification, error handling, testing, acceptance criteria, implementation priorities, constraints, definition of done, and coding-agent directive. Existing requirements were retained and the document was renumbered continuously; explicit cross-references were updated and a baseline section migration map is included. |
| 1.4 | Aligns with `REDACTIFY_CONOPS.md` and introduces the following changes: the `RDT-` placeholder format from 1.3 is withdrawn in favor of the sole tag syntax `[RDT-<LABEL>-<NNNN>]`; AI-assisted recovery containers use a new payload version rather than extending version 2; detection adds sections 59.2–59.7 covering PII, Financial, and Project presets with reference data, context rules, and the review model; rehydration is exact-token-only for the first release with approval and disclosure policy, provenance, and format-support rating; the interface defines four separate operations and the AI hand-off prompt; the `AiAssistedReversible` mode is withdrawn and rehydration becomes a restoration path of `Reversible`; recovery version 3 is the standard reversible container while version 2 remains readable for strict restoration only; one tag per distinct value across rules is enforced; AI-specific redaction commands and job operations are removed; the default `RDT` tag prefix is recorded with its compatibility consequences; the document structure is restored with corrected section ordering. Every section has been re-verified against the Rust, TypeScript, and Python sources and test suites so that the document follows the shipped code; approved deviations and deferrals are captured as DEV-n and DEF-n items; decisions D-E through D-M are closed; RFV-03 is amended to include `original_parts` in the frozen format 3 field set; the Python engine is documented as a reference and test engine that is not shipped; stale section numbers, incorrect cross-references, and the conflict between section 10, 76.23, and decision D-68 are corrected; all 28 approved deviations are closed and absorbed, the deviation register is removed, and the remaining work list and history are reorganized. Additionally, a `NOTICE` warning code is added for informational job notices that were previously reported as `GENERAL`, and the `GENERAL` description now also covers a missing expected placeholder. Owner-approved update 2026-12-02 (D-138): PDF is supported for rehydration, text only, through PDFium (37.5, with the gate, overview, dependency table, module tree, 38 note, DEF-15 and the work-package table updated); images remain unrated. Specified behaviour that shipped without a requirement: the interface feedback, keyboard and dialog requirements UIX-1 to UIX-4 (6.5), Settings optional features UIX-5 (6.6), page count (12.1), the bare restore destination (61.3), the three tests `page_count`, `restore_destination` and `verification_notice_codes` (62), and the `rehydrate_pdf_review` example. Corrected the statement that the repository has no commits (5). No existing requirement changed. Owner-approved update 2026-12-12 (D-143): manual region redaction (80), three commands (8), page-image retention (7) and constraint 24 (76). Owner-approved update 2026-12-12 (D-144): the built-in presets are examples a user can extend with their own words (59.8); preset-rule patterns are regular expressions and case-sensitive (14); the label check does not apply to an unchanged built-in rule (13.0.1). Owner-approved update 2026-12-12 (D-146): the last good copy of the user's preset words is kept in `preset-words.json` (59.8). Owner-approved update 2026-12-21 (D-165, D-166, D-168 to D-170): `labelled` is the default mode, for PDF too (7, 29.1, 37.5, 38.1, 38.3, 56, 61.2, 64); PDF text in hexadecimal strings, composite fonts and form XObjects is read (29, 80.5); the preset tables and spellings (59.1, 59.2.1, 60.1, 60.2). |

---

# 1. Purpose

This Technical Requirements Document defines the technical architecture, implementation requirements, interfaces, data structures, security controls, processing pipelines, storage requirements, testing strategy, and deployment requirements for Redactify.

Redactify is an offline-first desktop application that identifies and redacts sensitive information from documents.

The application must support:

- User-defined words and phrases.
- Regular-expression-based detection.
- Built-in presets: personal information (PII), financial, credentials, legal and project (59, 60).
- Multiple document formats.
- Reversible redaction using encrypted recovery data.
- Irreversible sanitisation.
- Local OCR.
- Local-only processing.
- AES-256-GCM encryption.
- Windows desktop deployment through Tauri.

The application must not require internet connectivity for normal document processing.

---

## 1.1. Extended Technical Purpose

This version extends the existing Redactify technical architecture so that a document produced by a reversible job can be processed by an external AI service and then rehydrated from the encrypted recovery container.

The existing technical requirements for standard reversible redaction and irreversible sanitisation remain applicable.

The extension introduces:

- Placeholder generation.
- Placeholder identity management.
- Encrypted placeholder mappings.
- AI-modified document import.
- Document reconciliation.
- Modified-document restoration.
- Restoration conflict resolution.
- Restoration verification.

The implementation must retain the existing React, TypeScript, Tauri, and Rust architecture.

Sensitive processing, cryptographic operations, document parsing, placeholder reconciliation, restoration, and verification must remain within the Rust backend.

The React frontend shall provide user interaction and display processing results. It must not independently implement security-sensitive restoration logic.

The application must remain offline-first.

External AI processing is outside the Redactify application boundary. The user is responsible for manually transferring the sanitised document to an external AI service.

---


Version 1.4 also extends detection. The existing presets are regular-expression rules. The CONOPS adds candidate detection of person names, addresses, project names and codes, stakeholders, schedule-related dates and attributed quotations, driven by deterministic rules, local reference data and explicit user review (section 59.2). Detection remains local. The application must not send document content, OCR output, reference data or recovery mappings to any remote service.

# 2. Technology Stack

## 2.1. Core Technologies

| Layer | Technology |
|---|---|
| Desktop Runtime | Tauri |
| Frontend | React |
| Frontend Language | TypeScript |
| Build Tool | Vite |
| Backend | Rust |
| Frontend/Backend Interface | Tauri Commands / IPC |
| Encryption | AES-256-GCM |
| Password KDF | Argon2id |
| Hashing | SHA-256 |
| Configuration | JSON |
| Recovery Container | `.rcpt` |
| OCR | Locally bundled OCR engine |
| Frontend Testing | Vitest |
| Component Testing | React Testing Library |
| Backend Testing | Rust `cargo test` |
| End-to-End Testing | Rust command-path tests (`cargo test`) for the pipeline; Playwright in Chromium against the Vite dev server with a fake Tauri backend for UI flows (`e2e/`, `npm run e2e:ui`, gate step `ui-e2e`; D-115, reversing D-10) |
| Rust Static Analysis | Clippy |
| JS/TS Static Analysis | ESLint |
| Formatting | Rustfmt + Prettier |

## 2.2. Principal Rust libraries

| Purpose | Crate (`src-tauri/Cargo.toml`) |
|---|---|
| Desktop shell and file dialogs | `tauri`, `tauri-plugin-dialog` |
| PDF reading and writing | `lopdf` |
| PDF reading and editing for rehydration (37.5) | `pdfium-render` (MIT OR Apache-2.0) with the PDFium library, loaded at run time from `pdfium/` |
| ZIP-based Office files | `zip` |
| HTML parsing | `html5ever` |
| CSV and JSON | `csv`, `serde`, `serde_json` |
| Pattern matching | `fancy-regex`, `regex` |
| PDF stream filters | `flate2`, `weezl` (70.1) |
| Text handling | `unicode-normalization`, `encoding_rs`, `rust-stemmers` |
| Images and OCR | `image`, `ocrs` (vendored), `rten`, `rten-imageproc`, `rten-tensor`; PP-OCRv6 tiny text detector (34) |
| Encryption and hashing | AES-GCM, Argon2 and SHA-2 crates (49 to 51) |
| Errors, paths, time | `thiserror`, `dunce`, `chrono` |
| Multi-literal search for literal rules and reference lists (59.6) | `aho-corasick` |

## 2.3. Build, continuous integration and release

- Local gate: `tools/verify_all.ps1`, with `tools/verify_all.py` running the same checks on any OS. In order: Python syntax, `cargo check`, TypeScript, Vitest, Clippy (warnings fail), Rustfmt, ESLint, Prettier, OCR engine, test quality gates (62.1), test-coverage audit, frontend build, offline check (`tools/verify_offline.py`), `cargo test`, pytest, PDF output check (`tools/verify_redactify.py`), UI end-to-end, and a check that protected files are unchanged since the last commit. `-Quick` skips the frontend build, the offline check, `cargo test`, pytest, the PDF output check and UI end-to-end. The OCR engine check fails without Tesseract; UI end-to-end reports SKIP without Playwright Chromium, and a skipped step is not verified (D-153).
- `.github/workflows/ci.yml`: TypeScript check, vitest, ESLint and Prettier; `cargo check`, Clippy (warnings fail), Rustfmt and `cargo test` for all targets; the Python suite with Tesseract installed, across the workflow's operating-system matrix (D-160).
- `.github/workflows/release.yml`: on a version tag, on Windows, runs the quick gate and `cargo test`, runs `cargo audit`, `npm audit --omit=dev` and `pip-audit -r requirements.txt`, builds with Tauri (MSI and NSIS targets) and publishes `SHA256SUMS.txt`. A failing audit stops the release; releasing with an open vulnerability requires a recorded owner decision. Installer signing is not enabled (the step is commented out).
- Dependency audit record: `docs/DEPENDENCIES.md` carries a dated result of the three audits, refreshed at least once per release (D-161).
- Build prerequisites: Microsoft C++ Build Tools with the "Desktop development with C++" workload **and the Windows SDK**, Rust 1.94 or later on the MSVC host, Node.js 24 or later; Python 3.13, Tesseract 5.4 or later and Playwright Chromium for the full gate. `docs/DEPENDENCIES.md` is the dependency list of record, grouped by language, and is updated with any change to `Cargo.toml`, `package.json` or `requirements*.txt`. No environment variable and no `.cargo/config.toml` is required to build.

---

# 3. Technical Architecture

## 3.1. High-Level Architecture

Redactify shall use a layered architecture.

```text
┌─────────────────────────────────────────────┐
│                React Frontend               │
│                                             │
│  UI Components                              │
│  State Management                           │
│  File Selection                             │
│  Rule Management                            │
│  Preview                                    │
│  User Interaction                           │
└─────────────────────┬───────────────────────┘
                      │
                      │ Tauri IPC
                      │
┌─────────────────────▼───────────────────────┐
│               Tauri Command Layer           │
│                                             │
│  Input Validation                           │
│  Permission Validation                      │
│  Job Dispatch                               │
│  Serialization                              │
└─────────────────────┬───────────────────────┘
                      │
┌─────────────────────▼───────────────────────┐
│                 Rust Core                   │
│                                             │
│  Redaction Engine                           │
│  Rule Engine                                │
│  Document Parsers                           │
│  OCR                                        │
│  Cryptography                               │
│  Recovery                                   │
│  Verification                               │
└─────────────────────┬───────────────────────┘
                      │
┌─────────────────────▼───────────────────────┐
│              Local Filesystem               │
│                                             │
│  Input Documents                            │
│  Redacted Documents                         │
│  Recovery Containers                        │
│  Presets                                    │
│  Application Settings                       │
└─────────────────────────────────────────────┘
```

## 3.2. The service layer

Between the command layer and the engine sits an application service,
`src-tauri/src/service.rs`. Each Tauri command is a thin wrapper over a
`commands::<module>::<name>_impl` function that takes plain values and a
`&Session` and returns `Result<T>`; the wrapper adds only payload
deserialisation and the mapping into `ErrorPayload`. Validation, permission
checks and dispatch live in those `_impl` functions. `service.rs` re-exports
them under the command names so a test, an example or a future CLI reaches the
identical code path without Tauri types.

`service.rs` re-exports the document, rule (add, validate, set, list, load,
save and list custom presets), redaction, recovery (create, restore), settings
and verification operations. The candidate, rehydration, recovery-upgrade,
label-suggestion and custom-preset delete/rename/import/export operations are
reached through their `commands::*::*_impl` functions directly; they follow the
same contract.

A harness that calls `engine::pipeline::run_pipeline` directly instead bypasses
the replacement-mode resolution and produces a different document, which is
why every reproduction must go through the command or service entry point. The
examples `review_jobs` (PDF), `regenerate_test1_docx` (DOCX) and `gui_job` go
through that entry point. `regenerate_test1` and `ai_assisted_review` call
`run_pipeline` directly: the first exists only to reproduce that function's own
output, the second to drive the AI-assisted workflow for
`tools/verify_ai_assisted.py`.

Version 1.1 showed four layers and named none of them. The four are: the
frontend, the command layer, this service layer, and the engine with its format
adapters.

## 3.3. Extended Architecture

The existing architecture shall be extended with the following logical subsystems.

```text
┌──────────────────────────────────────────────────────────────┐
│                       React Frontend                         │
│                                                              │
│  Document Management                                         │
│  Rule Management                                             │
│  Redaction Mode Selection                                    │
│  Placeholder Configuration                                   │
│  Reconciliation Review                                       │
│  Conflict Resolution                                         │
│  Restoration Review                                          │
│  Verification Results                                        │
└──────────────────────────────┬───────────────────────────────┘
                               │
                               │ Typed Tauri IPC
                               │
┌──────────────────────────────▼───────────────────────────────┐
│                     Tauri Command Layer                      │
│                                                              │
│  Request Validation                                          │
│  Permission Validation                                       │
│  Job Dispatch                                                │
│  Result Serialization                                        │
└──────────────────────────────┬───────────────────────────────┘
                               │
┌──────────────────────────────▼───────────────────────────────┐
│                         Rust Core                            │
│                                                              │
│  ┌──────────────────────┐  ┌──────────────────────────────┐  │
│  │ Redaction Engine     │  │ Placeholder Manager          │  │
│  │                      │  │                              │  │
│  │ Rule Matching        │  │ ID Generation                │  │
│  │ Match Resolution     │  │ Collision Detection          │  │
│  │ Replacement          │  │ Entity Mapping               │  │
│  └──────────────────────┘  └──────────────────────────────┘  │
│                                                              │
│  ┌──────────────────────┐  ┌──────────────────────────────┐  │
│  │ Recovery Engine      │  │ Reconciliation Engine        │  │
│  │                      │  │                              │  │
│  │ Container Validation │  │ Placeholder Extraction       │  │
│  │ Encryption           │  │ Missing/Unknown Detection    │  │
│  │ Decryption           │  │ Alteration Detection         │  │
│  │ Recovery Mapping     │  │ Occurrence Analysis          │  │
│  └──────────────────────┘  └──────────────────────────────┘  │
│                                                              │
│  ┌──────────────────────┐  ┌──────────────────────────────┐  │
│  │ Restoration Engine   │  │ Verification Engine          │  │
│  │                      │  │                              │  │
│  │ Strict Restoration   │  │ Output Integrity             │  │
│  │ Rehydration (AI)     │  │ Placeholder Verification     │  │
│  │ Conflict Resolution  │  │ Sensitive Value Verification │  │
│  └──────────────────────┘  └──────────────────────────────┘  │
│                                                              │
│                  Format-Specific Adapters                    │
│                                                              │
│          PDF | DOCX | XLSX | PPTX | TXT | CSV                │
│          JSON | Markdown | HTML | Images | OCR               │
└──────────────────────────────┬───────────────────────────────┘
                               │
┌──────────────────────────────▼───────────────────────────────┐
│                      Local Filesystem                        │
│                                                              │
│  Original Documents                                          │
│  Sanitised Documents                                         │
│  AI-Modified Documents                                       │
│  Restored Documents                                          │
│  Encrypted .rcpt Recovery Containers                         │
│  Local Rules and Presets                                     │
└──────────────────────────────────────────────────────────────┘
```

The above represents logical subsystem boundaries. These may be implemented within existing modules rather than as separate executables or processes.


### 3.3.1. Detection Engine

Detection is a logical subsystem of the Rust core between content extraction and match resolution (section 20). In release 1 it consists of:

- the rule matcher with preset validators (Luhn and similar, `presets.rs`, `engine/matcher.rs`), which produces the matches that are redacted;
- the candidate engine, `engine/candidates.rs`, reached through `scan_candidates` (section 8), which proposes values a user may want to add as rules — names, organisations, code names, quoted terms, acronyms and similar — with a score and a fixed list of reasons (section 17);
- the residual-risk warnings W1 to W3, `engine/residual.rs` (section 59.7);
- Unicode normalisation with an offset map, `engine/normalize.rs` (section 16).

It reuses the existing matcher and overlap resolution (sections 16 and 18) and does not duplicate them. The frontend contains no detection logic. Job-scoped reference-list import (59.6) and the evidence and confidence-band model (17.1) are built (D-115). Label-context and proximity rules in a `detection/` module are deferred (DEF-2), as is `analyse_evidence` (DEF-4).

## 3.4. Rust Subsystems and Modules

The Rust crate holds these modules (each description is the file's own header comment; a file without one is listed by name). Section 5 gives the whole repository.

```text
src-tauri/src/
ai_assisted_e2e.rs         AI-assisted redaction against a real DOCX
commands/ai_assisted.rs    AI-assisted reconciliation and restoration commands
commands/candidates.rs     Candidate scanning over the document already open in the session
commands/document.rs       Document commands
commands/jobs.rs           The job registry
commands/mod.rs            Typed Tauri commands
commands/recovery.rs       Recovery commands
commands/redaction.rs      Redaction commands
commands/reference.rs      Job-scoped reference lists
commands/regions.rs        Manual region commands and the page preview (section 80)
commands/rules.rs          Rule and preset commands
commands/settings.rs       Settings commands
commands/verification.rs   Verification commands
crypto/mod.rs              Cryptography for the recovery container
crypto/v4.rs               Recovery container format 4, suite `RCS-1`
engine/candidates.rs       Candidate detection: proposals a user reviews before anything is redacted
engine/labelling.rs        Number assignment for labelled redaction
engine/matcher.rs          Rule matching
engine/mod.rs              Format-independent redaction engine
engine/normalize.rs        Unicode normalisation for the matching engine
engine/overlap.rs          Deterministic overlap resolution
engine/pipeline.rs         The end-to-end pipeline
engine/replacement.rs      Replacement application
engine/residual.rs         Residual-risk warnings
engine/resources/          Embedded word lists for semantic labels
engine/semantic.rs         Semantic label derivation for redaction rules
error.rs                   Structured error types
formats/csv_format.rs      CSV adapter
formats/docx.rs            DOCX adapter
formats/html.rs            HTML adapter
formats/image.rs           Image adapter with local OCR
formats/json_format.rs     JSON adapter
formats/markdown.rs        Markdown adapter
formats/mod.rs             Format adapters
formats/ocr.rs             The bundled OCR engine
formats/ocr_detect.rs      Finding the text in an image with the PP-OCRv6 tiny detector (34)
formats/pdf.rs             PDF adapter
formats/pdf_rehydrate.rs   PDF adapter for rehydration (PDFium)
formats/pdf_filters.rs     Decoding PDF stream filters for the verification raw scan
formats/pdf_forms.rs       Drawing a page's text-holding form XObjects into the page (29)
formats/pptx.rs            PPTX adapter
formats/regions.rs         Manual region redaction (section 80)
formats/system_fonts.rs    System-font tag rendering
formats/tag_fit.rs         Fitting a replacement tag into the width of the value it replaced
formats/text.rs            Plain text adapter
formats/traits.rs          The document adapter interface
formats/xlsx.rs            XLSX adapter
labelled_e2e.rs            End-to-end check for labelled redaction
lib.rs                     Layering
main.rs                    Redactify desktop entry point
models.rs                  Domain models shared across the crate
placeholder/collision.rs   Placeholder collision detection
placeholder/generator.rs   Placeholder generation
placeholder/identifier.rs  Placeholder identifier construction and syntax validation
placeholder/mapping.rs     Placeholder data models
placeholder/mod.rs         Placeholder management
placeholder/validation.rs  Placeholder configuration validation
preset_words.rs            The user's own words for built-in presets (59.8)
presets.rs                 Built-in detection presets
reconciliation/mod.rs      The reconciliation engine
recovery/marker.rs         The in-document provenance marker
recovery/mod.rs            Recovery mapping and reconstruction
recovery/parts.rs          Original package parts kept for restoration (owner decisions D-74, D-75)
restoration/mod.rs         The restoration engine
service.rs                 The application service: the typed operations every interface shares
storage/mod.rs             Configuration and temporary-file management
test_inputs.rs             The real sample documents the end-to-end tests run against
verification/mod.rs        Output verification
```

`placeholder/` exists because reversible jobs keep an entity and occurrence mapping (section 41) that `engine/labelling.rs`, which serves irreversible labelled jobs, does not hold. Both paths use the same value key and one global counter (section 38.1.1.1, D-71). Current behaviour (D-100): both paths use one label chain (rule label, built-in category map, else ENTITY) and the placeholder prefix must equal the job prefix.

A dedicated `detection/` module (label-context and proximity rules, named validators) is deferred (DEF-2); reference lists and match evidence live in the command layer (D-115). Existing recovery, crypto, document adapter, verification and job modules are extended where appropriate; functionality is not duplicated.

# 4. Architectural Principles

The implementation shall follow these principles:

**1.**   Sensitive processing must occur in Rust.

**2.**   React must not directly access arbitrary filesystem locations.

**3.**   All file operations must be mediated by Tauri/Rust.

**4.**   Cryptographic operations must occur in Rust.

**5.**   Document parsers must be isolated behind format-specific interfaces.

**6.**   Matching logic must be independent of document format.

**7.**   Recovery logic must be separate from normal redaction.

**8.**   Output verification must occur after redaction.

**9.**   The application must assume input documents may be malformed or malicious.

**10.**  All document processing must function without network connectivity.

# 5. Project Structure

The tree below is the **shipped** tree. Version 1.1 of this document described a
planned structure that was never built: it named `public/`, `src/features/`,
`src/utils/`, `src/types/ipc.ts`, `src-tauri/src/ocr/` and
`src-tauri/src/engine/normalizer.rs`, none of which exist, and it split
`crypto/`, `recovery/`, `verification/`, `storage/` and `models/` into many
files. The crate keeps `verification/`, `storage/` and `models.rs` as single
modules; `crypto/` has `v4.rs` and `recovery/` has `parts.rs` and `marker.rs`.
The tree was generated from the repository on 2026-11-30 and checked again on 2026-12-12.

**Decision (1.2): the document follows the code.** The tree below is normative
and the 1.1 tree is withdrawn. Restructuring a working tree to match a draft
document would be a large, behaviour-free refactor that also invalidates every
`file:line` reference in the test suite and in `tools/`.

```text
redactify/
  AGENTS.md  README.md  LICENSE      build and verification rules; licence
  package.json  tsconfig*.json  vite.config.ts  vitest.config.ts  eslint.config.js  index.html
  playwright.config.ts               UI end-to-end test configuration
  pytest.ini  requirements*.txt      Python engine configuration
  .github/        CI and release workflows, agent definitions, hooks, skills
  docs/           specifications, design records, research/
  presets/        generated built-in preset JSON (57)
  e2e/            Playwright flows and the fake Tauri backend
  redactify/      Python reference engine (73)
  tests/          Python test suite, fixtures and traceability data
  tools/          verification gate (verify_all.ps1) and audit scripts
  scripts/        helper scripts
  Agents/         historical build pack (not current)
  Archive/        quarantined and superseded files, if present
  src/            React and TypeScript frontend
    App.tsx, main.tsx
    components/
      ActionBar, AiAssistDialog, AiHandoff, AppFooter, CandidateReview,
      DocumentPreview, ErrorBoundary, FileToolbar, Header, MatchSummary,
      MatchViewer, PresetSelector, RecoveryDialog, RedactionPanel,
      ReferenceLists, RegionTool, ReplacementModeSelector, RuleEditor, RuleList,
      RulesPanel, SettingsDialog, VerificationPanel, dialogs
    services/
      aiAssistedService, candidateService, documentService, jobService,
      partialWordMatches, presetTrustService, recoveryService,
      redactionService, referenceService, regionService, ruleService, savePath,
      settingsService, tauriClient
    stores/
      applicationStore, documentStore, ruleStore, settingsStore
    types/
      aiAssisted, candidates, common, document, features, recovery, redaction,
      rules
    security/ styles/ tests/
  src-tauri/      Rust backend and Tauri shell
    Cargo.toml, build.rs, tauri.conf.json, capabilities/ (the only permission surface)
    models/       bundled OCR models (34)
    vendor/ocrs/  patched OCR engine (2.1, 35)
    src/          see 3.4
    examples/
      ai_assisted_review, export_presets, gui_job, regenerate_test1,
      regenerate_test1_docx, regions_review, rehydrate_pdf_review, review_jobs
    tests/
      ai_assisted_end_to_end, candidates_end_to_end, candidates_eval,
      docx_end_to_end, docx_restore, format_rehydration,
      image_reversible_refused, manual_region_redaction, page_count,
      partial_output, pdf_attachment_removal, pdf_bookmark_redaction,
      pdf_deep_nesting, pdf_encrypted, pdf_font_text, pdf_forms, pdf_rehydration,
      pdf_stream_verification, preset_pins, preset_rules_are_patterns,
      preset_variants, preset_words_store, presets_data, reconciliation_cases,
      recovery_retention, reference_lists, rehydration_format_gate,
      restore_destination, rule_fields, scanned_pdf_restore, service_api,
      user_preset_words, verification_notice_codes
```

The tree omits generated and working directories (`node_modules/`, `dist/`,
`src-tauri/target/`, `.venv/`, `out_review/`) and loose working files in the
repository root.

The repository is a git repository with commits. `tools/verify_all.ps1` runs
`git diff HEAD` over the protected paths listed in `AGENTS.md` and prints
`protected-diff clean` or `CHANGED`. A protected path that differs from HEAD
fails the gate until the owner commits or reverts it. In a repository with no
commit the script prints `protected-diff SKIP`, which means not verified, never
passing.


# 6. Frontend Technical Requirements
## 6.1. React

The frontend shall use:
- React functional components.
- TypeScript strict mode.
- Hooks.
- Typed IPC wrappers.
- Centralised application state where appropriate.

The frontend must not perform:
- AES encryption.
- Password derivation.
- Direct recovery file generation.
- Arbitrary file access.
- Document redaction independently from the Rust backend.

## 6.2. Theme and Appearance

### 6.2.1. Feature requirement

Redactify shall provide a light and dark colour theme for the desktop GUI.

The user shall be able to switch between:

- `light`
- `dark`
- `system`

`system` shall follow the operating system's current light or dark appearance
preference and shall update automatically when that preference changes while the
application is running.

The theme shall apply to the entire application interface, including:

- The main window.
- Dialogs.
- Menus.
- Toolbars.
- Panels.
- Tables and lists.
- Form controls.
- Scrollbars where styled by the application.
- Error, warning, success and informational states.
- Document preview chrome and controls.

The theme shall not alter the content, layout, metadata, redaction behaviour,
recovery behaviour or verification behaviour of any document.

### 6.2.2. User interface

The application shall provide a theme control in the Settings dialog.

The control shall present the three options:

| Value | Displayed label |
|---|---|
| `light` | Light |
| `dark` | Dark |
| `system` | Use system setting |

The selected option shall be visible immediately in the Settings dialog.

The application shall also provide a quick theme toggle in the main interface,
for example in the application header or toolbar. The toggle shall switch
between `light` and `dark` without requiring the user to open Settings.

When the quick toggle is used:

- If the effective theme is `light`, it shall select `dark`.
- If the effective theme is `dark`, it shall select `light`.
- If the configured theme is `system`, the toggle shall select the opposite of
  the currently effective system theme.

The quick toggle shall not silently overwrite the user's `system` preference in
a way that prevents them from returning to `system`. The Settings dialog shall
remain the place where `system` can be explicitly selected again.

### 6.2.3. Theme model

The frontend shall maintain the following theme state:

```typescript
type ThemePreference = "light" | "dark" | "system";

interface ThemeState {
    preference: ThemePreference;
    effectiveTheme: "light" | "dark";
}
```

`preference` is the user-selected setting.

`effectiveTheme` is the theme actually rendered:

- `light`, when `preference` is `light`.
- `dark`, when `preference` is `dark`.
- The operating system's current preference when `preference` is `system`.

The frontend shall apply the effective theme by setting a stable attribute on
the application root, for example:

```html
<html data-theme="dark">
```

or:

```html
<html class="theme-dark">
```

All application styles shall be driven from this root attribute or class. UI
components shall not hard-code colours that prevent theming.

### 6.2.4. Persistence

The selected theme preference shall persist across application restarts.

The existing settings field shall be used:

```json
{
  "theme": "system"
}
```

Valid values are:

```text
light
dark
system
```

`system` shall be the default.

A missing, invalid or unsupported `theme` value shall be treated as `system`.
The application shall not fail to start because of an invalid theme value.

The theme preference shall be saved through the existing settings persistence
mechanism and `update_application_settings` command. No separate theme
configuration file shall be introduced.

### 6.2.5. System theme detection

When `theme` is `system`, the frontend shall detect the operating system's
colour-scheme preference.

The implementation shall use the browser/Tauri webview media query:

```css
(prefers-color-scheme: dark)
```

The application shall listen for changes to this preference while running and
update the rendered theme without requiring an application restart.

If the operating system preference cannot be determined, the application shall
fall back to `light`.

### 6.2.6. Accessibility and contrast

Both themes shall meet the application's accessibility requirements.

At minimum:

- Text and background combinations shall provide sufficient contrast.
- Interactive controls shall remain clearly distinguishable in both themes.
- Focus indicators shall remain visible in both themes.
- Error, warning and success colours shall not rely on colour alone.
- Icons and graphical controls shall remain visible in both themes.
- The document preview shall remain readable in both themes.

The application shall not use pure black backgrounds or pure white foregrounds
where this causes visual discomfort or poor contrast with non-text elements.
Theme tokens should use calibrated surface, border, text and accent colours.

### 6.2.7. Implementation requirements

The implementation shall use a centralised theme provider or theme store.

Required behaviour:

- A single source of truth for the selected theme preference.
- Immediate application of theme changes without an application restart.
- Persistence of the selected preference.
- System-preference monitoring when `system` is selected.
- No flash of the incorrect theme during application startup where practical.
- No direct filesystem, IPC, cryptographic or document-processing dependency.

The theme implementation shall not require network access.

### 6.2.8. Testing requirements

The feature is complete when the following are covered by tests that fail
without it:

| Area | Cases |
|---|---|
| Theme selection | Selecting `light`, `dark` and `system` applies the expected root theme attribute or class |
| Quick toggle | The header/toolbar toggle switches between `light` and `dark` |
| System theme | When `system` is selected, the effective theme follows the operating system preference |
| System change | Changing the operating system preference while `system` is selected updates the UI without a restart |
| Persistence | The selected preference is written to `settings.json` and restored after restart |
| Invalid settings | A missing or invalid `theme` value falls back to `system` without an application error |
| UI coverage | The main window, dialogs, settings, rule editor, preview controls and status messages render correctly in both themes |
| Accessibility | Text, controls, focus states and status colours meet the defined contrast requirements in both themes |
| Isolation | Changing the theme does not change redaction results, recovery files, verification reports or output documents |


## 6.3. Operation separation

The interface offers two redaction modes and one Restore entry point with two paths.

| Action | Interface | Meaning | Status |
|---|---|---|---|
| Redact: Irreversible Sanitisation | Mode card "Irreversible Sanitisation" in `RedactionPanel`, then the **Convert File** action (`ActionBar`) | Detect, review, replace; no recovery container; the irreversible warning and confirmation (42) | EXISTS-V |
| Redact: Reversible + Encrypted Recovery | Mode card "Reversible + Encrypted Recovery", then **Convert File**; the recovery password is collected before the job runs | Detect, review, replace; write the sanitised document and an encrypted recovery container (39). The container is rehydration-capable only as described in 38.3 | EXISTS-V |
| Restore, exact path | **Document Restoration** (`RecoveryDialog`, restore mode), **Restore Document** | Strict restoration with the SHA-256 check (44.1) when the supplied document is the sanitised document the container was made for | EXISTS-V |
| Restore, rehydration path | The same **Restore Document** action | Rehydration of a returned, modified document (44.2), entered only when the exact path is refused with `RECOVERY_HASH_MISMATCH` and the container is rehydration-capable (44.2.1) | EXISTS-V |

Rules for the shipped flow:

1. The two redaction modes are separate, separately labelled choices. The mode is chosen on its own card before **Convert File** is enabled; a single control never switches mode implicitly.
2. Before the user presses **Restore Document**, the dialog runs `check_restore_match` and states whether the document can be restored exactly, will be rehydrated, or cannot be restored. The press is the user's request for whichever path that notice named.
3. If reconciliation reports any Altered or Ambiguous placeholder, the rehydration review window (`AiAssistDialog`) opens and nothing is written until the user decides each one (46.4).
4. Rehydration must satisfy the approval and disclosure policy of 46.6 before any value is written. Current behaviour (D-95): token-group approval (`excluded_placeholders`), the credential ineligibility table (`restoration::INELIGIBLE_LABELS`, `PreviewGroup.eligible`) and per-tag extra entries (`extra_occurrences`) are implemented.
5. The irreversible warning and confirmation are unchanged. The user can cancel any operation before output is committed.

## 6.4. AI hand-off prompt

When the user exports a labelled document for external processing, the interface offers an optional, user-copyable instruction text. The text is static content shown by the frontend; Redactify never contacts an AI service. It tells the external system to:

- preserve every tag of the form `[<PREFIX>-<LABEL>-<NNNN>]` exactly (for example `[RDT-PERSON-0001]`);
- not rename, translate, reformat or split a tag;
- not invent, infer or substitute a value for a tag;
- keep repeated tags identical;
- not remove a tag unless the user explicitly asks for that content to be removed;
- preserve document structure and formatting where possible;
- return the document in the original file type where supported.

The interface must also state that the recovery container is never to be uploaded.

This section is normative. Implemented (D-88): once a job has written output, the `AiHandoff` panel under the redaction panel states, after a reversible job, that the recovery file (.rcpt) is never to be uploaded; after a labelled job it also offers the instruction text above, built from the job's tag prefix and copied to the clipboard only on the user's press. Nothing is sent anywhere.

## 6.5. Interface feedback, keyboard and dialogs (UIX)

These requirements come from the GUI evaluation (`docs/Reports/02122026_GUI_EVALUATION.md`, local only, H1 to H4). They apply to
the shipped React interface. Each has a frontend test and a browser flow.

| ID | Requirement |
|---|---|
| UIX-1 | A disabled **Export** or **Verify Redaction** control states why. The reason is the control's `title`. After a conversion, while no job runs, Export also shows a visible note linked to it with `aria-describedby`. Reasons, in the order checked: a job is running; no output yet; verification failed ("Verification failed, so Export is blocked. Review the verification report."); verification not run ("Run Verify Redaction before exporting."). Export is enabled only for the verdicts VERIFIED and VERIFIED_WITH_WARNINGS (69, 71). The controls keep the native `disabled` state. Implementation: `exportBlockedReason`, `verifyBlockedReason` (`ActionBar.tsx`) |
| UIX-2 | The rule-source tabs follow the WAI-ARIA Authoring Practices Tabs pattern: only the selected tab is in the Tab order; Left and Right Arrow move to the previous and next tab and wrap; Home and End move to the first and last; moving activates the tab; each tab controls a `tabpanel` labelled by it |
| UIX-3 | A modal dialog (Settings, Document Restoration, rehydration review) moves focus into the dialog when it opens; keeps Tab and Shift+Tab inside it; closes on Escape; and returns focus to the control that opened it (WCAG 2.1.2, 2.4.3). Escape closes only the topmost dialog: a confirmation opened from another dialog handles its own Escape. Implementation: `useModalBehaviour` (`src/components/dialogs/`) |
| UIX-4 | The note under the source preview describes what the backend does (D-87, DEV-28): values the active rules detected are hidden and shown as `•`, and text no rule has detected is shown as written, so it can still contain sensitive information. It never says detected values are left in place |
| UIX-5 | **Optional features** in Settings (6.6) |

## 6.6. Optional features in Settings (UIX-5)

Settings shows an **Optional features** group, built from one registry (`src/types/features.ts`).
Each entry has an id, label, description, a status and a reference to the requirement or deferral that
records it, and may name the setting that stores it.

1. A feature whose status is `planned` is shown as a disabled, unchecked switch with a "Planned" badge and the text that it is not available in this version, with its reference. It is never presented as working (72.1: nothing deferred may be presented to a user as supported).
2. Only a feature that is `available` **and** names its setting can be switched. An `available` entry with no setting stays disabled, because a switch that cannot be stored would look applied and revert on restart.
3. The registry lists two planned features: AI-assisted word filtering, a model that runs on this device and proposes words as rules for the user to review, the way a preset adds rules (DEF-16, 59.2.3); and signed rule packs (DEF-17, 59.6). Nothing is sent from the device.
4. The registry is not persisted. Persisting the state of an available feature needs a new field in the settings file (56). The settings schema is owner-controlled, so no such field exists yet. It needs an owner decision, for example `enabled_features`.
5. A new feature is added by one registry entry; enabling it needs the settings field of item 4 and the feature's own requirement.

Evidence: `src/components/SettingsDialog/SettingsDialog.features.test.tsx`.

# 7. Frontend State Model
Recommended state groups:
```typescript
interface ApplicationState {
    status: ApplicationStatus;
    currentJobId?: string;
    error?: AppError;
}

interface DocumentState {
    sourcePath?: string;
    fileName?: string;
    fileType?: SupportedFileType;
    pageCount?: number;
    fileSize?: number;
    preview?: DocumentPreview;
}

interface RuleState {
    activeRules: RedactionRule[];
    presets: RedactionPreset[];
    matches: MatchResult[];
}

interface SettingsState {
    defaultTag: string;
    outputDirectory?: string;
    redactionMode: "reversible" | "irreversible";
    replacementMode: "fixed" | "labelled" | "blank";
    labelPrefix: string;
    caseSensitiveDefault: boolean;
    ocrEnabled: boolean;
    theme: "light" | "dark" | "system";
}
```

The groups above are conceptual. The shipped stores are `applicationStore`,
`documentStore`, `ruleStore` and `settingsStore` (`src/stores/`, zustand). The
shipped settings store (`settingsStore.ts`) holds:

| Field | Meaning |
|---|---|
| `settings` | The last `Settings` object loaded from or saved to the backend (56) |
| `replacementTag` | The fixed tag, from `default_redaction_tag` |
| `mode` | `RedactionMode` (`reversible` or `irreversible`) |
| `replacementMode` | A `ReplacementMode` object (`fixed`, `labelled { prefix }` or `blank { fill }`). Always sent with a job, so a format default (38.1.2) never replaces what the panel shows (D-165) |
| `labelPrefix` | The labelled prefix, default `RDT` |
| `caseSensitiveDefault` | Default case sensitivity for new rules |
| `outputDirectory` | Default output directory or `null` |
| `ocrEnabled` | OCR switch shown to the user (the backend default is authoritative once loaded, 56) |
| `formatOptions` | Per-format options (27.1) |
| `theme` | `light`, `dark` or `system`; a persisted value outside these is treated as `system` |

Sensitive original document values shall not be persisted in frontend state longer than necessary. A rendered page image requested for manual region drawing (80.3) is held only while the drawing view is open and is released when it closes, when the document is cleared and when a job starts.

# 8. Backend Command Interface
All React-to-Rust communication shall use typed Tauri commands.

Example commands:
```text
open_document
close_document
analyse_document
get_document_preview
add_rule
validate_rule
load_presets
save_custom_preset
scan_document
apply_redactions
cancel_job
save_redacted_document
create_recovery_file
restore_document
verify_redaction
get_application_settings
update_application_settings
```

**Registered commands (normative).** The application registers exactly the
following 51 commands (`src-tauri/src/lib.rs`, `generate_handler!`). No other
command is reachable from the frontend. `docs/IPC_SPEC.md` gives the request and
response shapes.

| Module (`commands::`) | Command | Purpose | Section |
|---|---|---|---|
| `document` | `open_document` | Validate and open the user-selected document. Its path must lie in the work folder the user chose (D-179) | 61 |
| `document` | `choose_work_folder` | Show the native folder picker and set the chosen folder as the authorised root; every path is refused until one is chosen (D-179) | 61 |
| `document` | `get_work_folder` | The chosen work folder, or none (D-179) | 61 |
| `document` | `close_document` | Close the document and clear session state | 7 |
| `document` | `analyse_document` | Report format, size and inspectable content | 11, 37.4 |
| `document` | `get_document_preview` | Segment text for the preview. For the open source document every match of the active rules and every scanned candidate value is masked with `•` (D-87); undetected text is plain. Other paths (redacted outputs) are shown as written | 12 |
| `document` | `read_original_docx` | The open Word document's bytes (base64), for the Original print preview (D-150). Takes no path | 54.6 |
| `redaction` | `build_redacted_preview` | Run the export's redaction into a private temporary folder and hold the result for viewing: no export, recovery file or password (D-150) | 54.6 |
| `redaction` | `render_redacted_page` | One page of the held redacted result as a PNG (D-150) | 80.3 |
| `candidates` | `scan_candidates` | Propose candidates for review with values kept in the backend (3.3.1, D-86) | 17, 59.2 |
| `rules` | `add_rule` | Validate and add one rule | 13 |
| `rules` | `validate_rule` | Compile and validate a rule without adding it | 13.0.1, 19 |
| `rules` | `suggest_label` | Derive a semantic label for an unlabelled rule | 13.1 |
| `rules` | `set_rules` | Replace the active rule set after validating every rule | 13 |
| `rules` | `list_rules` | Return the active rule set | 13 |
| `rules` | `load_presets` | Return the built-in presets with the user's own words merged in, the words folder, and each preset's word count and skip reason | 59, 59.8, 60 |
| `rules` | `open_presets_folder` | Show the words folder in the system's file manager (D-172). Takes no path | 59.8 |
| `rules` | `save_custom_preset` | Save the active rules as a named custom preset | 57 |
| `rules` | `list_custom_presets` | List saved custom presets | 57 |
| `rules` | `delete_custom_preset` | Delete a custom preset (D-32) | 57 |
| `rules` | `rename_custom_preset` | Rename a custom preset; a refused rename restores the original (D-32) | 57 |
| `rules` | `import_custom_preset` | Import a preset file after validating every rule (D-32) within the D-98 limits | 57, 59.6 |
| `rules` | `export_custom_preset` | Export a preset as `{ schema, kind, name, rules }` (D-32) | 57 |
| `redaction` | `scan_document` | Find matches without writing anything | 20 |
| `redaction` | `apply_redactions` | Run the redaction pipeline and write the output | 20, 38 |
| `redaction` | `cancel_job` | Cancel a running job by id | 22 |
| `redaction` | `save_redacted_document` | Save the redacted document to a chosen destination | 61.3 |
| `recovery` | `create_recovery_file` | Write the encrypted recovery container | 43, 47 |
| `recovery` | `restore_document` | Exact restoration with the SHA-256 check | 44.1 |
| `recovery` | `check_restore_match` | Report whether a document matches its container, and whether the container is rehydration-capable, before restoration | 6.3, 44.2.1 |
| `recovery` | `upgrade_recovery_file` | Migrate a container to format 4 by copy; refused while the format 4 writer is disabled | 48.5.5 |
| `recovery` | `recovery_v4_writer_enabled` | Report whether the format 4 writer is compiled in | 48.5 |
| `ai_assisted` | `reconcile_document` | Reconcile a returned document against its container | 45 |
| `ai_assisted` | `preview_rehydration` | Grouped, masked preview of the values a rehydration would restore (first character and length, context excerpts) | 46.6 |
| `ai_assisted` | `ai_assisted_restore` | Rehydrate a returned document with validated user decisions | 46 |
| `ai_assisted` | `rehydrate_document` | Alias of `ai_assisted_restore` under the CONOPS name (D-66) | 46, 10.2 |
| `reference` | `import_reference_list` | Import a TXT (one value per line) or CSV (first column) reference list under one label, held in memory for the open document (D-115) | 10.1, 59.6 |
| `reference` | `clear_reference_list` | Clear one reference list, wiping its values | 10.1, 59.6 |
| `reference` | `list_reference_lists` | Return each list's name, label and value count; never a value | 10.1, 59.6 |
| `redaction` | `get_match_evidence` | Return masked evidence for one scanned match on explicit request (D-115) | 17.1 |
| `verification` | `verify_redaction` | Re-open an output and re-run the rules | 69 |
| `settings` | `get_application_settings` | Read settings | 56 |
| `settings` | `update_application_settings` | Validate and write settings | 56 |
| `jobs` | `get_job_status` | One job's operation, state and segment counts (D-123) | 21, 23 |
| `jobs` | `list_jobs` | Running jobs and the last 32 finished (D-123) | 21, 23 |
| `rules` | `inspect_preset_file` | SHA-256 of a preset file and whether the user pinned it (D-129) | 59.6 |
| `rules` | `trust_preset_file` | Pin a preset file's SHA-256 (D-129) | 59.6 |
| `rules` | `untrust_preset_hash` | Remove a pin (D-129) | 59.6 |
| `regions` | `set_manual_regions` | Replace the drawn boxes for the open document after validating every box; returns the count held (D-143) | 80.2, 80.4 |
| `regions` | `clear_manual_regions` | Remove every drawn box for a document (D-143) | 80.4 |
| `regions` | `render_page_preview` | Render one page as a PNG for drawing boxes on, on explicit request (D-143) | 80.3 |

Custom commands need no capability entry; the frontend holds no filesystem
permission (D-02). Adding, removing or renaming a command is a change to this
table.

# 9. IPC Request and Response Requirements

All IPC payloads must be serializable.

Rust request and response models derive `Serialize` and `Deserialize`.

The shipped request and response (`src-tauri/src/commands/redaction.rs`) are:

```Rust
pub struct RedactionRequest {
    pub document_id: String,             // the validated document path
    pub mode: RedactionMode,
    pub replacement_tag: String,         // legacy fixed tag; ignored when replacement_mode is present
    pub output_path: String,
    pub password: Option<Secret>,        // required for a reversible job; zeroized on drop (53)
    pub format_options: FormatOptions,   // default when absent (27.1)
    pub replacement_mode: Option<ReplacementMode>, // absent: format default, then fixed tag (38.1.2)
    pub ocr_enabled: bool,               // absent means true (56)
    pub placeholder_config: Option<PlaceholderConfig>, // locked to the D-H values (40.2, D-100)
    pub residual_warnings_enabled: bool, // absent means true (59.7)
    pub residual_name_threshold: usize,  // absent means 2 (59.7)
}

pub struct RedactionResponse {
    pub job_id: String,
    pub match_count: usize,
    pub warning_count: usize,
    pub status: String,
    pub verification: Option<VerificationReport>,  // 70.1
    pub placeholders: Vec<PlaceholderSummary>,     // frontend-safe, 41.4
}
```

The rule set is not part of the request: it is the session's active rule set,
set through `set_rules` or `add_rule` and validated there. A job's replacement
mode is resolved by `RedactionRequest::resolved_replacement_mode`.

IPC requests must never trust frontend values without validation.

# 10. Tauri IPC Requirements

The 1.3 draft proposed thirteen conceptual commands for the rehydration
workflow. They were implemented as fewer commands, which are the normative
names (section 8):

| 1.3 conceptual command | Shipped as |
|---|---|
| `generate_placeholders`, `preview_placeholder_mapping` | Part of `apply_redactions` (20.1); the placeholder summaries are returned in `RedactionResponse.placeholders` |
| `validate_placeholder_configuration` | Validated inside `apply_redactions` (`placeholder::validation`); an invalid configuration is `INVALID_SETTINGS` |
| `import_modified_document`, `analyse_modified_document`, `reconcile_placeholders`, `get_reconciliation_report` | `reconcile_document`, which opens the returned document, authenticates the container and returns the reconciliation report (45.10) |
| `resolve_reconciliation_conflict`, `validate_restoration_decisions`, `restore_ai_modified_document`, `get_restoration_report`, `verify_restored_document` | `ai_assisted_restore` (alias `rehydrate_document`), which re-runs reconciliation, validates every decision, writes a new document, re-verifies it and returns the restoration report |

Requirements:

- Commands must use typed request and response structures.
- All security-sensitive validation must occur in Rust.
- The frontend must not receive decrypted recovery mappings.
- The frontend must not supply original sensitive values as restoration instructions.
- Large document processing must use the existing background job manager.
- Commands must validate document IDs and recovery IDs.
- Commands must reject stale or invalid job state.
- IPC payload sizes must be controlled.
- Cancellation must be supported where safe.
- Error messages must not expose original sensitive values.

A reversible job uses the existing commands `apply_redactions`, `save_redacted_document` and `create_recovery_file`. Placeholder (tag) generation is part of the redaction pipeline (20.1) and has no command of its own. Long-running commands (`scan_document`, `apply_redactions`, `verify_redaction`, `ai_assisted_restore`) take a `job_id`, register a `CancelToken` through `commands::JobGuard` and are cancellable with `cancel_job` (22). `ai_assisted_restore` accepts all four `ConflictDecision` values under the rules of 46.4 (owner decision D-68).

### 10.1. Detection commands

The first three commands below are registered (D-115, closing DEF-3 and DEF-4); `analyse_evidence` stays deferred as a research item (D-D):

```text
import_reference_list
clear_reference_list
get_match_evidence
analyse_evidence
```

Requirements:

- A reference list is scoped to one job and held in memory only (D-B). It is never written to disk, logged, or returned to the frontend.
- `get_match_evidence` returns bounded, short-lived evidence for one match on explicit request (see 17.1).
- `analyse_evidence` assigns a sensitivity weight from a scale the user provides or from deterministic, local rules. It must not call a remote service or a local model server (54.6, 76.21); a local model is a research item only (D-D).
- All four commands validate their inputs in Rust and use the background job mechanism (22) where the work is long.

Current behaviour (D-115): reference lists are held in the session for the open document and cleared when a document is opened or closed; their values are wiped on drop and feed `PipelineOptions.reference_values` and literal rules `reference:<name>:<position>` used by scan, apply, verification and the source preview mask. `get_match_evidence` is listed in section 8 under `redaction`.

### 10.2. Naming

The rehydration commands are named `reconcile_document`, `ai_assisted_restore` and `rehydrate_document` (owner decision D-66: `rehydrate_document` is the CONOPS-vocabulary alias and delegates to `ai_assisted_restore` with no logic of its own). The 1.3 provisional name `restore_ai_modified_document` is withdrawn. The module name `commands::ai_assisted` is retained; it does not denote a third redaction mode (38).

# 11. Document Abstraction

Each supported document type shall implement a common document interface.

Conceptual Rust trait:
```Rust
pub trait DocumentAdapter {
    fn open(path: &Path) -> Result<Self, RedactifyError>
    where
        Self: Sized;

    fn extract_content(&self)
        -> Result<Vec<ContentSegment>, RedactifyError>;

    fn apply_redactions(
        &mut self,
        redactions: &[ResolvedRedaction],
    ) -> Result<(), RedactifyError>;

    fn sanitize_metadata(
        &mut self,
    ) -> Result<(), RedactifyError>;

    fn save(
        &self,
        destination: &Path,
    ) -> Result<(), RedactifyError>;

    fn verify(
        &self,
        rules: &[RedactionRule],
    ) -> Result<VerificationReport, RedactifyError>;
}
```

The trait above is conceptual. The shipped trait is
`formats::traits::DocumentAdapter` and is normative:

| Method | Role |
|---|---|
| `format_name()` | Stable adapter name, recorded as provenance (`format_metadata.adapter`, 44.3) |
| `set_cancel_token(&CancelToken)` | Lets long reads (OCR) honour cancellation (22) |
| `open()` | Parse the document already bound to the adapter |
| `segments()` | The content segments (12) |
| `location_for_offset(segment_id, offset)` | The precise `DocumentLocation` of a match |
| `replace_segment(id, content)` / `replace_segment_tagged(id, replacements)` | Write a segment's redacted text; the tagged form carries each replacement's span so a format can fit it (29.1, 30) |
| `restore_segment(id, pairs)` | Put original values back for a tag/original pair list (43.3, 46) |
| `sanitize_metadata()` | Apply the format's metadata policy (D-23) |
| `finalise_for_output(reversible)` | Last change before save; DOCX strips its fit markers when nothing will restore the document (D-27) |
| `save(destination)` | Write the document |
| `unsupported_content()` / `unsupported_content_messages()` | Content the adapter cannot inspect (37.4) |
| `low_confidence_ocr_words(threshold)` | OCR words below a confidence threshold (35, 59.7) |
| `metadata_fields()`, `metadata_inspectable()`, `annotations_fields()`, `annotations_inspectable()` | Inputs to verification (69) |
| `raw_container_bytes()`, `raw_content_inspectable()` | Raw-object verification (69) |
| `ocr_checked()`, `verification_warnings()` | Verification report inputs (70.1) |

Verification is a separate stage (`verification/`), not an adapter method.

# 12. Content Segment Model
Extracted content must be converted into a common internal representation.
```Rust
pub struct ContentSegment {
    pub segment_id: String,
    pub content: String,
    pub location: DocumentLocation,
    pub segment_type: String,   // a format-defined name such as "paragraph" or "pdf_ocr_word"
}
```
The shipped `DocumentLocation` (`models.rs`) has exactly the six variants below.
```Rust
pub enum DocumentLocation {
    TextOffset {
        start: usize,
        end: usize,
    },

    Pdf {
        page: u32,
        bounds: BoundingBox,
    },

    Spreadsheet {
        sheet: String,
        cell: String,
    },

    Word {
        paragraph: usize,
        run: usize,
    },

    PowerPoint {
        slide: usize,
        shape: usize,
    },

    Image {
        page: Option<u32>,
        bounds: BoundingBox,
    },
}
```

## 12.1. Page count

`open_document` returns `page_count`: the document's real page count, not the
number of content segments. A PDF's properties block is a segment but not a page,
and a Word or text document's paragraphs or lines are segments but not pages. A
format that has no pages reports 0. The interface shows a page count only when it
is greater than 0. Evidence: `src-tauri/tests/page_count.rs`.

# 13. Redaction Rule Model
```Rust
pub struct RedactionRule {
    pub id: String,

    pub name: String,

    pub pattern: String,

    pub match_type: MatchType,

    pub case_sensitive: bool,

    pub whole_word: bool,

    pub enabled: bool,

    /// A per-rule replacement override; `None` uses the job's mode.
    pub replacement: Option<String>,

    pub category: RuleCategory,

    pub priority: u32,

    /// Detection confidence carried by preset rules (0.95 when a validator
    /// passes, 0.75 otherwise); `None` for custom rules.
    pub confidence: Option<f32>,

    /// A short generic noun naming the kind of value this rule matches,
    /// such as `SSN` or `CARD`.
    ///
    /// Used when the job's replacement mode is `labelled`. `None` means the
    /// rule has no label of its own; the label is then resolved as in 13.1.
    /// An empty or whitespace-only label is rejected (D-28). Optional so a
    /// rule saved by an earlier version deserialises unchanged.
    pub label: Option<String>,
}
```


### 13.0.1. Label and prefix constraints

A label, when present, must:

- Be non-empty after trimming.
- Be at most 32 characters.
- Contain only ASCII letters, digits and the hyphen.

A label that breaks a constraint is rejected with `InvalidRule` when the rule is
validated, and the message names the constraint that failed. A rule is never
accepted with a label that cannot be used. A label that repeats the rule's own
pattern (and so would disclose the value it hides) is also refused
(`label_discloses_pattern`, `engine/replacement.rs`); a derived label that would
do so is withheld (13.1). The check does not apply to a built-in preset rule
whose identifier, pattern and label are unchanged: its label is fixed in the
preset table and names a kind of value, such as `INVOICE` or `PASSWORD`, that its
own pattern may mention (D-144). Any other rule is checked.

A tag prefix (section 38.1), when non-empty, must satisfy the same three
constraints. An empty prefix is valid and means the tag carries no prefix. A
prefix that breaks a constraint is rejected with `InvalidSettings` when the
setting or the job request is validated.

### 13.0.2. Detection extensions

Every field below is optional and defaults so that a rule saved by an earlier version deserialises unchanged, exactly as `label` does.

```Rust
pub struct RedactionRule {
    // existing fields unchanged ...

    pub rule_version: Option<u32>,
    pub high_risk: Option<bool>,                    // default false
    pub rehydration_eligible: Option<bool>,         // default per category policy (46.6)
    pub validator: Option<String>,                  // identifier of a built-in validator
    pub reference_list: Option<String>,             // job-scoped list name
    pub context: Option<ContextRule>,               // label-context, proximity, keyword window
}
```

A built-in preset that does not use these fields behaves exactly as before. The preset JSON schema stays at `schema_version` 1 for existing presets; extended presets state their own schema version. Import validation (FR-015) rejects an unknown schema version with a clear message.

Status in release 1:

- Current behaviour (D-95): token-group approval (`excluded_placeholders`), the credential ineligibility table (`restoration::INELIGIBLE_LABELS`, `PreviewGroup.eligible`) and per-tag extra entries (`extra_occurrences`) are implemented. The Python reference engine carries `high_risk` only (D-64, WP1 Q-K: user-marked, never set by a preset).
- Current behaviour (D-120): `rule_version`, `validator`, `reference_list` and `context` are checked wherever a rule is accepted (validate, add, set, preset save and import): `rule_version` is at least 1; `validator` is one of `luhn`, `tfn`, `abn`, `bsb` and sets a custom rule's scan confidence (0.95 pass, 0.75 fail) as for presets; `reference_list` is 1 to 64 of `[A-Za-z0-9_-]` and is stored, not yet used for matching (lists apply by label, D-115); a rule carrying `context` is refused, because rule-level context rules are not built (candidate keyword windows are, 59.5).
- Current behaviour (D-98): preset import is limited to 1 MiB, 1 000 rules and `schema` 1.

## 13.1. Semantic label derivation

A custom rule's label is written into the document (section 38.1.1), so it must
name the *kind* of value without naming the value. `engine/semantic.rs` derives
a suggested label **once per rule** from the pattern and the document text, for
the rule editor (`suggest_label`):

1. a WordNet-derived supersense lookup of the pattern's head keyword;
2. simplified Lesk against the candidate glosses;
3. an in-context part-of-speech vote over every occurrence of the keyword;
4. punctuation-and-shape cues as a last resort.

The first confident stage wins. The vocabulary is fixed at eleven labels:
`DOC`, `AMOUNT`, `ORG`, `PERSON`, `PLACE`, `TIME`, `EVENT`, `IDEA`, `ACTION`,
`NOUN` and `CODE` (D-20).

In `labelled` mode, irreversible and reversible alike, a rule's label is resolved
by one chain (D-100, replacing the D-19/D-20 chain): the rule's own label,
upper-cased, when it is a valid category; otherwise the built-in category map
(`placeholder::PlaceholderConfig::default().categories`, by rule category); otherwise
`ENTITY`. Every rule therefore receives a numbered tag in `labelled` mode; the
job's fixed tag is not written there. The semantic category above is only a
suggestion the interface pre-fills and the user may accept or override
(`suggest_label`, section 8); it is not applied unless the user saves it as
the rule's label. Name-derived labels were removed (D-113).

Derivation is per **rule**, never per occurrence: two occurrences of one pattern
must not receive different labels, or the tags would differ for the same value
and leak the difference. It is local and deterministic — the lexicons are
embedded at compile time, nothing touches the network, no document text is
logged, and the same input always produces the same label. The lexicons
(`engine/resources/*.tsv`, about 5.9 MB) and the `rust_stemmers` dependency
exist for this stage alone.

# 14. Rule Match Types
```Rust
pub enum MatchType {
    Literal,
    Phrase,
    Regex,
    Preset,
}
```

The pattern of a `Regex` or `Preset` rule is a regular expression; the pattern of
a `Literal` or `Phrase` rule is literal text and is escaped before compilation.
A built-in preset rule is case-sensitive (59.1); a user's own-words rule (59.8)
ignores case.

# 15. Rule Categories
```Rust
pub enum RuleCategory {
    Custom,        // default
    Pii,
    Financial,
    Contact,
    Credential,
    Organisation,
    Legal,
    Project,       // D-118
}
```

This is the shipped enum (`models.rs`). `Legal` is defined by owner decision
D-M (A): its domain, labels and rehydration policy are in 59.2.2. A `Project`
category is shipped with the Project preset (59.5; D-118, closing DEF-1).

# 16. Pattern Matching Engine

The engine shall support:
- Literal matching.
- Phrase matching.
- Case-insensitive matching.
- Case-sensitive matching.
- Whole-word matching.
- Unicode-aware matching.
- Regular expressions.
- Multi-line patterns.

The matching engine must operate on normalized content while retaining mappings to original document coordinates.

Normalisation is NFC. In addition, soft hyphens (U+00AD), zero-width characters (U+200B to U+200D, U+2060, U+FEFF) are ignored, and no-break and fixed-width spaces (U+00A0, U+2000 to U+200A, U+202F, U+205F, U+3000) are read as a space, so none of them can hide a value from a rule. A match still maps to the original bytes (`engine/normalize.rs`, F23).

**Current behaviour** (`engine/matcher.rs`). A job compiles its rules once, as a `CompiledRules` set, and reuses them for every segment, every verification input and every residual-risk check; each rule is compiled on first use, in rule order, so an invalid rule fails at the same point as before. The set belongs to the job and is dropped with it: there is no process-wide cache, because compiled literals hold rule values, including reference-list values (59.6). A literal or phrase rule that is case-sensitive, not whole-word, has no value group and is at most `MAX_PATTERN_LEN` bytes, which includes every reference-list rule, is found by one Aho-Corasick automaton (`aho-corasick` 1.1, contiguous NFA, standard match kind, overlapping search) in a single pass over the segment. Each such rule then keeps its own leftmost non-overlapping occurrences, which is what its escaped regex would have found, and widens them to whole words as before. Spans are produced in rule order, so overlap resolution (18) receives the same input as before. Every other rule runs as its own regex. Case-insensitive literals stay on the regex path because the automaton folds ASCII case only, while the rule engine folds Unicode case. Measured on `test.docx` (235 segments, 35 preset rules) by `examples/bench_matching.rs`, matching takes 6.0 s with no reference list when every rule is recompiled for every segment, and 0.11 s with the compiled set. With 100 000 reference values it takes 714 s with per-segment compiling, 6.6 s with the compiled set alone, and 1.35 s with the automaton. The output is identical on every path.

# 17. Match Result Model
```Rust
pub struct MatchResult {
    pub match_id: String,
    pub rule_id: String,
    pub location: DocumentLocation,
    pub replacement: String,
    pub confidence: Option<f32>,          // EXISTS-V
    pub preset_id: Option<String>,
    pub rule_version: Option<u32>,
    pub category: Option<RuleCategory>,
    pub confidence_band: Option<ConfidenceBand>,   // High | Medium | Low
    pub confidence_kind: Option<ConfidenceKind>,   // Rule | Validator | Context | Ocr
    pub review_status: Option<ReviewStatus>,       // Preselected | Candidate | Rejected | Approved
    pub high_risk: Option<bool>,
}
```
The frontend-facing result shall not contain the original matched value. The one
exception to values staying in the backend is the Word print preview of 54.6 (D-150),
which is not part of a match result.

**Current behaviour.** `MatchResult` (`models.rs`) carries `match_id`, `rule_id`,
`location`, `replacement` and `confidence`, and no original value. Since D-115
(closing DEF-4) a scan also fills `preset_id`, `category`, `rule_version`,
`confidence_band` (high at 0.90 or more, medium at 0.75 or more, otherwise low)
and `confidence_kind`; a preset rule with a validator scores 0.95 when it passes
and 0.75 when it fails. `review_status` and `high_risk` are not carried on a match.
Current behaviour (D-95): token-group approval (`excluded_placeholders`), the credential ineligibility table (`restoration::INELIGIBLE_LABELS`, `PreviewGroup.eligible`) and per-tag extra entries (`extra_occurrences`) are implemented.

**Candidates.** The engine produces `Candidate` records
(`engine/candidates.rs`): `index`, `value`, `kind` (one of `Email`, `Phone`,
`Url`, `Person`, `Organisation`, `Acronym`, `CodeName`, `Identifier`, `Term`),
`score` (a capped noisy-OR of fixed signal weights, at most 0.99), `count`,
`reasons` (a fixed vocabulary of reason codes), `suggested_label`, `variants`
and `group`. The backend applies `min_score` before returning. A candidate is
not a match: it becomes one only when the user adds it as a rule.

No candidate value crosses IPC (D-86). `scan_candidates` keeps each value in
`Session.candidate_values` under a sealed id `candidate-<scan>-<index>` and
returns `CandidateDto`: `index`, `rule_id`, `kind`, `score`, `count`, `reasons`,
`suggested_label`, `group`, `value_length`, `variant_count` and up to three
`excerpts` (40 characters each side) in which every candidate value and variant
is replaced by `•`, one per character. A ticked candidate is sent as a rule
with that id and an empty pattern; `validate_rule`, `add_rule`, `set_rules` and
`save_custom_preset` fill the pattern in, an unknown sealed id is refused with
`INVALID_RULE`, and `list_rules` returns the pattern blank. The label-disclosure
check runs in the backend. Residuals: the text around a value in an excerpt is
the document's own text, as the source preview sends undetected text (D-87); a saved custom
preset stores the value on disk and returns it when presets are loaded.

### 17.1. Evidence and review rules

- A match shows its preset, rule identifier and version, category, confidence band and its kind, source location and proposed tag.
- Supporting evidence (the matched pattern, the validator result, short nearby context, OCR confidence) is available through a settings toggle and through `get_match_evidence`. Context excerpts are bounded, short-lived, never logged and never persisted.
- A high-confidence match is **preselected** for approval and can be deselected. A confidence score never authorises a destructive change by itself.
- Candidate and ambiguous matches are shown unselected. A low-confidence OCR match is never preselected.
- Wording in the interface is "candidate sensitive information for user review". Redactify does not claim complete detection or anonymity.

Currently, the candidate review (`CandidateReview.tsx`) pre-ticks a candidate whose score is at least 0.8 and leaves the rest unticked; the user can untick any of them, and nothing is redacted until the user adds the ticked candidates as rules. Since D-115 the scan result shows each match's preset, category and confidence band; the setting `show_match_evidence` (off by default) adds an Evidence action that calls `get_match_evidence`. Evidence gives the pattern kind, the pattern (withheld for literal and phrase rules, whose pattern is the value), the validator and its result, and a short excerpt in which every match is masked. Evidence is held in the session for the open document only. OCR words carry their own band (35).

# 18. Overlapping Matches
The redaction engine must resolve overlaps deterministically.

Default priority:

**1.** Explicit rule priority.
**2.** Longer match.
**3.** More specific match type.
**4.** Earlier start position.
**5.** Stable rule ID ordering.

Example:
```Text
Rule A: "John"
Rule B: "John Smith"

Input:
John Smith

Selected:
John Smith
```
The engine shall not apply multiple replacement operations to the same region.

A match that loses to a partly overlapping winner is not dropped: the winner is extended over the part of it no other winner covers, up to the next winner, and keeps its own rule (D-185). Nothing a rule matched is left in the output.

# 19. Regular Expression Security
User-provided regular expressions can cause resource exhaustion.

The implementation must:

- Validate regex syntax before execution.
- Apply practical pattern size limits.
- Apply input size limits where necessary.
- Prevent unbounded execution.
- Avoid regex engines vulnerable to catastrophic backtracking where practical.
- Allow regex rules to be disabled.

Invalid regex input shall not crash the application.

**Current behaviour.** Rules compile with `fancy-regex` 0.14 (`engine/matcher.rs`),
adopted so the authoritative look-around patterns of the Python presets compile
(D-65). A pattern without look-around or back-references is delegated to the
`regex` crate's linear-time engine; a pattern that uses them runs on
`fancy-regex`'s backtracking engine. Limits: a pattern is at most 4 096 bytes
(`MAX_PATTERN_LEN`), a document is at most 512 MiB, and a compile or match error
is reported as `REGEX_ERROR` without crashing. Every rule compiles through
`engine::matcher::build` with explicit limits (D-93): at most 1 000 000
backtracking steps per match call (`BACKTRACK_LIMIT`), a 10 MiB compiled size
and a 2 MiB lazy-DFA cache for the linear-time engine. A pattern that exceeds
the backtracking limit stops the job with `REGEX_ERROR`, naming nested
repetition and look-arounds as the cause; the pattern and the text are never
echoed. A rule is compiled once per job (16), so these limits apply once per
job rather than once per segment; a compile error is not cached and is reported
again on the next use. A literal rule that is searched by the Aho-Corasick
automaton (16) is never compiled as a regex; the automaton runs in time linear
in the text plus the matches, with no backtracking. A literal longer than
`MAX_PATTERN_LEN` is not searched by the automaton, so the compiled-size limit
still applies to it. A failure to build the automaton is reported as
`RESOURCE_LIMIT_EXCEEDED`.

# 20. Redaction Pipeline
```Text
Load File
   │
   ▼
Validate File
   │
   ▼
Detect File Type
   │
   ▼
Create Format Adapter
   │
   ▼
Extract Content
   │
   ▼
Normalize Searchable Content
   │
   ▼
Execute Rules
   │
   ▼
Resolve Overlaps
   │
   ▼
Generate Match Map
   │
   ▼
User Review
   │
   ▼
Apply Redaction
   │
   ▼
Sanitize Metadata
   │
   ▼
Generate Recovery Data
   │
   ▼
Write Output
   │
   ▼
Verify Output
   │
   ▼
Report Result
```

## 20.1. The replacement step

Between "Resolve Overlaps" and "Generate Recovery Data", each resolved span is
replaced by the placeholder its mode calls for (section 38.1):

```Text
Resolve Overlaps
   │
   ▼
For each span, choose the placeholder
   │
   ├── Fixed    -> the job's configured tag
   ├── Labelled -> "[" + prefix + "-" + label + "-" + number + "]"
   │               (the "prefix-" part is omitted when the prefix is empty);
   │               the label is resolved as in 13.1 (rule label, built-in
   │               category map, else ENTITY; D-100), so every rule has one
   └── Blank    -> one blanking character per matched character
   │
   ▼
Record the placeholder in the recovery entry
```

Metadata fields are matched and replaced by the same step, after body content
(section 38.1.1.1).

The placeholder chosen is recorded in the recovery entry, so restoration knows
what to search for (section 43.1). A written placeholder is never re-scanned by
any rule in the same job.

# 21. Processing Job Model
Long-running operations must use background jobs.

Example:
```Rust
pub struct ProcessingJob {
    pub id: String,
    pub state: JobState,
    pub progress: f32,
    pub operation: JobOperation,
}
```
States:
```Rust
pub enum JobState {
    Queued,
    Running,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
}
```

**Current behaviour (D-123).** A long command runs on a Tauri async
worker, takes a caller-chosen `job_id` and registers through
`commands::JobGuard`, which now names the job's `JobOperation` (`scan`,
`redact`, `verify`, `restore`) and records it in the session's job registry
(`commands/jobs.rs`). `JobState` is `running`, `completed`, `failed` or
`cancelled`: `JobGuard::complete` marks success, and a guard dropped without it
records `failed`, or `cancelled` when the token was cancelled. `Queued` and
`Cancelling` are not produced. Progress is a count of segments done out of
segments total, carried by the `CancelToken`; the pipeline and the scan count
segments, while verification and restoration report no total (indeterminate).
`get_job_status` and `list_jobs` query the registry (running jobs and the last
32 finished), and the `job-progress` event reports changes at most once per
percent. The interface shows a percentage once counts arrive. A status carries
an id, an operation, a state and two counts, never content.

# 22. Cancellation
The following operations should be cancellable:
- Document scanning.
- OCR.
- Redaction analysis.
- Large file conversions.
- Verification.

Cancellation must leave the source file unchanged.

Partially written output files must be:
- Deleted; or
- Marked incomplete and never presented as successful output.

**Current behaviour.** The pipeline checks the job's `CancelToken` before each stage,
between segments and inside the OCR loop; a cancellation surfaces as
`CANCELLED`, and the source file is never written. The recovery container is
written to a temporary file and renamed, so a cancelled or failed container
write leaves nothing. The document output is written to a
hidden staging file beside the destination, verified there, and moved into
place only after every later stage has run and the job was not cancelled; an
error or cancellation deletes the staging file, and a reversible job whose
recovery file cannot be written deletes its output (D-92). An output whose
verification completes but does not pass is kept for inspection, reported as
not verified, and Export stays disabled, so it is never presented as
successful.

# 23. Processing Job Requirements

The job registry and `JobOperation` of section 21 (D-123) serve the commands of
section 10 through the `JobGuard` mechanism.

Requirements:

- Long-running reconciliation must not block the UI thread.
- Progress must be reported (segment counts for scans and redaction jobs; indeterminate for verification and restoration, D-123).
- Cancellation must be supported where safe.
- Cancelled restoration must not leave a final output file that appears complete.
- Temporary files must be cleaned up.
- Job state must be validated before accepting user decisions.
- Stale reconciliation results must not be applied to a different document.

# 24. Supported Document Formats
Required formats:
```text
.pdf
.txt
.csv
.json
.md
.docx
.xlsx
.pptx
.html
.htm
.tif
.tiff
.jpg
.jpeg
.png
```
The application also accepts `.tsv` (CSV adapter), `.markdown` (Markdown),
`.xlsm` (XLSX adapter; macros are never executed), `.bmp` and `.gif` (image
adapter): 20 extensions in all (`formats::SUPPORTED_EXTENSIONS`).

Actual file signatures must be validated where applicable. The application must not trust file extensions alone.

Currently, a binary signature (PDF, PNG, JPEG, GIF, BMP, TIFF, ZIP-based OOXML) selects the adapter and wins over the extension. A structured extension whose parser fails is `CORRUPTED_DOCUMENT`, never a text fallback (D-13). Current behaviour (D-97): a signature/extension mismatch is warned on open and in the job report (`formats::extension_mismatch_warning`).

# 25. TXT Processing

TXT processor requirements:
- UTF-8 support.
- Preserve line structure.
- Detect encoding errors.
- Search content by character ranges.
- Preserve line endings where practical.

# 26. CSV Processing

CSV files shall be parsed structurally.
Do not perform naive string replacement on the raw CSV document.
Internal representation:
```Rust
struct CsvCell {
    row: usize,
    column: usize,
    value: String,
}
```
Redaction should only modify applicable cell contents.
CSV output must remain syntactically valid.

# 27. JSON Processing

JSON files shall be parsed into a structured representation.

Requirements:
- Support nested objects.
- Support arrays.
- Support string values.
- Optionally support matching property names.
- Preserve valid JSON output.

Possible options:
```Text
redact values only
redact property names
redact complete property
```

## 27.1. Format options

`FormatOptions` carries what a search covers for each format. It is persisted in
the settings file and travels with the job request, so a per-format choice
survives a restart and reaches the engine with the job:

| Option | Effect |
|---|---|
| `json_property_names` (stored as `json_keys`) | Match JSON property names, not only values (section 27) |
| `markdown_code` | Include fenced and inline code (section 28) |
| `markdown_urls` | Include link targets and image paths (section 28) |
| `html_scripts` (stored as `html_sanitize_scripts`) | Include the text of `<script>` elements and remove the element, so the output cannot run it (section 33) |
| `html_comments` (stored as `html_sanitize_comments`) | Include HTML comments and remove them, so the output cannot show them (section 33) |
| `markdown_front_matter` | Include a leading YAML front-matter block (section 28) |
| `ocr_language` | The OCR language, default `eng`. Only Latin-script recognition is bundled, so the value is recorded for the report rather than used to select a model (section 34) |

Every boolean option is off by default. The conservative reading applies —
code, URLs, front matter, property names and comments are left alone unless the
user asks for them, because including them changes what the document means to a
reader.

The OCR switch is **not** a format option. It is the single settings field
`ocr_enabled` (section 56), default on, which reaches a job as
`RedactionRequest.ocr_enabled`: the bundled engine is a core capability
(section 2.1), so an absent field must not leave every picture uninspected for a
user who upgrades.
The names in parentheses are the field names the settings file, the job
request and the frontend types actually carry; the first column is the name
this section uses.


# 28. Markdown Processing

Markdown processing must distinguish:

- Text content.
- Code blocks.
- Inline code.
- URLs.
- Image paths.
- Metadata/front matter where supported.

Configuration should determine whether code blocks and URLs are included in redaction.

# 29. PDF Processing

PDF support is security critical.

The PDF subsystem must:
- Extract visible text.
- Retain text coordinates.
- Support page-based matching.
- Detect scanned pages.
- Invoke OCR for image-only pages.
- Apply permanent redaction.
- Remove redacted content rather than applying only visual overlays.
- Remove matching content from searchable text.
- Sanitize metadata.
- Inspect annotations.
- Inspect comments.
- Inspect form fields.
- Inspect embedded files where supported.

Data the rules cannot reach is deleted from the output, not only unlinked (D-135):
attached files wherever they are referenced (the name tree, file-attachment
annotations and associated files), XMP metadata on the document, pages and other
objects, form fields and non-link annotations. Every object the trailer no longer
reaches is then dropped before the file is written
(`src-tauri/tests/pdf_attachment_removal.rs`). The attached content is not
inspected or redacted; it is removed, in reversible jobs too, and the redacted PDF
does not carry it.

Redaction verification shall attempt to confirm that sensitive content cannot be:
- Selected.
- Copied.
- Text-extracted.
- Located in metadata.
- Located in annotations.
- Located in supported embedded document structures.
- Located in the decoded bytes of any object or stream in the file.

Metadata strings (the Info dictionary, XMP, bookmarks, annotation `/Contents`,
form field values and embedded file names) pass through the same rules and the
same numbering as body content (section 38.1.1.1). Text extraction alone does not
satisfy this section: a document whose extracted text is clean can still carry
the original value in its Info dictionary.

Current behaviour (`formats/pdf.rs`):

- The `/Info` dictionary is kept, and its values pass through the rules; values no rule matched are kept (D-23). Bookmark titles (`/Outlines`, walked pre-order with loop protection) are redacted and written back to the outline items, and are scanned by verification (D-25).
- Text is read through its font: `/ToUnicode` or `/Encoding`, for literal and hexadecimal strings and for simple and composite (CID) fonts. Every content stream of a page is searched and rewritten. Text whose font does not say which characters it draws is reported by page (`UNSUPPORTED_OBJECT`, D-168).
- Text drawn through a form XObject is searched like page text: on opening, each form that holds text is drawn into the page and its copy is dropped. A page whose form cannot be read is reported (`UNSUPPORTED_OBJECT`, D-170).
- A page is treated as scanned when it has no text layer, only an invisible text layer, or images covering at least half of it. Its placed images are decoded (DCT, raw Flate and unfiltered 8-bit RGB or grey, ICC-based with 1 or 3 components), read by OCR, matched words are painted out of the pixels, and the image XObject is rewritten at save. A stream that cannot be rewritten aborts the save rather than shipping the original pixels; an image that cannot be decoded stays reported as uninspected content (D-31).

## 29.1. Variable-length replacement in PDF

The application writes `Labelled` tags in a PDF by default, as in every other
format (section 38.1.2, D-166). A `Fixed` or `Labelled` replacement differs in
width from the text it replaces, and the PDF subsystem must:

1. Remove the matched text from the content stream first, then draw the
   replacement. A replacement drawn over unremoved text is an overlay and does
   not satisfy section 29.
2. Rewrite only the affected line.
3. Redraw that line in a metric-compatible substitute font where the original
   font is not embedded or is embedded only as a subset (for example Liberation
   Serif for Times New Roman, Carlito for Calibri, Caladea for Cambria). Each
   substitution is listed in the verification report.
4. Keep a justified line at its original width by redistributing word gaps. A
   line that cannot fit may extend into the right margin, up to a configured
   limit.
5. Re-centre a centred line about its original midpoint. A display-size line may
   be scaled down so that it stays clear of neighbouring graphics.
6. Record one `LAYOUT_ADJUSTED` warning per line whose geometry, spacing or font
   size differs from the original (section 70).

Currently, item 3 uses the installed system fonts located through `font-kit`
(`formats/system_fonts.rs`), with the standard-14 fonts as the fallback, rather
than bundled Liberation, Carlito or Caladea files; a substitution is reported as
`FONT_SUBSTITUTED`. Item 4's margin limit is 5 % of the page width
(`TAG_MARGIN_FRACTION`). A tag is drawn at the value's width, except that a tag
on a body line that would be drawn below 6 pt is raised toward 6 pt into the
margin limit, never past a line clip or the page border (legibility floor,
owner decision D-26). A justified line whose tag cannot fit may therefore move
its right edge; the measured case is recorded in D-51 and the engine reports it
as `LAYOUT_ADJUSTED`.

Reversible restoration of such a document is supported textually: the value returns, but the line keeps the geometry the replacement gave it (section 43.3).

# 30. DOCX Processing

DOCX is a ZIP-based Open XML container.

The processor must inspect relevant XML content including:
```Text
document.xml
header XML
footer XML
comments
footnotes
endnotes
document properties
relationships
```
Text can be fragmented across multiple XML runs.

Matching must therefore operate on reconstructed logical text while retaining a mapping back to XML nodes.

Current behaviour (`formats/docx.rs`, `formats/tag_fit.rs`): segments are per paragraph, and `DocumentLocation::Word` names the real run a match came from. A written tag is fitted to the run so it does not re-wrap the paragraph (reduced `w:sz`, with a 9 pt floor), and the fit is recorded in an XML comment so a reversible job can undo it exactly; an irreversible job's output has those comments removed before save (D-27). Every `docProps/core.xml` property is blanked whether or not a rule matched (D-23), and so are the string values of `docProps/app.xml` and `docProps/custom.xml`. Embedded raster images are read by OCR and matched words painted out (36). In a reversible job the original `docProps/*` parts and any `word/media/*` image the job changed are kept in the encrypted payload and written back on restore (43.4, D-74, D-75).

Current behaviour (D-127): run text is decoded from XML character references before matching (`Smith &amp; Sons` is matched as `Smith & Sons`), and each edit is spliced into the raw XML through a decoded-to-raw offset map, so a replacement or restored value is encoded exactly once and untouched text stays byte-identical. Before D-127 a value containing `&`, `<`, `>` or a quote was not matched, and so not redacted.

# 31. XLSX Processing

XLSX processing shall support:
- Worksheets.
- Shared strings.
- Inline strings.
- Comments.
- Hidden worksheets.
- Workbook metadata.

The user should be warned when redaction modifies formulas.

Currently, the formula warning fires only when a replaced text node begins with `=`. A formula held in `<f>` whose cached value is in `<v>` is not matched, so the warning does not cover it (72.2).

Current behaviour (D-127): cell text is decoded from XML character references before matching (`Smith &amp; Sons` is matched as `Smith & Sons`), and a replacement or restored value is encoded exactly once and untouched text stays byte-identical. Before D-127 a value containing `&`, `<`, `>` or a quote was not matched, and so not redacted. A replaced cell also no longer has its other references escaped twice.

# 32. PPTX Processing

PPTX processing shall support:
- Slide text.
- Text shapes.
- Tables.
- Speaker notes.
- Comments where supported.
- Hidden slides.
- Document properties.

Matching must account for text being divided across XML elements.

Current behaviour (D-127): run text is decoded from XML character references before matching (`Smith &amp; Sons` is matched as `Smith & Sons`), and each edit is spliced into the raw XML through a decoded-to-raw offset map, so a replacement or restored value is encoded exactly once and untouched text stays byte-identical. Before D-127 a value containing `&`, `<`, `>` or a quote was not matched, and so not redacted.

# 33. HTML Processing

HTML must be parsed using an HTML parser. Do not use simple regular expressions to interpret HTML structure. Inspectable elements should include:
- Visible text.
- title.
- Metadata.
- Comments.
- Selected attributes.
- URLs.

Optional sanitisation may remove:
- Scripts.
- Hidden elements.
- Comments.
- Metadata.

Span and encoding rules (D-116):
- Each text run and attribute value is located in the source by walking the source alongside the parser's decoded text: character references (named, decimal, hexadecimal) and CRLF or CR line endings are followed, and the pieces of one text node are one run.
- Attribute names are matched without regard to case.
- Replacement and restored text is written back encoded (`&`, `<`, `>` in text; also `"` and `'` in attribute values); script, style and comment bodies are raw and written as they are. A run that used CRLF keeps CRLF.
- A document in which any span cannot be located is refused, because a replacement could land on the wrong bytes and leave part of a value behind.

# 34. OCR Processing

OCR must operate locally.

OCR pipeline:
```Text
Input Image
   │
   ▼
Image Decode
   │
   ▼
Image Preprocessing
   │
   ├── Rotation correction
   ├── Scaling
   ├── Contrast adjustment
   └── Noise reduction
   │
   ▼
OCR
   │
   ▼
Text + Bounding Boxes
   │
   ▼
Rule Matching
   │
   ▼
Image Redaction
```
OCR results should include:
```Rust
pub struct OcrWord {
    pub text: String,
    pub bounds: BoundingBox,
    pub confidence: f32,
}
```

**Current behaviour.** OCR is the bundled `ocrs` engine (Cargo feature `ocr`, on by
default) with its models in `src-tauri/models/`; it is invoked for standalone
images (`formats/image.rs`, `formats/ocr.rs`) and for scanned PDF pages (29).
`OcrWord` matches the model above. The PP-OCRv6 tiny model finds the text
(`formats/ocr_detect.rs`, D-171), and `ocrs` groups it into lines and reads it. Both
models run locally in `rten`. The detector sees a page with its long side at 1280
pixels, a strip at up to 4000 pixels, and never an enlarged image. Every use of OCR
shares this step: manual rules, candidate detection (59), and pictures in Office
documents. The decoded image is otherwise not altered: the preprocessing stage (rotation correction, scaling, contrast
adjustment, noise reduction) is deferred (DEF-7). OCR honours the job's
`CancelToken` (`recognise_with_cancel`). The single switch is `Settings.ocr_enabled`
(56).

A transparent image is composited onto white before it is read, as a viewer
shows it (F29). On a PDF page that is not treated as a scan (29), placed images
are not read by default; a `GENERAL` warning names those pages, and verification
still passes. The format option `pdf_ocr_all_pages` (Settings, **PDF: run OCR on
every page**, off by default) sends every page that places an image to OCR
(D-180).

**Current behaviour (D-122).** No preprocessing step runs. Deskew and upscaling were built and measured on the generated OCR word image (`formats::ocr::test_support`): the engine already reads the clean word, the word at a quarter size and the word rotated up to 12 degrees, while the preprocessing found nothing more and lost the word in three cases. The code was removed; preprocessing stays deferred (DEF-7) until a real scanned sample shows a read the engine misses.

# 35. OCR Confidence

The application should classify OCR confidence.

Suggested thresholds:
```Text
High confidence:       >= 0.90
Medium confidence:     >= 0.75
Low confidence:        < 0.75
```
These values should be configurable and validated during testing. Low-confidence matches should be highlighted for user review.

OCR confidence is one of four notions that are never interchangeable: **rule certainty** (how specific the rule is), **validator result** (for example a checksum passes), **contextual classification** (a context or proximity rule fires) and **OCR recognition confidence** (this section). A valid checksum shows a value has a structure; it does not show whose it is. The 0.90 and 0.75 bands apply to OCR confidence only. A model's confidence output is not a calibrated probability of sensitivity unless it has been independently validated.

**Current behaviour.** The bands are fixed at 0.90 and 0.75 (`formats/image.rs`) and are not user-configurable. The Rust engine takes per-word scores from the vendored, patched `ocrs` 0.13.1 (`src-tauri/vendor/ocrs`, `[patch.crates-io]`): the patch records the recognition model's per-character probabilities, and a word's score is their mean, clamped to 0.0–1.0 (owner decision D-41). The Python reference engine reads per-word Tesseract scores and applies the same bands (D-30). A low-confidence word is reported for review and feeds residual-risk warning W3, whose own floor is 0.80 (59.7).

# 36. Image Redaction

Image redaction must modify pixel content. A visual overlay that leaves source pixels recoverable must not be treated as permanent redaction. Output images should be re-encoded after redaction. Image metadata should be removed where appropriate. OCR may be used to locate text in an image.

Current behaviour (`formats/image.rs`): a standalone PNG, JPEG, GIF, BMP or TIFF is decoded, read by OCR, and every word box a rule matches is painted opaque black in the pixels; the image is then re-encoded in its own format, which drops embedded metadata. Images placed on PDF pages are handled by the PDF adapter (29). Raster images embedded in a DOCX package (`word/media/*`) are read by OCR and painted the same way (`formats/docx.rs`), and in a reversible job the original image bytes are kept in the encrypted payload and written back on restore (43.4, D-74). The PPTX and XLSX adapters do not OCR embedded images; an image they cannot inspect is reported as unsupported content (37.4). Pixels painted out of a standalone image cannot be restored, so a reversible job on one is refused (D-141). When a reversible job paints a scanned PDF page, the whole original document is recorded in the encrypted payload and exact restoration writes it back (43.4, D-142). Rehydration does not restore painted pixels (DEF-15).

# 37. Document Adapter Requirements

## 37.1. General Adapter Contract

All document adapters must support placeholder-aware operations.

The existing adapter interface should be extended conceptually with:

```
pub trait DocumentAdapter {
    fn detect(path: &Path) -> Result<bool, RedactifyError>;

    fn inspect(&self)
        -> Result<DocumentInspection, RedactifyError>;

    fn extract_content(&self)
        -> Result<Vec<ContentSegment>, RedactifyError>;

    fn apply_redactions(
        &mut self,
        redactions: &[ResolvedRedaction],
    ) -> Result<(), RedactifyError>;

    fn extract_placeholders(
        &self,
    ) -> Result<Vec<PlaceholderOccurrence>, RedactifyError>;

    fn restore_placeholders(
        &mut self,
        replacements: &[ApprovedPlaceholderReplacement],
    ) -> Result<(), RedactifyError>;

    fn sanitize_metadata(
        &mut self,
    ) -> Result<(), RedactifyError>;

    fn save(
        &self,
        destination: &Path,
    ) -> Result<(), RedactifyError>;

    fn verify(
        &self,
        rules: &[RedactionRule],
    ) -> Result<VerificationReport, RedactifyError>;
}
```

The contract above is conceptual: it states what an adapter must achieve, not method names. The shipped trait is in section 11.

Currently, the contract is met by the trait of section 11. Placeholders are extracted by running the tag parser (`placeholder::identifier`) over `segments()`, and restored through `restore_segment`; the adapter has no `detect`, `inspect`, `extract_placeholders` or `restore_placeholders` method. Format detection is `formats::detect_format` and `formats::select_adapter_with`.

## 37.2. Adapter Requirements

Each adapter must:

- Identify placeholders in supported document structures.
- Preserve placeholder strings exactly during extraction and restoration.
- Report locations using format-aware references.
- Detect unsupported structures.
- Avoid treating raw byte offsets as universally reliable.
- Validate output after replacement.
- Report any content it cannot inspect.
- Avoid claiming complete restoration when unsupported content remains.

## 37.3. Format-Specific Requirements

### TXT

- Identify placeholders in text.
- Preserve encoding where supported.
- Preserve line endings where practical.
- Restore placeholders without corrupting surrounding text.
- Support multiple occurrences.

### CSV

- Identify placeholders within individual cell values.
- Preserve delimiters, quoting, and escaped values.
- Preserve row and column structure.
- Avoid replacing text outside the relevant cell.
- Revalidate CSV structure after restoration.

### JSON

- Identify placeholders in supported string values.
- Preserve object and array structure.
- Preserve property names unless they are explicitly in the supported redaction scope.
- Preserve valid JSON syntax.
- Revalidate the JSON output after restoration.
- Treat a placeholder inside a property name as a distinct structural case.

### Markdown

- Identify placeholders in ordinary text.
- Support configured code-block processing.
- Support configured link and image URL processing.
- Preserve Markdown syntax.
- Avoid altering unrelated formatting.

### HTML

- Identify placeholders in visible text and supported attributes.
- Respect the distinction between text nodes and attribute values.
- Handle supported metadata and hidden content.
- Preserve valid HTML structure.
- Report unsupported embedded content.

### DOCX

- Identify placeholders across paragraphs and text runs.
- Support tables, headers, and footers.
- Support placeholders split across text runs where the adapter can safely reconstruct them.
- Inspect supported comments, tracked changes, and hidden text.
- Preserve paragraph and run formatting where practical.
- Report unsupported embedded objects.
- Validate the resulting DOCX package.

### XLSX

- Identify placeholders in supported cell values.
- Inspect hidden worksheets where supported.
- Handle comments and supported metadata.
- Preserve formulas and workbook structure where practical.
- Do not modify formula text unless explicitly within the supported redaction scope.
- Validate workbook integrity after restoration.

### PPTX

- Identify placeholders in supported slide text and tables.
- Inspect supported notes and hidden slides.
- Handle supported presentation metadata.
- Preserve slide and shape structure where practical.
- Report unsupported embedded objects.
- Validate the resulting PPTX package.

### PDF

- Identify placeholders in supported text content.
- Preserve page and bounding-box location information where available.
- Support text-based and scanned PDFs according to existing OCR capabilities.
- Do not use visual overlays as a substitute for actual redaction.
- Rebuild or modify PDF content using the existing safe adapter strategy.
- Verify the restored document after writing.
- Report unsupported annotations, attachments, embedded files, or other structures.

### Images and Scanned PDFs

- Placeholder detection must be based on locally extracted OCR text.
- OCR confidence must be retained.
- Low-confidence placeholder recognition must require review.
- Restoration must not silently replace an uncertain OCR match.
- Image modifications must preserve the intended image geometry where supported.
- The application must report limitations caused by OCR or image quality.

## 37.4. Unsupported Content

If a format adapter cannot inspect or modify a relevant document structure, it must report that limitation.

Unsupported content must not be silently ignored.

The application must distinguish:

- Fully supported restoration.
- Restoration with warnings.
- Partial restoration.
- Blocked restoration.

Currently, the four outcomes map to `RestorationStatus::Complete`, `CompleteWithWarnings`, `Partial` and `Failed` (46.5), and a reconciliation that cannot associate the document with its container reports `ReconciliationStatus::Blocked` before restoration is offered (45.10). Each adapter reports content it cannot inspect through `unsupported_content()`; the messages reach the verification and reconciliation reports.


## 37.5. Support rating for rehydration

No format is declared supported for rehydration until its adapter has been opened and assessed for token discovery, safe replacement, preservation of the external system's unrelated edits, structure and formatting preservation, verification method and known limits. Existing redaction support does not imply restoration support.

| Format | Rating |
|---|---|
| DOCX, TXT, Markdown, CSV (and TSV), JSON, HTML, PPTX, XLSX | **Supported for rehydration** in release 1 (owner decision D-E = A, widened by D-116 for CSV, JSON and HTML and by D-128 for PPTX and XLSX, evidence `src-tauri/tests/format_rehydration.rs`; round-trip evidence in `src-tauri/tests/ai_assisted_end_to_end.rs`, `docx_end_to_end.rs`, `tools/verify_ai_assisted.py`, D-48) |
| PDF | **Supported for rehydration, text only** (owner decision D-138, closing the PDF part of DEF-15; evidence `src-tauri/tests/pdf_rehydration.rs`, `src-tauri/examples/rehydrate_pdf_review.rs`). See the PDF paragraph below |
| Images | Not supported for rehydration or exact restoration: a reversible job is refused (D-141, DEF-15) |

**Exact restoration (D-141).** Exact restoration is supported for the text, Office and PDF formats, For a PDF in which a value was painted out of a scanned page, exact restoration writes back the recorded original after checking it against `original_sha256` (D-142); a container that would exceed 256 MiB is refused at redaction. A standalone image records no original, so a reversible job on one is refused with `UNSUPPORTED_REPLACEMENT_MODE` before anything is written.

The gate is `restoration::ensure_rehydration_format`, which accepts `docx`, `txt`, `md`, `markdown`, `csv`, `json`, `html`, `pptx`, `xlsx` and `pdf` and refuses every other format with `REHYDRATION_FORMAT_NOT_SUPPORTED`. Current behaviour (D-103): the rating is applied by file name before anything opens (`restoration::ensure_rehydration_path`) and at redaction (`is_rehydration_rated`).

**PDF (D-138).** A PDF an external tool returns is read and edited with PDFium (`formats/pdf_rehydrate.rs`, selected by `formats::select_rehydration_adapter`), because the `lopdf` adapter cannot interpret the fonts and layout such tools generate. Redaction and exact restoration still use `PdfAdapter`. Behaviour and limits:

- Each page's text is read for reconciliation; a page with no text PDFium can read (a scan, or text drawn as outlines) is reported as uninspected, and a tag on it is not found.
- An approved tag is replaced inside the text object that holds it. A font that is not embedded is edited in place. An object in an embedded subset font cannot draw letters the subset lacks, so it is replaced by a new object at the same drawing position, size, matrix and colour, in an installed font (Helvetica when none matches).
- An approved occurrence that cannot be placed (a tag split across two text objects, or drawn inside a nested form) stays a tag; the restoration's own verification then fails closed and says so.
- A restored value may be drawn in a different font from its line, and a width change is not re-flowed. The recovery file's original document properties are not written into a regenerated PDF.
- The PDFium library (`pdfium/pdfium.dll`, provenance and licence notices in `pdfium/SOURCE.md` and `pdfium/THIRD-PARTY-LICENSES.txt`) is loaded at run time from `REDACTIFY_PDFIUM`, `src-tauri/pdfium` or `pdfium/` beside the executable. If it cannot be found, rehydration of a PDF fails with an error and writes nothing.
- Rehydration needs placeholders, so a PDF job must use `Labelled` tags; a PDF job in `Blank` or `Fixed` mode restores exactly only (38.3).

A format that cannot substitute safely fails closed and explains the limitation. For DOCX the assessment tests a tag split across runs or changed by formatting after an external edit. CSV and JSON are re-serialised by their adapters, so a restored value is quoted or escaped correctly; a restored JSON file is re-formatted and is not byte-identical. A restored HTML value is written in canonical escaping (33).

# 38. Redaction Modes

Redactify provides exactly two redaction modes:

| UI label | `RedactionMode` | Meaning |
|---|---|---|
| Irreversible Sanitisation | `Irreversible` | No recovery container is written; the original cannot be recovered |
| Reversible + Encrypted Recovery | `Reversible` | An encrypted `.rcpt` container is written. The original can be restored exactly, and a document returned from an external AI service can be rehydrated when the conditions in 38.3 hold |

The two modes above describe whether the original can be recovered. They are
independent of the **replacement mode** below, which describes what is written
into the document.

## 38.1. Replacement Modes

```Rust
pub enum ReplacementMode {
    /// A fixed tag such as `[RDT]`.
    Fixed(String),

    /// A tag naming the kind of value and numbering the distinct values:
    /// `[RDT-SSN-0001]`, `[RDT-CARD-NO-0002]`.
    ///
    /// `prefix` defaults to `RDT`. An empty prefix is allowed and
    /// produces `[SSN-0001]`.
    Labelled { prefix: String },

    /// One blanking character per matched character. Preserves length.
    Blank(char),
}
```

| Mode | Written in place of a match | Length preserved |
|---|---|---|
| `Fixed` | The job's configured tag, default `[RDT]` | No (the tag replaces the value) |
| `Labelled` | `[<PREFIX>-<LABEL>-<NNNN>]`, or `[<LABEL>-<NNNN>]` when the prefix is empty. Default prefix `RDT`. | No (the tag replaces the value) |
| `Blank` | One blanking character per matched character, default space, newlines preserved | Yes |

`Labelled` is the default of a new installation (D-166). Section 38.1.2 states
what applies when a request or a settings file names no mode, and section 29.1
what the PDF subsystem does with a tag of another width than the value.

Examples in this document that show `[RDT-...]` assume the default prefix.
`Blank` preserves character count. It does not guarantee visual layout: replacing text with the same number of whitespace characters does not preserve layout in proportional fonts, tables, text runs or PDFs, and character count, code-point count and display width differ for Unicode text. Each format adapter states what it preserves and verifies the result.

### 38.1.1. Writing a labelled tag

For a match with a usable label, in `Labelled` mode:

```Text
tag = "[" + (prefix + "-" if prefix is non-empty) + label + "-" + number + "]"
```

For a match with no usable label, or in `Fixed` mode, the job's configured tag
is written instead.

#### 38.1.1.1. Numbering

The number identifies a **distinct value**, not an occurrence. Two occurrences
of the same value receive the same number, whichever rule matched them. This holds for irreversible labelled jobs and for reversible placeholders alike (owner decisions D-A B and D-71):

```Text
Original:  SSN 123-45-6789 and again 123-45-6789 and one more 987-65-4321
Redacted:  SSN [RDT-SSN-0001] and again [RDT-SSN-0001] and one more [RDT-SSN-0002]
```

The reader of the redacted document can therefore see that the first and second
gaps were the same value and the third was not, without learning any of the
three.

1. Numbers are assigned in **document order of first appearance**.
2. The scope of a number is the **value key** within one job. The
   same value matched by two rules, with the same or different labels, produces
   one tag. When the rules carry different labels, the label written is chosen by
   the label precedence rule. Each occurrence keeps its own original text in the recovery mapping (43.3).
3. The counter is **global, not per label**: every number in a document is
   unique. Two tags both reading `0001` would imply the two values were the
   same, which they are not.
4. The **value key** is the matched text normalised as follows: Unicode NFC, trimmed, internal whitespace collapsed, leading and trailing non-alphanumeric characters stripped, and Unicode simple case folding only when every rule that matched the value has `case_sensitive: false`; otherwise the comparison is exact. `Proposal`, `proposal` and `PROPOSAL` therefore share one number under case-insensitive rules. The normalisation is applied only to build the key; the text written to the recovery mapping is the original (owner decision D-J = A).
   - **Label precedence.** When rules with different labels match one value key, the label written is that of the rule with the highest `priority`; a tie is broken by the lexicographically smallest rule `id` (D-J = A). Every occurrence of the value carries that one label.
5. A number has a minimum of four digits, zero padded, and is **not capped**:
   the ten-thousandth distinct value is `10000`.
6. Numbering is **deterministic** for a given document and rule set.
7. A number is consumed only by a value that is written as a numbered tag. A match that writes the fixed tag does not consume a number.

**Current behaviour** (`engine/labelling.rs::value_key`, `engine/pipeline.rs`, `placeholder/generator.rs`): one global counter, first-appearance order, minimum four digits and no cap are implemented in both the irreversible labelled path and the reversible placeholder path (D-A, D-71). `engine::labelling::ValueKeys` resolves every value once per job (D-94): the key is NFC, whitespace-collapsed and edge-stripped (`base_key`), and is case-folded only when no rule that matched the folded value is case-sensitive, decided across the whole job. Label precedence picks, among the rules that matched the value and write a label, the highest `priority`, ties to the smallest rule `id`; every occurrence carries that label in irreversible labelled jobs, and a reversible placeholder takes its category from the same rule. A value no labelled rule matched writes the fixed tag and consumes no number (rule 7).

**Document order.** "Document order" follows the `DocumentLocation` of the
format:

| Format | Order |
|---|---|
| Text | Character offset |
| PDF | Page, then reading order within the page |
| Spreadsheet | Sheet order, then row-major cell order |
| Word | Paragraph, then run |
| PowerPoint | Slide, then shape |

Document metadata fields are numbered after all body content, in this fixed
field order: title, subject, author, keywords. A value that appears only in
metadata therefore receives the next unused number.

A number must not be derived from the value, for example by hashing it: a
low-entropy value such as a postcode could then be recovered by enumerating
candidates and comparing numbers. The number is assigned by position of first
appearance only.

#### 38.1.1.2. The tag is never re-scanned

A written tag is never re-scanned by any rule in the same job. A label such as
`CARD` inside `[RDT-CARD-NO-0001]` must not itself become a match.

Verification must not report a written tag as a residual match, or every
labelled job would fail verification. A written tag is recognised by the job's
**recorded set of written tag positions**: the `replacement` strings and offsets
held in the recovery entries, or an equivalent in-memory list for an
irreversible job. Recognition by textual prefix is not used, because it fails
for any custom or empty prefix and would also exempt original text that happens
to begin with `[RDT-`.

### 38.1.2. Choosing the mode

The replacement mode is a per-job setting. Precedence, highest first:

1. The job's explicit setting. The application always sends the mode the panel
   shows, which starts as `default_replacement_mode` (56), so the rest applies
   only to a request from another caller (D-165).
2. The format default (`Blank` for PDF).
3. The fixed tag.

**Reversible jobs:** A reversible job accepts `Blank`, `Fixed` or `Labelled` for PDF, DOCX and every other format except standalone images, which accept no reversible job (D-141).

## 38.2. Redaction Mode Model

The redaction mode model has two variants.

```Rust
pub enum RedactionMode {
    Reversible,
    Irreversible,
}
```

Requirements:

- `Reversible` writes an encrypted recovery container (format 3 in every replacement mode, 43.2) and supports exact restoration. It supports rehydration under 38.3.
- `Irreversible` does not generate recovery mappings.
- The mode is stored in the recovery metadata (`recovery_mode`, 48.2) and validated in Rust.
- The frontend must not be trusted to determine whether recovery information is valid.

## 38.3. Rehydration availability

Rehydration needs a distinct tag for each distinct value. The replacement mode therefore decides what a reversible job can do:

| Replacement mode | Exact restoration | Rehydration | Why |
|---|---|---|---|
| `labelled` | Yes | Yes, for formats rated in 37.5 | One tag per distinct value (38.1.1.1) |
| `fixed` | Yes | No | Every value receives the same tag, so a returned tag cannot be mapped to a value |
| `blank` | Yes | No | No tag is written |

Rules:

1. A reversible job always writes a format 3 container (D-69). Rehydration is possible only for a labelled job in a rated format; format 3 records this as `recovery_mode = rehydration_capable`, and format 4 as `rehydration.supported` with a stated reason when false (48.2). Current behaviour (D-103): the rating is applied by file name before anything opens (`restoration::ensure_rehydration_path`) and at redaction (`is_rehydration_rated`).
2. The interface states the limitation before the job runs (61.1) and again at restoration time. Current behaviour (D-104): the pre-job notice covers unrated formats.
3. A PDF job in `Labelled` mode, the default, is rehydration-capable (37.5, D-138). In `blank` mode it writes no tags and restores exactly only.
4. The default replacement mode for a reversible job is the application default, `labelled` (`default_replacement_mode`, 56; D-166, which replaces owner decision D-I = B). A job in `fixed` or `blank` mode is not rehydration-capable, and the notice of rule 2 tells the user so.

# 39. Reversible Redaction

Reversible redaction creates:

- sanitized_document.ext
- sanitized_document.rcpt

The .rcpt file shall contain encrypted recovery metadata. Reversible redaction is available in every replacement mode. Rehydration is available only as stated in 38.3.

# 40. Placeholder Management

## 40.1. Purpose

The Placeholder Manager generates, validates, tracks, and resolves placeholder identifiers.

A placeholder is a non-sensitive identifier that replaces an original sensitive entity in the sanitised document.

Example:

```
Original:
Jane Smith

Placeholder:
[RDT-PERSON-0001]
```

The original value must be recoverable only through the authenticated encrypted recovery payload.

## 40.2. Placeholder Format

A placeholder is the tag defined in section 38.1: `[<PREFIX>-<LABEL>-<NNNN>]`. With the default prefix `RDT` it reads `[RDT-<LABEL>-<NNNN>]`. The prefix, label constraints and numbering rules of sections 13.0.1, 38.1.1 and 38.1.1.1 apply. EXISTS-V.

The identifier form of version 1.3, `RDT-{CATEGORY}-{SEQUENCE}` (for example `RDT-PERSON-001`: no brackets, a three-digit sequence and a category map), is **withdrawn**. The one tag syntax is the bracketed labelled tag above. No second placeholder syntax is introduced without an owner decision (section 79).

Placeholder configuration is the existing `default_label_prefix` setting (section 56) and the per-rule `label`. The separator is always `-`, the brackets are always present and the number has at least four digits (owner decision D-H = A: one syntax).

**Current behaviour.** Reversible labelled jobs build their tags through `placeholder::PlaceholderConfig` (`placeholder/mapping.rs`), sent as `RedactionRequest.placeholder_config`. Its default reproduces the syntax above (prefix `RDT`, width 4), and the interface copies the job's labelled prefix into it. Current behaviour (D-100): `PlaceholderConfig` is locked to the D-H values (`placeholder::validation::locked_config`). Current behaviour (D-100): both paths use one label chain (rule label, built-in category map, else ENTITY) and the placeholder prefix must equal the job prefix.

The unbracketed 1.3 form (`RDT-PERSON-001`) is never written. It is still recognised when read, so that a returned document carrying it is reported (Altered, 45.6) and so that text of that shape in a source document counts as a collision (40.5). It is never restored without the user's confirmation.

## 40.3. Placeholder Identifier Requirements

The generator must:

1. Generate unique identifiers within a document recovery package.
2. Avoid collisions with existing document content.
3. Avoid using original sensitive values in identifiers.
4. Validate identifier syntax.
5. Preserve identifier identity across export and import.
6. Support multiple occurrences of one entity.
7. Keep separate occurrence records even when they share one placeholder; distinct value keys receive distinct identifiers (40.4).
8. Support the user-configured prefix (56) and each rule's label (13).
9. Prevent malformed or ambiguous identifiers.
10. Reject identifiers that exceed configured length limits. Current behaviour: an identifier is at most 64 characters and a label at most 32 (`placeholder::validation`, 13.0.1).

## 40.4. Entity Identity and Occurrence Semantics

An entity and an occurrence are different concepts.

An entity represents one selected sensitive value or logical identity.

An occurrence represents one location where that entity appears in the document.

Example:

```
[RDT-PERSON-0001] is the project manager.

Contact [RDT-PERSON-0001] for further information.

[RDT-PERSON-0002] is the project sponsor.
```

The mapping shall contain:

- One entity record for `[RDT-PERSON-0001]`.
- Two occurrence records associated with that entity.
- One entity record for `[RDT-PERSON-0002]`.
- One occurrence record associated with that entity.

The policy is:

- Within one job, occurrences whose value key (38.1.1.1) is equal use the same placeholder, whichever rule matched them.
- Different value keys receive different placeholders.
- A shared tag states that two occurrences have the same text. It does not assert that they denote the same real-world entity: two people with identical names share a tag. Splitting such a tag during review is PROPOSED and is not part of the first release.


**Identity (EXISTS-V).** The number identifies a distinct normalised value, whichever rule matched it, in both irreversible labelled jobs and reversible placeholders (38.1.1.1; owner decisions D-A B, D-71). Numbers come from one counter shared by every label. Each occurrence keeps its own original text, so restoration returns each occurrence's own case.

**Cross-rule identity.** The value key and label precedence are those of 38.1.1.1 rule 4 (D-J = A), implemented for both paths (D-94, `engine/labelling.rs::ValueKeys`). Aliases (two different strings denoting one entity) are not part of release 1.

An occurrence, a distinct value and a token identity are three distinct concepts in every design. The recovery mapping keeps per-occurrence records (41.2) and does not collapse to a single tag-to-value dictionary.

Current behaviour (D-126): one value still has one tag, but the review can keep single occurrences of a restored tag. `RestorationApproval.excluded_occurrences` names `{placeholder, index}`, where `index` is the occurrence's position among that tag's occurrences in document order (the order of the review excerpts). Those occurrences stay tags and the rest are restored; verification expects exactly that many to remain. An index outside the tag's occurrences, or a tag not being restored, is refused with `INVALID_RESTORATION_REQUEST`. Only occurrences shown as excerpts can be kept individually. Nothing in the recovery file changes; a split into two entities is not built.

## 40.5. Placeholder Collision Detection

Before applying redactions, the application must scan relevant document content for existing text matching the proposed placeholder.

Example:

If the source document already contains:

```
[RDT-PERSON-0001]
```

the generator must not reuse that identifier without resolving the collision.

Collision handling may:

- Generate another sequence number.
- Use a different identifier.
- Ask the user to resolve a conflict where required.

The collision detection process must include supported visible and hidden document content.

The adapter must report content it cannot inspect.


With the tag syntax of 40.2, a collision is original text that already contains the literal text of a tag. Before applying redactions the application scans supported content for `[<PREFIX>-` followed by a label-like segment and a number, and warns the user. This narrows the known limitation in section 43.3. A written tag is still recognised by its recorded position (38.1.1.2), not by its prefix.

**Current behaviour.** In a reversible labelled job `placeholder::collision` scans the document's segments for tag-shaped tokens (bracketed and the unbracketed legacy form) and the generator skips any number already present, so a written tag never repeats existing text. Current behaviour (D-99): both labelled paths skip numbers the source already uses and warn with a count.

# 41. Placeholder and Recovery Data Models

## 41.1. Placeholder Entity Model

Conceptual Rust model:

```
pub struct PlaceholderEntity {
    pub entity_id: String,
    pub placeholder: String,
    pub category: String,
    pub original_value: String,
    pub occurrences: Vec<PlaceholderOccurrence>,
}
```

`original_value` is sensitive information.

It must:

- Remain within the Rust backend.
- Be included only in the encrypted recovery payload.
- Never be returned to the frontend as part of ordinary placeholder metadata.
- Never be written to logs.
- Never be stored in plaintext configuration.

## 41.2. Placeholder Occurrence Model

```
pub struct PlaceholderOccurrence {
    pub occurrence_id: String,
    pub location: DocumentLocation,
    pub segment_id: String,
    pub original_context_hash: Option<String>,
}
```

Requirements:

- Occurrences must have unique identifiers.
- Locations must be format-aware.
- Character offsets alone must not be used as a universal location strategy.
- Format adapters must preserve structural references where supported.
- Context hashes must not expose original sensitive values.
- Any context-derived matching must be treated as supporting evidence, not proof of identity.

With value-key identity (38.1.1.1) one entity has several occurrences whose original text may differ in capitalisation. Each occurrence therefore carries its own `original_text` inside the encrypted payload (sensitive, never returned to the frontend, never logged). Restoration and rehydration return that occurrence's text, not the entity's first spelling.

## 41.3. Placeholder Mapping Model

```
pub struct PlaceholderMapping {
    pub mapping_id: String,
    pub document_id: String,
    pub entities: Vec<PlaceholderEntity>,
    pub mapping_version: u32,
}
```

This mapping must only be serialised into the authenticated encrypted recovery payload.

## 41.4. Frontend-Safe Placeholder Model

The frontend must receive a sanitised representation.

```
pub struct PlaceholderSummary {
    pub placeholder: String,
    pub category: String,
    pub occurrence_count: usize,
}
```

The frontend must not receive original sensitive values merely to display placeholder counts or reconciliation summaries.

Any functionality requiring display of an original value must use an explicit, controlled, short-lived operation.

# 42. Irreversible Redaction

Irreversible mode must not retain original matched content in recovery storage.

No recovery file containing original values shall be generated.

The UI must clearly indicate:
```Text
This operation cannot be reversed.
```

When the replacement mode is `Labelled` and the job is irreversible, the
warning is extended, because a labelled document states the kind of value that
was removed while offering no way to recover it:

```Text
This operation cannot be reversed. The labels show what kind of value was
removed, but the values themselves are not recoverable.
```

# 43. Recovery Architecture

Recovery data must map each redaction to its original location.

Example logical structure (format 3, standard mode):
```JSON
{
  "format_version": 3,
  "recovery_mode": "standard",
  "document": {
    "document_id": "document-…",
    "original_filename": "report.pdf",
    "original_format": "pdf",
    "original_sha256": "...",
    "redacted_sha256": "..."
  },
  "redactions": [
    {
      "id": "redaction-001",
      "rule_id": "rule-001",
      "location": {},
      "segment_id": "page-1",
      "original_value": "example",
      "replacement": "[RDT-SSN-0001]",
      "label": "SSN"
    }
  ]
}
```
This JSON represents the logical payload before encryption. It must not be stored unencrypted.

## 43.1. Recording the replacement

Each entry records the exact text written in place of `original_value`, so
restoration knows what to search for:

```Rust
pub struct RecoveryEntry {
    pub id: String,
    pub rule_id: String,
    pub location: DocumentLocation,
    pub original_value: String,

    /// The exact text written in place of `original_value`.
    ///
    /// Empty only for a container written at version 1, where the value was
    /// unused. In `Blank` mode it holds the run of blanking characters that
    /// was written; restore verification then checks that the original value
    /// is present, because a run of spaces says nothing on its own.
    pub replacement: String,

    /// The label used, when the job ran in `Labelled` mode.
    ///
    /// Kept alongside `replacement` so a report can name the kind of value
    /// without parsing the tag back out of it.
    pub label: Option<String>,

    /// The segment the entry came from (a PDF page, a CSV row, a DOCX
    /// paragraph). Every segment's offsets start at zero, so `location` alone
    /// does not identify the value. Absent in older containers, whose entries
    /// are applied by searching for `replacement` in whichever segment holds it.
    pub segment_id: Option<String>,
}
```

The prefix is not stored separately: it is part of `replacement`.

## 43.2. Payload versions

| Version | Meaning |
|---|---|
| 1 | `replacement` is always empty and is not used during restoration. |
| 2 | `replacement` records the tag that was written; `label` records the label. |
| 3 | **Frozen at its release 1 field set** (`docs/RECOVERY_FORMAT.md`). JSON payload on the AES-256-GCM and Argon2id envelope (suite `RCS-0`). The single format release 1 writes, for every reversible job (RFV-06, D-69): `recovery_mode` is `standard` for a fixed or blank job (no placeholder mapping) or `rehydration_capable` for a labelled job (placeholder mapping with one entity per value key and per-occurrence records, each occurrence carrying its own `original_text`, D-71). Also carries `recovery_id`, `placeholder_configuration`, `format_metadata`, `job_nonce`, `residual_warnings` and `original_parts` (43.4). It has no `rehydration` object; rehydration support is implied by `recovery_mode`. Nothing is added to, removed from or reinterpreted in this field set after release 1 (48.5, RFV-03). |
| 4 | The hardened format (48.5): canonical JSON (D-70), HKDF purpose keys, an HMAC over the header and compatibility manifest, suite `RCS-1`, and a `rehydration` object. Its reader ships in release 1; its writer and the migrations are built but disabled (Cargo feature `recovery-v4`, off by default) until the independent cryptographic review in 48.5.6 is recorded (RFV-07, D-69). The authenticated audit checkpoint is not yet specified (48.5.6). |

A version 1 container is read by its own rules, which skip entries whose
`replacement` is empty. A version 2 container read by a build that only knows
version 1 is refused with `InvalidRecoveryFile`, which is the existing behaviour
for an unknown version.

A format 1 or format 2 container remains readable and supports exact restoration only. It cannot be rehydrated, because it does not hold the per-occurrence mapping; the interface says so. A format 3 or later container supports both, where its mapping and the job's replacement mode allow (38.3). A build refuses, with `InvalidRecoveryFile`, any format number it does not implement. A release writes exactly one format, the newest whose writer is enabled, and reads every format it implements (48.5). Release 1 writes format 3 and reads formats 1 to 4; it writes format 4 only once the RFV-07 review is recorded.

## 43.3. Restoration

Restoration is unchanged in mechanism. Each entry is matched to the next
unconsumed occurrence of its recorded `replacement`, walking entries in reverse
document order so earlier offsets stay valid.

**Shared tags are the case that matters.** Two occurrences of the same distinct
value carry the same tag, so two entries share a `replacement` string. The
reverse walk handles this because the entries are in document order and each
reverse search consumes the rightmost remaining occurrence of that entry's own
tag:

```Text
Original:   A: X   B: Y   C: X
Redacted:   A: [S-0001]   B: [S-0002]   C: [S-0001]

Entries, document order:  (1, X, [S-0001])  (2, Y, [S-0002])  (3, X, [S-0001])
Walk in reverse:          entry 3 -> rightmost [S-0001]  -> X   (position C)
                          entry 2 -> rightmost [S-0002]  -> Y   (position B)
                          entry 1 -> remaining [S-0001]  -> X   (position A)
```

The result is the original text. This property is load-bearing and must be
covered by a test.

**Case-folded numbering.** Under a case-insensitive rule, two occurrences that
differ only in capitalisation share a tag (section 38.1.1.1, rule 4). Each entry
stores its own `original_value`, so restoration returns each original
capitalisation. This must be covered by a test.

**Known limitation.** If the original document already contained the literal
text of a tag, restoration could match that instead of a written tag. The
redacted document's SHA-256 is checked before restoration, so a document not
produced by this job is refused, but a coincidental literal tag inside a genuine
document is not detected. Recording a per-entry position within the redacted
document would remove this risk; it is not required for the feature to work and
is left for a later version.

**PDF.** Restoration of a PDF is supported in every replacement mode, matching
sections 38.1.2, 39 and 64. Restoration puts the original value back by searching
for the recorded tag; it does not restore line geometry. A PDF written with a
variable-length replacement (`Fixed` or `Labelled`) is therefore restored
**textually**: the value returns, but the line keeps the geometry the
replacement gave it. A user who needs the original geometry back uses `Blank`,
which is the PDF default (section 38.1).

Version 1.1 of this document said restoration was offered only for `Blank`,
which contradicted sections 35.3, 36 and 53 in the same document. Those three
sections are correct; this paragraph was not.

## 43.4. Original parts

A reversible job can change parts of a document that are not text: embedded images it pixel-redacts and document-property parts it clears. Restoration must put those back as well (owner decisions D-74, D-75).

- For DOCX, PPTX and XLSX, a reversible job records, in the encrypted payload field `original_parts`, the original bytes of each `*/media/*` image the job changed and of each `docProps/*` part (`recovery/parts.rs`). Each record is `{ name, redacted_sha256, original }`: the package member name, the SHA-256 of what redaction left there (empty when redaction removed the part) and the original bytes in standard base64 (RFC 4648).
- On exact restoration and on rehydration, a part is written back only if its current SHA-256 still equals the recorded post-redaction hash. A part that changed after redaction (for example, an image the external system replaced) is left as it is and reported. The outcome is returned as `PartsOutcome` (images and properties restored and not restored).
- Original part bytes are confidential. They exist only inside the authenticated, encrypted payload, never beside it. Recovery files grow by the size of the recorded parts.
- A PDF job that painted a scanned page records one extra entry, `original-document`, holding the whole original PDF; its `redacted_sha256` is the redacted document's. Exact restoration writes it back byte for byte after checking it against `original_sha256` (D-142). Rehydration does not use it.
- Standalone images are not covered (DEF-15, D-141).

`original_parts` is the last field added to format 3 before release 1 (RFV-03, as amended). A container without it restores text only.

# 44. Document Hashing and Restoration Modes

## 44.1. Strict Restoration

Strict restoration shall retain the existing document-integrity requirements.

The application must:

1. Validate the recovery container.
2. Authenticate and decrypt the payload.
3. Calculate the hash of the supplied sanitised document.
4. Compare it with the recorded sanitised document hash.
5. Reject restoration if the hash does not match, unless an explicitly documented and separately tested recovery policy applies.
6. Restore using the recorded recovery strategy.
7. Verify the reconstructed output.

Strict restoration must not silently accept modified documents.

## 44.2. AI-Assisted Restoration

AI-assisted restoration must not use the original sanitised document hash as a requirement that the returned document must satisfy.

The returned document is expected to have changed.

Instead, the application must:

1. Validate the recovery container.
2. Authenticate and decrypt the payload.
3. Validate the recovery mode.
4. Validate the returned document format.
5. Extract supported document content.
6. Identify expected placeholders.
7. Identify placeholders present in the returned document.
8. Reconcile the two sets.
9. Generate a reconciliation report.
10. Resolve required conflicts.
11. Restore valid placeholders.
12. Verify the restored output.

The original sanitised document hash remains useful as provenance information, but it must not be treated as a direct equality requirement for AI-assisted restoration.

The returned document must be identified as a modified derivative of the sanitised document, not as the original sanitised document.

### 44.2.1. Choosing the restoration path

1. Validate the container header and version, then authenticate and decrypt it (errors REC-001 to REC-003, section 68).
2. Calculate the SHA-256 of the supplied document and compare it with the recorded sanitised-document hash.
3. **Match:** run strict restoration (44.1).
4. **Mismatch:** strict restoration stops with `RecoveryHashMismatch`, unchanged. The interface reports that the document is not the sanitised document the container was made for. Only if the container supports rehydration (format 3 or later, `labelled`, format rated in 37.5) is rehydration offered.
5. Strict mode is never bypassed silently and rehydration never starts without the user's request. Current behaviour (6.3), `check_restore_match` runs when the user selects the document and container, and the dialog states, before the user presses **Restore Document**, that the document has changed and will be rehydrated. That press is the explicit request. Altered or ambiguous placeholders then need a decision each (46.4).
6. A version 1 or version 2 container, a `fixed` or `blank` job, or an unrated format is not offered rehydration; the message states which condition failed. Current behaviour (D-103): the rating is applied by file name before anything opens (`restoration::ensure_rehydration_path`) and at redaction (`is_rehydration_rated`).

## 44.3. Document Identity and Recovery Association

The application must verify that the recovery package is intended for the supplied document.

Use available evidence such as:

- Recovery package identifier.
- Document identifier.
- Original filename.
- Original format.
- Sanitised document hash.
- Placeholder inventory.
- Format adapter information.

Filename equality alone is not sufficient evidence.

The application must warn or reject when the selected recovery package and returned document cannot be associated with reasonable confidence.


**Tag text is not provenance.** Tags such as `[RDT-NAME-0001]` are predictable and repeat across jobs, so tag text alone proves neither which job produced a returned document nor that a tag was not copied from another document. The technical design proposes at least three mechanisms and states, for each, what it needs from the recovery format, what an external AI can break, what the user sees, the residual risk and the compatibility with existing containers. Candidates include a non-sensitive job nonce recorded in the container and a marker in the sanitised document; a check that the returned tag set is a subset of the container's tag set; and both. A job or document identifier never reveals an original value. The chosen mechanism is decision D-F (section 79).

**Decided mechanism (D-F).** Release 1 uses three pieces of evidence together:

1. **Job nonce.** A rehydration-capable job records a random **256-bit** job nonce (64 hexadecimal characters) in the encrypted payload (`job_nonce`). It is never derived from a document value or hash, never reused and never written into the sanitised document. The reconciliation report shows it so the user can compare it with the hand-off record; it is not compared automatically. Current behaviour (D-101): the job nonce is 256-bit; 128-bit nonces still read. A reader must accept both lengths, because format 3 containers with a 128-bit nonce exist.
2. **Tag-set association.** Reconciliation reports `Blocked` when the returned document holds no expected tag, no reported altered or ambiguous candidate, and no uninspectable content that could explain the absence; an unknown tag is not evidence (D-57).
3. **Adapter provenance.** The recorded `format_metadata.adapter` is compared with the adapter reading the returned document, and a difference is a report warning; a different declared document format is refused with `RECOVERY_FORMAT_MISMATCH` (D-61).

4. **In-document marker** (D-115, closing DEF-14). A rehydration-capable job writes its job nonce into the output before the output hash is taken: in DOCX as the custom property `redactify-job` (`docProps/custom.xml`, with its content-type override and relationship); in TXT as a final line `redactify-job:<nonce>`; in Markdown and HTML as a final `<!-- redactify-job:<nonce> -->`; PPTX and XLSX carry the same custom property as DOCX (D-128). CSV and JSON carry no marker, because an added line would change the data (D-116). The text footer is reversible byte for byte (after a final newline it is the line and a newline, otherwise a newline and the line). Reconciliation reports `Blocked` with a warning when a returned document carries the marker of another job, and rehydration is refused with `INVALID_RESTORATION_REQUEST`; a missing marker is not evidence either way. Rehydration strips the marker from its output. The hand-off instructions (6.4) ask the external tool to keep the line. The TXT and Markdown marker is visible text and can be altered by the tool.

Reconciliation still requires the correct authenticated recovery container and explicit approval. A provenance marker raises confidence; it does not replace either.

# 45. Reconciliation Engine

## 45.1. Purpose

The Reconciliation Engine analyses an externally modified document and determines whether its placeholders can safely be associated with the encrypted recovery mapping.

It must not restore original sensitive values during the initial analysis stage.

Reconciliation and restoration must be separate operations.

## 45.2. Reconciliation Pipeline

```
Import AI-Modified Document
          |
          v
Validate File Type
          |
          v
Load Recovery Container
          |
          v
Authenticate and Decrypt
          |
          v
Validate Recovery Schema
          |
          v
Extract Supported Document Content
          |
          v
Identify Expected Placeholders
          |
          v
Identify Returned Placeholders
          |
          v
Compare Placeholder Identifiers
          |
          v
Analyse Occurrences and Locations
          |
          v
Identify Missing / Unknown / Altered IDs
          |
          v
Generate Reconciliation Report
          |
          v
User Reviews Conflicts
          |
          v
Approve Eligible Restoration
```

Current behaviour (`commands::ai_assisted::reconcile_document_impl`, `reconciliation::analyse`): the returned document's format is checked against the container's recorded format before any decryption (D-58); the container is size-checked, authenticated and decrypted; a `standard` container is refused with `RECOVERY_MODE_MISMATCH`; tag-shaped tokens are collected from every segment the adapter exposes, using the same boundary rule as the collision scanner, so a separator-continued run such as `[RDT-PERSON-0001]-9` is not an exact occurrence (D-55); and the report is returned with no original value in it (41.4, D-47).

## 45.3. Exact Placeholder Matching

The reconciliation engine must first perform exact identifier matching.

Example:

Expected:

```
[RDT-PERSON-0001]
[RDT-ORG-0002]
[RDT-AMOUNT-0003]
```

Returned:

```
[RDT-PERSON-0001]
[RDT-ORG-0002]
[RDT-AMOUNT-0003]
```

All three identifiers are exact matches.

Exact matches may proceed to restoration eligibility checks, subject to occurrence and format validation.

## 45.4. Missing Placeholder Detection

A placeholder is missing when it exists in the encrypted recovery mapping but is not found in the returned document.

Example:

Expected:

```
[RDT-PERSON-0001]
[RDT-ORG-0002]
[RDT-AMOUNT-0003]
```

Returned:

```
[RDT-PERSON-0001]
[RDT-AMOUNT-0003]
```

Result:

```
[RDT-ORG-0002] — Missing
```

Requirements:

- Missing placeholders must be reported.
- Redactify must not automatically reinsert missing placeholders.
- The original sensitive value must not be inserted into an inferred location.
- The user may leave the missing entity unresolved.

## 45.5. Unknown Placeholder Detection

An unknown placeholder is an identifier found in the returned document that does not exist in the recovery mapping.

Example:

```
[RDT-PERSON-0001]
[RDT-ORG-0999]
```

If `[RDT-ORG-0999]` is not in the recovery mapping, it must be reported as unknown.

Requirements:

- Unknown placeholders must not be restored.
- Unknown placeholders must remain unchanged unless the user explicitly edits the document outside the restoration operation.
- Unknown identifiers must not be mapped to another entity based only on category or sequence similarity.

## 45.6. Altered Placeholder Detection

An altered placeholder is a possible modification of an expected identifier.

Example:

Expected:

```
[RDT-PERSON-0001]
```

Returned:

```
RDT-PERSON-001
```

The reconciliation engine may identify likely candidates using:

- Identifier prefix.
- Category.
- Sequence similarity.
- Character edit distance.
- Surrounding non-sensitive context.
- Original occurrence information where available.

Candidate matching is advisory only.

Requirements:

- Altered identifiers must not be automatically restored.
- The application must display the expected identifier and candidate.
- The user must explicitly confirm any association.
- Ambiguous candidates must remain unresolved.
- The application must record the decision in the restoration report.

Do not use fuzzy matching as proof that two placeholders are identical.


Only exact tag matches are eligible for reconstruction without a per-tag decision, and only after the category approvals of 46.6. A tag whose text has changed in any way (for example `[RDT-NAME 0001]`, a split tag, a different number, a different label) is classified Altered and is not reconstructed unless the user explicitly confirms its single candidate (`ConfirmAssociation`, 46.4); the confirmation is recorded in the restoration report. Candidate matching by edit distance is advisory: it proposes, it never decides. An Ambiguous placeholder (two or more candidates) cannot be confirmed and stays unresolved (owner decision D-68).

Current behaviour (`reconciliation/mod.rs`): a candidate is an identifier-shaped token within an edit distance of 2 of an expected tag. When no identifier-shaped candidate exists, every `[...]` span of at most 64 characters (no nested bracket or line break) is compared on letters and digits only within the same distance, so a changed tag that no longer parses, such as `[RDT-NAME 0001]`, is reported Altered with that span as its candidate and can be confirmed (D-109). Unrelated bracketed text and a tag split by longer inserted text stay Missing. Current behaviour (D-164, amending D-152): candidates for an expected tag that is absent from the returned document are found in two steps.

1. **Same number, other label.** A returned tag with this job's prefix and the expected tag's number, compared as written, under a different label is a candidate (`reconciliation::same_number_other_label`). The prefix ends at the first separator and the number starts after the last, so a label may contain the separator. When one or more such tags exist, they are the whole candidate list: one makes the tag Altered, more than one makes it Ambiguous. Edit-distance candidates are not added beside them, because their number may name another value.
2. **Otherwise, edit distance (D-152).** Which tokens are candidates is decided by edit distance at most 2 as above. Candidates are listed by optimal string alignment distance (`osa_distance`: a swap of two adjacent characters counts as one edit), then by edit distance, then by text, so `RDT-ORG-0098` is listed ahead of `RDT-ORG-0011` for an expected `RDT-ORG-0089`. The order is advisory and changes no status.

Neither step restores anything. A candidate is restored only when the user confirms it (`ConfirmAssociation`, 46.4; D-68), and an Ambiguous tag cannot be confirmed. For example, an expected `[RDT-DOC-0001]` with a returned `[RDT-NOUN-0001]` is Altered with that single candidate; a returned `[XYZ-NOUN-0001]` or `[RDT-NOUN-01]` is not a candidate under step 1.

## 45.7. Duplicated Placeholder Occurrences

A placeholder may legitimately occur multiple times.

The reconciliation engine must distinguish:

1. Expected repeated occurrences.
2. Additional occurrences introduced by document modification.
3. Occurrences that cannot be classified confidently.

The recovery mapping must retain the expected occurrence count from the original sanitisation operation.

The reconciliation report must include:

- Expected occurrence count.
- Returned occurrence count.
- Difference between the counts.
- Location information where supported.
- Whether the occurrences can be safely restored.

A new occurrence of a valid placeholder is not necessarily invalid. For example, an AI tool may repeat a paragraph or reuse a reference to an entity.

The application may restore a new occurrence when the placeholder identifier is an exact valid mapping and the format adapter can safely process the location. The occurrence must still be reported as additional or changed where it differs from the original record.

The application must not assume that an additional occurrence represents a new entity.

## 45.8. Reconciliation Status Model

Conceptual Rust model:

```
pub enum PlaceholderStatus {
    ExactMatch,
    Missing,
    Unknown,
    Altered,
    DuplicateOccurrence,
    Ambiguous,
    UnsupportedLocation,
}
```

## 45.9. Reconciliation Result Model

```
pub struct PlaceholderReconciliationResult {
    pub placeholder: String,
    pub status: PlaceholderStatus,
    pub expected_occurrences: usize,
    pub actual_occurrences: usize,
    pub locations: Vec<DocumentLocation>,
    pub candidate_matches: Vec<String>,
    pub requires_user_review: bool,
}
```

The model must not contain original sensitive values.

## 45.10. Reconciliation Report Model

```
pub struct ReconciliationReport {
    pub recovery_id: String,
    pub document_id: String,
    pub total_expected_placeholders: usize,
    pub exact_matches: usize,
    pub missing_placeholders: usize,
    pub unknown_placeholders: usize,
    pub altered_placeholders: usize,
    pub duplicated_occurrences: usize,
    pub ambiguous_placeholders: usize,
    pub unsupported_locations: usize,
    pub results: Vec<PlaceholderReconciliationResult>,
    pub status: ReconciliationStatus,
}
```

Conceptual status:

```
pub enum ReconciliationStatus {
    Ready,
    ReadyWithWarnings,
    RequiresUserReview,
    Blocked,
}
```

The frontend-facing report must not contain original sensitive values.

Currently, the report also carries `warnings`, `job_nonce` (44.3) and `residual_warnings` (59.7). The status is `Blocked` when the returned document shares no expected tag with the container, holds no reported altered or ambiguous candidate, and has no uninspectable content that could explain the absence (D-57); it is a warning that names the evidence gap. An adapter mismatch between the recorded writer and the reader is a report warning (D-61). `PlaceholderStatus`, `ReconciliationStatus` and the result and report models match this section (`reconciliation/mod.rs`); the frontend-safe report structurally cannot hold an original value (D-47).

# 46. Restoration Engine

## 46.1. Restoration Modes

The restoration engine must expose separate logical operations:

```
strict_restore()
ai_assisted_restore()
```

The operations may share lower-level recovery and replacement utilities, but their validation policies must remain separate.

Currently, strict restoration is `commands::recovery::restore_document_impl` with `recovery::` (43.3), and rehydration is `restoration::ai_assisted_restore`, reached through `ai_assisted_restore` / `rehydrate_document` (D-46). Rehydration re-runs reconciliation itself and validates every decision against that analysis, so a stale report from the frontend cannot be applied; the sanitised hash is provenance only. A standard container is refused with `RECOVERY_MODE_MISMATCH`, a returned document of another format with `RECOVERY_FORMAT_MISMATCH`, and the returned document can never be the output path.

## 46.2. AI-Assisted Restoration Pipeline

```
Load Reconciliation Report
          |
          v
Validate User Decisions
          |
          v
Identify Approved Placeholder Mappings
          |
          v
Load Returned Document
          |
          v
Apply Original Values
          |
          v
Preserve Non-Sensitive Modifications
          |
          v
Write New Restored Document
          |
          v
Reopen Restored Document
          |
          v
Verify Restoration
          |
          v
Generate Restoration Report
```

## 46.3. Restoration Rules

The engine must:

- Restore only placeholders with valid mappings.
- Preserve non-sensitive content added by the external AI tool.
- Preserve non-sensitive text edits where supported.
- Preserve document structure where supported.
- Avoid restoring the entire original document over the returned document.
- Avoid replacing unknown placeholders.
- Avoid replacing unresolved altered placeholders.
- Avoid restoring into unsupported document locations.
- Generate a separate output document.
- Preserve the returned document unchanged.
- Preserve the original source document unchanged.

**A recognised tag is not authorisation to disclose.** A recognised tag proves a mapping exists. It does not prove the tag remains in its original semantic context: an external system may move, duplicate or reuse a valid tag in a different sentence. Restoration therefore requires the approvals in 46.6 and never restores every recognised tag automatically.

## 46.4. Restoration Conflict Resolution

The engine must accept explicit user decisions from the frontend.

Conceptual model:

```
pub enum ConflictDecision {
    ConfirmAssociation,
    RejectAssociation,
    LeaveUnresolved,
    ExcludeFromRestoration,
}
```

Conceptual request:

```
pub struct RestorationDecision {
    pub placeholder: String,
    pub candidate: Option<String>,
    pub decision: ConflictDecision,
}
```

Requirements:

- The frontend must not provide original sensitive values as restoration instructions.
- The Rust backend must resolve approved identifiers against the authenticated recovery mapping.
- The backend must validate all decisions.
- Invalid or conflicting decisions must be rejected.
- The user must be able to cancel restoration.
- Unresolved placeholders must remain unchanged.
- All decisions must be included in the restoration report.


The backend accepts all four `ConflictDecision` values. `ConfirmAssociation` and `RejectAssociation` apply only to an Altered placeholder with exactly one candidate that the reconciliation reported; a decision naming any other candidate, or an Ambiguous placeholder, is refused with `InvalidRestorationRequest` (45.6, owner decision D-68). A decision naming an unknown placeholder, or a second decision for the same placeholder, is refused the same way.

Current behaviour (`restoration/mod.rs`, D-109): ConfirmAssociation and RejectAssociation are accepted only for an Altered placeholder with exactly one candidate, and the candidate must be one the reconciliation reported; a confirmation of an Ambiguous placeholder keeps its own refusal; any other use is refused with `INVALID_RESTORATION_REQUEST`. LeaveUnresolved and ExcludeFromRestoration are valid for any status (only ExcludeFromRestoration is counted as excluded). The review window offers Confirm and Reject only on such rows.

## 46.5. Restoration Status Model

```
pub enum RestorationStatus {
    Complete,
    CompleteWithWarnings,
    Partial,
    Failed,
    Cancelled,
}
```

The application must not report `Complete` if required placeholders remain unresolved or required verification has failed.

Current behaviour: when the user approves nothing, reconciliation and decision validation still run and a `Partial` report with a warning is returned, but no output document is written (D-45). The restored document is re-opened and re-verified before success is reported. A cancelled restoration writes nothing and returns a report with status `Cancelled`, nothing restored and a warning that it was cancelled (D-111).

## 46.6. Approval and disclosure policy

1. **Preview.** Before output is written the user sees every proposed substitution with a bounded context window, grouped by category and token group, together with the validation status (45.8) of each tag.
2. **Category approval.** The user approves reconstruction by category and token group. Unapproved groups stay as tags.
3. **High-risk categories.** Account numbers, salaries or remuneration, health information, government identifiers and any category marked high risk by a preset or the user require a separate, explicit approval. The approval is given per category, or for every high-risk category at once with the review window's **Approve all high-risk categories** action, which counts as the explicit approval of each. **Restore all** never gives it (D-89).
4. **Eligibility is policy.** Whether a category may be reconstructed is defined by policy per category (`rehydration_eligible`, 13.0.2), not assumed for all categories.
5. **IPC boundary.** Original values stay in the Rust backend. At the preview step the frontend receives masked values (the first character and the length only, D-85), counts and context excerpts with the original value masked, never the plaintext mapping. Exactly what crosses the boundary at each step is listed in the technical design and is checked by a test.
6. **Report.** The restoration report lists every tag as restored, left unresolved, missing, unknown, altered, or extra (an occurrence beyond the recorded count). A repeated valid tag within the recorded count is not an error.
7. **Legal domain.** Legal tags (59.2.2) are eligible for rehydration under items 1 and 2. `PRIVILEGE` and `WORK-PRODUCT` are high-risk and need the separate approval of item 3 (owner decision D-M).

This section is normative. Implemented (D-85): nothing is approved by default; the user approves by category in the review window, which always opens before any restore; a fixed high-risk table (`restoration::HIGH_RISK_LABELS`) and any category the user marks high-risk need a second explicit approval; **Restore all** gives every category approval but no high-risk approval, **Mark all as high-risk** marks every category outside the fixed table, and **Approve all high-risk categories**, shown when more than one category is marked, gives every high-risk category both approvals; all three are toggles (D-89); the preview (`preview_rehydration`) shows the first character and length of each value with up to three context excerpts; the backend rejects an approval naming a category absent from the mapping, and counts unapproved entities in the report. Masking choice: the first character crosses the IPC boundary by owner decision D-85. Current behaviour (D-95): token-group approval (`excluded_placeholders`), the credential ineligibility table (`restoration::INELIGIBLE_LABELS`, `PreviewGroup.eligible`) and per-tag extra entries (`extra_occurrences`) are implemented. Current behaviour (D-126): single occurrences of an approved tag can be kept as tags (`excluded_occurrences`, 40.4).

# 47. Recovery Container
Recommended logical structure:
```Text
+----------------------------------+
| Magic Header                     |
+----------------------------------+
| Format Version                   |
+----------------------------------+
| KDF Type                         |
+----------------------------------+
| KDF Parameters                   |
+----------------------------------+
| Salt                             |
+----------------------------------+
| Nonce                            |
+----------------------------------+
| Encrypted Payload Length         |
+----------------------------------+
| Encrypted Payload                |
+----------------------------------+
| GCM Authentication Tag           |
+----------------------------------+
```
Example magic bytes:
```Text
REDACTIFY
```
The exact binary format must be versioned.

# 48. Recovery Container Extension

## 48.1. General Requirements

The existing `.rcpt` recovery container must be extended to support rehydration. Formats 1 to 3 share the envelope of section 47 (`docs/RECOVERY_FORMAT.md`: magic `REDACTIFY`, envelope byte, Argon2id parameters, salt, nonce, payload length, ciphertext, GCM tag; D-06). Format 4 uses envelope byte 2, a length-prefixed canonical header and the `RCS-1` suite (48.5.3).

The container must remain:

- Versioned.
- Authenticated.
- Encrypted.
- Protected against tampering.
- Validated before use.

Use the existing cryptographic requirements:

```
AES-256-GCM
Argon2id
SHA-256
```

Do not implement cryptographic primitives manually.

## 48.2. Recovery Payload

The encrypted payload of a rehydration-capable format 3 container has this shape (abridged from `docs/RECOVERY_FORMAT.md`, which is normative for the field set):

```
{
  "format_version": 3,
  "recovery_mode": "rehydration_capable",
  "recovery_id": "recovery-<16 hex>",
  "document": {
    "document_id": "document-<16 hex>",
    "original_filename": "project_report.docx",
    "original_format": "docx",
    "original_sha256": "<64 hex>",
    "redacted_sha256": "<64 hex, provenance only for rehydration>"
  },
  "placeholder_configuration": {
    "prefix": "RDT",
    "separator": "-",
    "sequence_width": 4,
    "categories": { "default": "ENTITY" },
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
        "original_value": "<sensitive>",
        "occurrences": [
          {
            "occurrence_id": "occurrence-001",
            "location": { "kind": "word", "paragraph": 3, "run": 1 },
            "segment_id": "document.xml",
            "original_context_hash": null,
            "original_text": "<sensitive: this occurrence's own text>"
          }
        ]
      }
    ]
  },
  "format_metadata": { "adapter": "docx", "adapter_version": "1.0" },
  "job_nonce": "<random hex, 43.2, 44.3>",
  "residual_warnings": ["<never quotes a value>"],
  "original_parts": [ { "name": "word/media/image2.jpeg", "redacted_sha256": "<64 hex>", "original": "<base64>" } ],
  "redactions": [ "<the per-occurrence RecoveryEntry records of 43.1>" ]
}
```

A `standard` format 3 payload (a reversible `fixed` or `blank` job) has the same shape without `recovery_id`, `placeholder_configuration`, `placeholder_mapping` and `job_nonce`. The field set of the frozen format 3 is defined by `docs/RECOVERY_FORMAT.md` and is not changed by this document. Content that format 3 does not carry (for example entity records keyed by value key) ships in format 4 (48.5). The `placeholder` fields hold the tag text of 40.2, for example `[RDT-PERSON-0001]`. In format 4, `rehydration.supported` is false, with a `reason`, when the replacement mode is `fixed` or `blank` (`standard_job`), when the container was migrated from format 1 or 2 (`legacy_container`, 48.5.5), or when the format is not rated for rehydration (37.5). Format 3 carries no `rehydration` object; its `recovery_mode` says whether rehydration is possible. `job_nonce` is present when rehydration is supported. The schema is not the final binary container encoding.

The format 4 `rehydration.reason` is `legacy_container` for a container upgraded from format 1 or 2, `format_not_rated` for a labelled job in a format not rated for rehydration (37.5, D-66), and `standard_job` for a fixed or blank job. A labelled job records each entry's label in `RecoveryEntry.label`, which is how the two standard cases are told apart (D-111).

All example original values and document metadata shown inside the encrypted payload must be treated as sensitive.

## 48.3. Recovery Container Versioning

The recovery format must distinguish between:

- Format 1 and format 2 containers (exact restoration only).
- Format 3 and later containers (exact restoration and rehydration).

Requirements:

- Existing recovery containers must remain readable according to their documented compatibility policy.
- The application must not treat a version 1 or version 2 container as rehydration-capable; it reports that the container predates rehydration.
- New fields must be schema-versioned.
- Unsupported versions must be rejected safely.
- Format migration must be explicit and tested.
- The binary container specification must be updated in `docs/RECOVERY_FORMAT.md`.

Do not change the binary container layout without updating its version and compatibility documentation.

Because every released format number is immutable (48.5), no field may be added to a released format, including format 2 and format 3. Format 3's field set is the one listed in `docs/RECOVERY_FORMAT.md` and RFV-03. Every field added during development is optional, so a reader accepts a format 3 container that lacks it.

## 48.4. Recovery Payload Integrity

The encrypted payload must contain sufficient information to validate:

- Recovery package identity.
- Original document identity.
- Sanitised document identity.
- Placeholder mapping integrity.
- Format adapter compatibility.
- Mapping schema version.
- Recovery mode.

The recovery file must be authenticated before its contents are trusted.

## 48.5. Recovery format versioning and suites

Decisions D-N to D-Q (section 79) fix the scheme below. Of the cryptographic design items in 48.5.6, two remain open and gate the format 4 writer.

**Current behaviour** (`crypto/v4.rs`, `recovery/mod.rs`): the format 4 reader is always compiled; the writer and `upgrade_recovery_file` are compiled only with the Cargo feature `recovery-v4`, which is off by default, and `recovery_v4_writer_enabled` reports which build is running. The `RCS-1` header carries the suite and profile ids, the KDF parameters and the compatibility manifest; it must be canonical JSON (the bytes must equal their own re-serialisation) and is covered by HMAC-SHA-256, verified before decryption, and used as the AES-GCM additional data. The format 4 payload is serialised as canonical JSON too (`crypto::v4::canonical_json`: keys sorted at every depth, no insignificant whitespace), and the manifest declares `redactify.recovery.mapping/1`, the mapping version the payload validator checks (D-112). The `audit/1` and `marker/1` schemas and the static manifest for formats 1 to 3 do not exist and are deferred (DEF-11).

### 48.5.1. Rules

| ID | Requirement |
|---|---|
| RFV-01 | A single outer `format_version` integer is the compatibility epoch. A build refuses, with `InvalidRecoveryFile` (REC-002), a format number it does not implement. It never falls back to the closest known format. |
| RFV-02 | A released format number, schema id, suite id and profile id is immutable: nothing is added to, removed from or reinterpreted in it. An incompatible change takes a new number or id. |
| RFV-03 | Format 3 is frozen at its release 1 field set, as listed in `docs/RECOVERY_FORMAT.md` (43.2). Optional fields added before release 1 (`job_nonce`, `residual_warnings`, `occurrences[].original_text`, `recovery_mode = standard`, `original_parts`) are part of that set; `original_parts` (D-74, D-75) is the last of them (amended 2026-11-29, D-83). Any later change takes format 4. |
| RFV-04 | Format 4 is the hardened format and ships in release 1. |
| RFV-05 | There are no intermediate numbers (no "3.5"). The word "vNext" is a roadmap codename and does not appear in normative text. |
| RFV-06 | A release writes exactly one format, the newest whose writer is enabled, and reads every format it implements. Writing an older format needs an owner decision. Until RFV-07 is met, release 1 writes format 3 for every reversible job (D-69). |
| RFV-07 | The format 4 writer is disabled until the independent cryptographic review in 48.5.6 is recorded. |

### 48.5.2. Independent schemas

Each schema is named `<domain>/<integer>` and starts at 1 when first declared in a manifest. Schema integers are independent of format numbers.

| Format | Payload | Mapping | Rehydration | Audit | Marker | Suite | KDF profile |
|---|---|---|---|---|---|---|---|
| 1 | `redactify.recovery.legacy/1` | none | none | none | none | `RCS-0` | `a2id-0` |
| 2 | `redactify.recovery.legacy/2` | none | none | none | none | `RCS-0` | `a2id-0` |
| 3 | `redactify.recovery.payload/1` | `redactify.recovery.mapping/1` | `redactify.recovery.rehydration/1` | none | none | `RCS-0` | `a2id-0` |
| 4 | `redactify.recovery.payload/2` | `redactify.recovery.mapping/1` (the format 3 mapping; a value-key entity mapping would be `/2`, D-112) | `redactify.recovery.rehydration/1` | `redactify.recovery.audit/1` | `redactify.recovery.marker/1` (D-F) | `RCS-1` | `a2id-1` |

Where format 3 already carries an explicit schema field (for example `mapping_version`), the manifest records that value; where it carries none, the manifest assigns the id by format number.

Status: the format 4 row's `payload/2`, `mapping/1` and `rehydration/1` ids are the ones the shipped format 4 manifest declares (`crypto/v4.rs`), and the suite and profile ids are checked in its header. The `audit/1` and `marker/1` schemas are deferred (DEF-11); the in-document marker of 44.3 item 4 is built (D-115) and is not yet a declared schema; until they are specified, a format 4 manifest does not declare them. The format 1 to 3 rows are the ids a static reader table will use; that table does not yet exist (DEF-11), and formats 1 to 3 are discriminated by their envelope byte and `format_version`.

### 48.5.3. Suites and profiles

| Id | Meaning |
|---|---|
| `RCS-0` | The suite of formats 1 to 3: AES-256-GCM payload encryption, Argon2id key derivation with the parameters stored in the container, SHA-256 digests. No HKDF hierarchy. |
| `RCS-1` | The format 4 suite: Argon2id master key (profile `a2id-1`), HKDF-SHA-256 purpose-restricted keys (salt = the container salt), AES-256-GCM with a 96-bit random nonce under a per-file key that encrypts exactly one message, one HMAC-SHA-256 over the canonical header and compatibility manifest verified before decryption, canonical JSON serialisation (sorted keys, no insignificant whitespace; a non-canonical header is refused), SHA-256 digests (D-70, D-73). |
| `a2id-0` | The Argon2id parameters of formats 1 to 3, as stored in each container. |
| `a2id-1` | Argon2id with enforced minimum parameters m = 46 MiB, t = 1, p = 1 (OWASP's second profile, D-70). The writer calibrates the time cost upward to about 0.5 s and records the result in the header. Parameters below the minimum, or above the reader ceilings (1 GiB, t 16, p 16; D-72), are refused before any key derivation. |

Each format allows exactly one suite initially (RFV-02). Suite ids exist from the start so a later suite is an addition, not a reinterpretation. HKDF context strings follow the pattern `redactify:rcs1:<purpose>:<schema integer>`. Format 4 uses `redactify:rcs1:payload-enc:1` (the AES-256-GCM key) and `redactify:rcs1:record-mac:1` (the HMAC key) (D-73).

### 48.5.4. Compatibility manifest

The manifest is the table of allowed combinations of format number, schema ids, suite and profile. For formats 1 to 3 it is a static table in the reader. For format 4 it is authenticated, in the container header. A reader (1) reads `format_version` and refuses an unknown value; (2) looks up the allowed combination; (3) refuses any declared schema, suite or profile outside it; (4) never reads a payload whose combination it has not matched exactly. Unknown, unsupported or incompatible combinations fail closed (SYS-Q-005 of the technical review).

### 48.5.5. Migration

- A migration is named by its endpoints: `migrate 1->4`, `migrate 2->4`, `migrate 3->4`.
- A migration writes a new container and never upgrades in place. It preserves the original bytes, authenticates and validates the original, writes to a temporary copy, validates schema, integrity and semantic equivalence, verifies the copy independently, and publishes it atomically without overwriting the original.
- A migrated format 1 or format 2 container records `rehydration.supported = false` with the reason `legacy_container`, because it has no per-occurrence mapping.
- A migrated format 3 container keeps its mapping and its `rehydration.supported` value, and keeps its job nonce (D-F).
- An interrupted migration leaves the original intact and is recoverable.
- A migration runs only on an explicit user action (`upgrade_recovery_file`), never automatically on open (D-70). It writes to a temporary file beside the destination, reads it back, checks semantic equivalence (document identity, redactions, recovery mode, mapping, job nonce), then renames; it refuses an existing destination or the source itself. It is refused while the format 4 writer is disabled (RFV-07).

### 48.5.6. Open cryptographic design decisions

Decided (D-70, D-73): canonical JSON instead of CBOR; the `a2id-1` minimum and upward calibration; the HKDF context strings, with a fresh key pair per file; random nonces under a per-file single-message key; one HMAC over the header and manifest (no per-record HMAC, so no parent-child binding). Still open, and gating RFV-07: the audit checkpoint storage and recovery procedure, deferred to a later release with a proposed design (DEF-19, D-114), and the independent review itself (reviewer, scope, vectors; DEF-11). The format 4 writer stays disabled until both are recorded.

# 49. Encryption Requirements

Algorithm: AES-256-GCM

Requirements:
- 256-bit key.
- Unique nonce per encryption operation.
- Cryptographically secure random nonce.
- Authenticated encryption.
- Authentication must be verified before parsing plaintext.
- Failed authentication must return an error.

Cryptographic primitives must not be implemented manually. Use a maintained Rust cryptography library.

# 50. Password-Based Key Derivation

Password-based encryption shall use: Argon2id

Requirements:
- Unique salt.
- KDF parameters stored with encrypted file.
- Parameters must be versionable.
- Password must never be stored.

Derived keys should exist in memory only as long as required.

KDF parameters read from a container header are untrusted input. They are checked against reader ceilings (memory at most 1 GiB, time cost at most 16, parallelism at most 16) before any key derivation, and a container outside them is refused with `INVALID_RECOVERY_FILE` (D-72; `crypto/mod.rs`). Format 4 also enforces the `a2id-1` minimum (48.5.3).

**Recovery input limits (as shipped).**

| Limit | Value | Where |
|---|---|---|
| Container size | 256 MiB, checked before the read | `recovery::MAX_CONTAINER_BYTES` |
| Placeholder entities | 100 000 | `recovery::validate_*` (D-58) |
| Format 4 header | 4 096 bytes | `crypto::v4::MAX_HEADER_LEN` |
| KDF parameters | m ≤ 1 GiB, t ≤ 16, p ≤ 16 | `crypto/mod.rs` (D-72) |
| Identifier / label | 64 / 32 characters | `placeholder::validation`, 13.0.1 |

Current behaviour (D-106): payload entries and occurrences and returned-document tokens are capped at 1 000 000.

# 51. Hashing

SHA-256 shall be used for document identity and integrity checks.

Example:
```Text
original_sha256
redacted_sha256
```
Hashes must not be used as passwords or encryption keys.

# 52. Recovery Validation

Before recovery:
```Text
1. Validate recovery container header.
2. Validate recovery version.
3. Derive encryption key.
4. Authenticate and decrypt payload.
5. Validate payload schema.
6. Calculate redacted document SHA-256.
7. Compare against stored hash.
8. Verify document format.
9. Apply restoration.
10. Verify reconstructed document.
```
If the redacted document hash differs:
```Text
Recovery must stop by default.
```
Steps 6 and 7 apply to exact (strict) restoration. Rehydration (44.2) treats the redacted document's hash as provenance only, and relies on the authenticated `document_id` association and on reconciliation instead.

# 53. Secure Memory Handling

The application should minimise retention of:
- Passwords.
- Derived keys.
- Original sensitive values.
- Decrypted recovery payloads.

Where practical:
- Zero cryptographic key buffers after use.
- Avoid unnecessary cloning of sensitive Rust strings.
- Drop decrypted recovery objects immediately after use.
- Never log sensitive objects.

Guaranteed RAM erasure must not be promised because operating systems, language runtimes, paging, and copies can affect memory persistence.

**Current behaviour** (owner decision D-72). Recovery passwords travel as `crypto::Secret`, which is zeroized on drop. Derived keys, the decrypted plaintext and the serialised payload are held in `Zeroizing` buffers. Decrypted recovery objects are dropped after use (D-91): the session keeps no recovery mapping; a reversible job writes its container beside the output (`recovery::job_container_path`) and drops the mapping; "Save Recovery File" opens that container with the job's password, drops the payload, and copies the file byte for byte without overwriting. `Drop` impls wipe `RecoveryEntry.original_value`, `PlaceholderEntity.original_value` and `OriginalPart.original` with `zeroize`. This narrows retention only: earlier allocator copies, serde intermediates and paging can persist, as stated above.

# 54. Security Requirements — Rehydration Workflow

## 54.1. Recovery Data Protection

All placeholder mappings containing original sensitive values must be encrypted using the existing recovery container design.

Requirements:

- AES-256-GCM.
- Argon2id.
- Cryptographically secure random salts and nonces.
- Authenticated encryption.
- Versioned KDF parameters.
- Authentication before plaintext parsing.
- No password storage.
- No raw key storage.
- No plaintext recovery mapping written to disk.

## 54.2. Frontend Security Boundary

The React frontend must not:

- Decrypt recovery containers.
- Generate cryptographic keys.
- Store original values in persistent browser storage.
- Perform placeholder-to-original-value replacement independently.
- Access unrestricted filesystem paths.
- Execute arbitrary commands.
- Communicate with external AI services automatically.

The Rust backend must remain authoritative for:

- Recovery authentication.
- Placeholder mapping.
- Reconciliation.
- Conflict validation.
- Restoration.
- Verification.

## 54.3. External AI Boundary

Redactify must not automatically upload documents to an external AI provider.

The external AI tool is outside the application's trust boundary.

The application must assume that the returned document may be:

- Rewritten.
- Reordered.
- Reformatted.
- Partially deleted.
- Duplicated.
- Converted to another format.
- Modified in ways that affect placeholder recognition.

The application must not assume that an external AI tool preserves placeholder identifiers exactly.

## 54.4. Placeholder Security

Placeholder identifiers must not contain:

- Original names.
- Original account numbers.
- Original email addresses.
- Original phone numbers.
- Original addresses.
- Other original sensitive values.

The application must warn that placeholders do not guarantee anonymity.

Contextual information, metadata, document structure, or unique facts may still reveal identities.

## 54.5. Logging and Diagnostics

Logs may contain:

- Recovery package identifiers.
- Document identifiers.
- Placeholder identifiers.
- Processing status.
- Counts.
- Error codes.
- Non-sensitive format information.

Logs must not contain:

- Original sensitive values.
- Decrypted recovery mappings.
- Recovery passwords.
- Encryption keys.
- Unredacted document text.
- Sensitive contextual excerpts.

Currently, the application initialises `env_logger` at level `warn` and no production code path writes a log record, so the rule above is met by the absence of logging rather than asserted by a test (66, DEF-9).


## 54.6. Detection and reference data

- Detection, OCR and rehydration make no network call. A test asserts it. Current behaviour: the crate links no HTTP client; `scripts/verify-offline.ps1` and the source-review suite check the bundle and the sources (D-17), and the Content Security Policy blocks every non-IPC connection.
- Reference lists and matched values are never logged, persisted in plaintext or returned to the frontend (17, 54.5). Candidate values stay in the backend (D-86). The source document preview masks every value the active rules or a candidate scan have detected and sends undetected text plain; a redacted output's preview is shown as written so a missed value stays visible (D-87).
- Print preview (D-150). *Redacted* shows what the export would write: `build_redacted_preview` runs the same redaction into a private temporary folder, deletes the folder, and holds the result in memory until the next build or until a document opens or closes. *Original* shows PDF and image pages (80.3) and, for an open Word document, the whole file (`read_original_docx`), every value included. The Word bytes are requested only while Original is shown for that document, dropped when the user leaves it, and never logged or stored. Other formats keep the masked text preview. The Word view is a close likeness drawn in the interface (`docx-preview`), and every link in it is made inert.
- Oversized or malicious reference lists and rules are bounded by count and size limits. Current behaviour (D-98): preset import is limited to 1 MiB, 1 000 rules and `schema` 1.

## 54.7. Returned documents are untrusted input

An externally modified document is treated as untrusted: no filesystem access beyond the authorised paths, no execution, bounded parsing, archive and entity limits, and cancellation before output is committed. A recovery container is selected by authenticated content and association, never by filename.

## 54.8. Threats

The threat assessment covers token transplantation, tags copied into an unrelated document, cross-job tag collision, a container selected by filename, malicious returned documents, guessed or unmapped values, original values in logs or temporary files, decrypted buffers, and denial of service through large token counts. Each threat has a mitigation and a test. The threat model is maintained in `docs/SECURITY_MODEL.md`. Their mitigations are in code: decrypted buffers (D-91), job nonce strength (D-101) and token counts (D-106).

# 55. Configuration Storage

Configuration directory shall use the operating system's standard application data/configuration path.

Contents as shipped (`storage/mod.rs`):
```Text
Redactify/
├── settings.json          section 56
└── custom-presets.json    the user's saved custom presets (57)
```
Built-in presets are compiled into the application (`presets.rs`) and are not
written to the configuration directory; `presets/*.json` in the repository are
generated copies (59). There is no log directory, because nothing is logged
(54.5, 66). The environment variable `REDACTIFY_CONFIG_DIR` overrides the
location; the test suites use it to isolate their configuration.

Recovery files must not be stored automatically inside the configuration directory.

# 56. Settings Schema

Example:
```JSON
{
  "schema_version": 1,
  "default_redaction_tag": "[RDT]",
  "default_replacement_mode": "labelled",
  "default_label_prefix": "RDT",
  "default_mode": "irreversible",
  "ocr_enabled": true,
  "ocr_language": "eng",
  "theme": "system",
  "default_output_directory": null,
  "case_sensitive_default": false,
  "format_options": { "markdown_code": false, "markdown_urls": false, "markdown_front_matter": false,
                      "json_keys": false, "html_sanitize_scripts": false, "html_sanitize_comments": false,
                      "ocr_language": "eng" },
  "residual_warnings_enabled": true,
  "residual_name_threshold": 2
}
```

These are the shipped defaults (`models::Settings::default`). Every field is
optional on read: a missing field takes its default, except
`default_replacement_mode` (below), so a settings file written by an earlier
version still loads.

| Field | Meaning |
|---|---|
| `case_sensitive_default` | Initial case sensitivity of a new rule |
| `format_options` | Per-format search options (27.1) |
| `residual_warnings_enabled` | Whether residual-risk warnings run (59.7) |
| `residual_name_threshold` | How many times an unredacted person-like value must appear before warning W1 fires (59.7) |

`ocr_enabled` is the single OCR switch, default `true` (27.1, 34).

`default_replacement_mode` accepts `fixed`, `labelled` or `blank` (section 38.1).
A missing value means `fixed`, so a settings file written by an earlier version
keeps its behaviour.

`default_label_prefix` is the prefix used in `labelled` mode (section 38.1). It
follows the constraints in section 13.0.1 and may be an empty string. A missing
value means `RDT`. The default was `REDACTED` before 1.4, so a settings file written by an earlier version without this field changes behaviour; an explicit value is kept (owner decision D-K = A). The same applies to `default_redaction_tag`, whose default is now `[RDT]`.

`theme` accepts `light`, `dark` or `system`.

`system` is the default. A missing or invalid value is treated as `system`. Currently, the frontend applies that rule (`settingsStore`, D-33); the backend stores `theme` as an unchecked string.

Settings are validated by `update_application_settings`. An invalid prefix or tag must be rejected with `INVALID_SETTINGS` (13.0.1). Current behaviour (D-111), every `validate_settings` refusal is `INVALID_SETTINGS`, and `theme` must be `light`, `dark` or `system`.

The theme affects only the application interface. It does not affect document
processing, redaction output, recovery containers or verification results.

# 57. Preset Schema

A built-in preset is exported as one JSON file per preset (`presets/pii.json`,
`financial.json`, `credential.json`, `legal.json` and `project.json`),
generated from the compiled tables by the `export_presets` example and
drift-guarded by `src-tauri/tests/presets_data.rs` (D-08):

```JSON
{
  "schema_version": 1,
  "id": "pii",
  "name": "Personally Identifiable Information",
  "description": "Common PII and Australian identifiers. A detection aid, not a guarantee of complete PII detection.",
  "rules": [
    {
      "id": "preset:pii:pii-ssn",
      "name": "US SSN-shaped identifier",
      "pattern": "(?<!\\d)\\d{3}-\\d{2}-\\d{4}(?!\\d)",
      "match_type": "regex",
      "case_sensitive": true,
      "whole_word": false,
      "enabled": true,
      "replacement": null,
      "category": "pii",
      "priority": 0,
      "confidence": 0.75,
      "label": "SSN"
    }
  ]
}
```

The generated files are authoritative for every rule. Preset ids are `pii`,
`financial`, `credential` (D-11), `legal` (D-102) and `project` (D-118); rule ids
are `preset:<preset>:<rule>`.

A custom preset is exported by `export_custom_preset` as
`{ "schema": 1, "kind": "redactify-preset", "name": ..., "rules": [...] }` and
imported by `import_custom_preset`, which validates every rule through the
same compile and label checks as the rule editor (D-32), within the D-98
limits: at most 1 MiB, 1 000 rules and `schema` 1.

# 58. Custom Rule Schema

Example:
```JSON
{
  "id": "rule-a3b8",
  "name": "Project Name",
  "pattern": "Project Falcon",
  "match_type": "literal",
  "case_sensitive": false,
  "whole_word": false,
  "replacement": "[RDT]",
  "category": "custom",
  "enabled": true,
  "priority": 100,
  "label": "PROJECT"
}
```

`label` is optional. When it is absent, a rule in `labelled` mode takes its
label from the built-in category map, else `ENTITY` (13.1, D-100); an empty or
whitespace-only label is rejected with `INVALID_RULE` (D-28). The rule editor
can suggest a semantic label (`suggest_label`) but does not require one.

A short literal rule that matches inside longer words (for example `the` inside
`other`) is flagged by the interface with a count and examples, and the user is
offered a one-click switch to whole-word matching for that rule; the default
stays "match anywhere" (owner decision D-76, `src/services/partialWordMatches.ts`).

# 59. Built-In PII Presets

Initial Australian PII patterns should include detection for:
- Email addresses.
- Australian mobile numbers.
- Australian telephone numbers.
- Postcodes.
- BSB numbers.
- Australian bank account patterns.
- Tax File Number-like patterns.
- ABN-like patterns.
- Card numbers.

Where validation algorithms exist, pattern matching should be combined with validation.

Example:
```Text
Credit card:
Regex candidate detection
       +
Luhn checksum
```
Presets must be documented as detection aids and not guaranteed PII detection.

## 59.1. Preset labels

Every built-in preset rule carries a label, used when the replacement mode is
`labelled`. The label is the rule's noun; the number is added at replacement
time (section 38.1.1.1).

| Preset | Rule id | Rule | Label | Category |
|---|---|---|---|---|
| PII | `pii-email` | Email address | `EMAIL` | contact |
| PII | `pii-ssn` | US SSN-shaped identifier | `SSN` | pii |
| PII | `pii-au-mobile` | Australian mobile | `AU-MOBILE` | contact |
| PII | `pii-au-landline` | Australian landline | `AU-PHONE` | contact |
| PII | `pii-phone-generic` | Generic phone | `PHONE-NO` | contact |
| PII | `pii-au-tfn` | Australian TFN | `AU-TFN` | pii |
| PII | `pii-au-abn` | Australian ABN | `AU-ABN` | organisation |
| PII | `pii-au-postcode` | Australian postcode | `AU-POSTCODE` | pii |
| PII | `pii-credit-card` | Payment card number (Luhn-validated) | `CARD-NO` | financial |

These are the nine rules of the shipped PII preset (`presets.rs`, `presets/pii.json`). The payment-card rule is deliberately in both the PII and the Financial presets, so a user who enables only PII still has card numbers covered (owner decision D-G = A).

The ordinary spellings of each value are matched: spaces or hyphens in an SSN, a TFN or an Australian number, `+61` and `(0)`, and any international number written with `+`. A number from 1900 to 2099 is not a postcode where the words around it mark a year (`in 2019`, `March 2024`, `(Smith, 2007)`); other four-digit numbers are tagged (D-169).

With the default prefix, an email address becomes `[RDT-EMAIL-0001]`, and a
credit card becomes `[RDT-CARD-NO-0001]`.

A preset rule's label is fixed and is not editable, for the same reason its
pattern is not: a built-in preset is a known quantity, and letting a user rename
it would make two installations of Redactify describe the same document
differently.


## 59.2. Detection presets extension

### 59.2.1. Current state

Five built-in, regular-expression presets exist: PII (9 rules), Financial (8), Credential (11), Legal (6) and Project (2). No preset rule detects person names, street addresses, stakeholders, schedule-related dates or attributed quotations; the candidate engine (3.3.1, 17) proposes person, organisation, code-name and quoted-term candidates for the user to add as rules. The credit-card rule appears in both the PII and Financial presets by decision (D-G = A).

The Rust tables now include `fin-swift`, `cred-stripe-test` and the Legal preset, and match Python on the token-assignment value group, the password word boundary, the postcode category and the default confidence. Current behaviour (D-107): the Rust presets are at parity with the Python table. Current behaviour (D-102): the Rust and Python Legal presets carry the same keyword-anchored rules.

### 59.2.2. Policy domains

| Domain | Scope |
|---|---|
| PII | Names, addresses, contact details, employee numbers, dates of birth, government identifiers, IP addresses |
| Financial | Bank names, account identifiers, salaries, invoice and project amounts, quotes and tender prices, payment terms, percentages and rates, attributed quotations |
| Project | Project names and codes, stakeholders, activity locations, schedule-related dates |
| Legal | Legal privilege markers, case numbers, court names, citations, docket identifiers, attorney-client privilege phrases and work-product doctrine markers. Labels: `CASE-NO`, `COURT`, `CITATION`, `DOCKET`, `PRIVILEGE`, `WORK-PRODUCT`. Rehydration-eligible; `PRIVILEGE` and `WORK-PRODUCT` are high-risk and need the separate approval of 46.6 item 3 (owner decision D-M = A, 2026-11-29). The Rust and Python Legal presets are built (D-102) |

The domains may share detection mechanisms but not necessarily sensitivity classes, retention rules or reconstruction permissions. Organisation names belong to the Organisation category, not to person PII. A stakeholder match reuses person and organisation detection and carries a project-specific label.

Legal preset rule ids and labels: `legal-case-number` CASE-NO, `legal-docket` DOCKET, `legal-court` COURT, `legal-citation` CITATION, `legal-privilege` PRIVILEGE, `legal-work-product` WORK-PRODUCT.

### 59.2.3. Detection stages

1. **Stage 1:** deterministic rules: patterns, validators, label-context rules (a value after a keyword such as `BSB`), proximity rules, job-scoped reference lists, custom rules.
2. **Stage 2:** deterministic context heuristics (a title followed by a capitalised sequence, a `Name:` label, a quotation followed by an attribution verb) with a documented false-positive budget.
3. **Stage 3:** a local model for contextual classification (D-D).

Stage 3 is not built (DEF-16). As researched (D-117, experiment D-131, `docs/research/DEF16_local_model_spike.md`): the MIT-licensed `dslim/bert-base-NER` ONNX model (431 MB, English; person, organisation, location and miscellaneous names) loads and runs offline in the shipped `rten` runtime with every operator supported (load 107 ms, median 15.7 ms per short sentence, peak memory 427 MB on one fast desktop CPU), and found all 16 entities of an 8-sentence synthetic set with no false positives. That set is small and easy and is not evidence of accuracy on real documents. Nothing is added to the application; building it needs a separate decision covering a larger evaluation, long-segment windowing (512 tokens), non-English text and installer size.

Detection prefers fewer missed items to fewer false positives, provided the review workflow is efficient (17.1).

## 59.3. Person names and addresses

Person-name detection uses job-scoped reference lists and label-context rules first. A capitalised-sequence heuristic is a separate, optional rule with a stated false-positive risk. Jurisdiction-specific identifiers (AU, NZ, UK, US, EU) are added as data in presets, not as hard-coded logic.

Current behaviour (D-121): candidate review proposes street addresses (kind `address`, label ADDRESS, score 0.6: a number, one to three capitalised words and a street type) and, only when the user turns it on, capitalised word sequences as names (score 0.5; leading grammar words and titles dropped, never at a sentence start; the checkbox states that places and headings may also be proposed). Neither is pre-ticked on its own. Label-context and title rules are unchanged.

## 59.4. Financial amounts and attributed quotations

A commercially sensitive amount is distinguished from an ordinary number by a rule with counter-examples: `$1,250,000 project cost` is a candidate; `3 milestones` is not. An attributed quotation is a verbatim quotation tied to a named person; the rule and its limits are documented. For XLSX and CSV the redacted value stays aligned with its row and column.

## 59.5. Project preset and schedule context

Project names and codes come from user-entered terms, an imported project register (Excel or CSV) and patterns such as `Project Alpha` or `PRJ-1234`. A date is a candidate only when schedule context is present. The schedule-context rule is deterministic and parameterised: a configurable keyword list and a configurable window (a number of words in the same sentence, table row or cell). Default values come from the detection design (WP1 Task 6) and are approved by the owner. Dates without schedule context are not redacted.

Current behaviour (D-118): the built-in preset `project` has `project-name` (`Project` followed by a capitalised word that is not a common role or document word such as Manager, Plan or Team; label PROJECT) and `project-code` (`PRJ-` or `PROJ-` and 3 to 6 digits; label PROJECT-CODE), category `project`, identical in Rust and Python. A project register is imported as a reference list (TXT or CSV, D-115); Excel import is not built. Schedule-context dates are not built.

Current behaviour (D-119): the keyword window applies to candidate review. A keyword (a built-in list, plus up to 100 user keywords of up to 64 characters) within `keyword_window` words (default 4, at most 12, 0 off) before a shape-only candidate, in the same sentence, adds a `keyword-window` signal of 0.3, lifting a 0.4 shape signal to 0.58. It never creates a candidate and does not boost structured or context-detected candidates. The default is an implementation value pending the WP1 Task 6 design. Proximity rules and named validators in a `detection/` module are not built.

## 59.6. Reference data and rule packs

- A reference list (employees, customers, projects, stakeholders) is job-scoped and held in memory only in the first release. Persistent storage requires encryption under its own key and a separate decision.
- Recovery mappings stay in the authenticated recovery container and are never combined with reference lists.
- Rule packs extend the existing preset import and export (FR-015). Signing, trust anchors, key rotation and revocation are deferred (D-C = A; DEF-17); the preset import shows that preset files are unsigned and should be imported only from a trusted source (D-115). Unsigned packs are imported only after schema validation and the regular-expression limits of section 19. A signed pack is not thereby trusted to be safe to execute.

Current behaviour (D-115): the Rust application imports a reference list from TXT or CSV (first column, quotes honoured) under one label, at most 100 000 values of up to 512 characters and a 64 MiB file, held in memory for the open document only; the interface sees only the list's name, label and count. The Python reference engine has an in-memory reference list (`redactify/reference_lists.py`, at most 100 000 values of up to 512 characters, no persistence). Current behaviour (D-98): preset import is limited to 1 MiB, 1 000 rules and `schema` 1.

Current behaviour (D-129): SHA-256 pins. `Settings.trusted_preset_hashes` (at most 200 lower-case SHA-256 values) changes only through `trust_preset_file` and `untrust_preset_hash`; a settings write keeps the stored pins. `inspect_preset_file` reports a file's hash and whether it is pinned. On import a pinned file imports directly; any other file shows its SHA-256 with **Import once**, **Trust and import** and **Cancel**. A pin means only that the user trusted that exact file: it does not identify the author, and signing stays deferred. The file is hashed at inspection and read again at import, so a file replaced in between is imported without its pin being re-checked; its rules are still validated.

## 59.7. Residual-risk warnings

The first version consists of deterministic warnings: repeated unredacted capitalised names, unredacted dates near redacted ones, and low-confidence OCR text. The interface states that Redactify reduces disclosure risk but cannot guarantee anonymity or complete detection.

Current behaviour (`engine/residual.rs`, setting `residual_warnings_enabled`, default on): three checks run over the redacted text in a fixed order:

| Id | Warning | Rule |
|---|---|---|
| W1 | Person names | A person candidate (3.3.1) or reference-list value that survives redaction, is not covered by an enabled rule, and repeats at least `residual_name_threshold` times (default 2) |
| W2 | Dates near redactions | A surviving match of an enabled rule the user classified as a date rule, in the same sentence as a written tag. A job with no date rule raises no W2 warning |
| W3 | Low-confidence OCR | An OCR word read below a fixed confidence of 0.80 |

Every warning is informational: it never blocks the job and never names a value. The warnings are returned with the job, shown in the reconciliation report, and stored in the format 3 payload as `residual_warnings`.

## 59.8. User words for built-in presets (D-144)

The built-in presets are both working examples and a starting point a user can
extend with their own words, as they can with custom presets. The built-in rules
themselves stay protected (PRD FR-015): a user's words add to a preset and never
change or remove a built-in rule.

- The folder `presets` inside the configuration directory (55) holds one UTF-8
  text file per built-in preset id: `pii.txt`, `financial.txt`, `credential.txt`,
  `legal.txt`, `project.txt`. The application creates the folder and, for each
  preset without a file, a starter file of comment lines that states the format
  and names what the preset already finds. An existing file is never changed.
- One word or phrase per line. Blank lines and lines starting `#` are ignored,
  lines are trimmed and case-insensitive duplicates are dropped.
- A word matches as a whole word, ignoring case, and is literal text, never a
  pattern. Words become rules `preset:<id>:extra-words-<n>` of match type `Regex`,
  split so that no pattern exceeds the 4096-character limit (19), with the label
  `<ID>-TERM`, omitted where the label would disclose a word (13.0.1).
- A file larger than 1 MiB, with more than 1000 words, with a word of more than
  100 characters or containing a control character, or that is not UTF-8, is not
  applied. The warning names the file, the line number where one exists, the
  reason and how many saved words are used instead; it never repeats a word.
- The application keeps the last good copy of each file's words in
  `preset-words.json` in the configuration directory (D-146), written to a
  temporary file and renamed. A file that reads cleanly replaces the copy, so an
  emptied file removes the words. A file that does not leaves the copy in use. A
  missing file is recreated from the copy and reported. A missing or damaged copy
  is treated as empty and never stops the application.
- The files are read when the preset list loads (start, reload and after a preset
  change). No SHA-256 pin (59.6) is required: a file holds words only, runs no
  code, and can only add redaction.
- The frontend shows the folder, each preset's word count or skip reason, and a
  control that reloads the words; reloading updates the words of an enabled preset.
- A control opens the folder in the system's file manager (D-172). The backend
  starts that one program by its full path with the folder as its only argument;
  the frontend sends no path.

# 60. Financial Presets

Financial detection should include:
- $ amounts.
- AUD currency values.
- Other configured currencies.
- BSB patterns.
- Bank account patterns.
- Credit card candidates.
- IBAN patterns where enabled.
- Invoice IDs.
- User-configurable account identifiers.
- Lightweight user-supplied data sets of such values (reference lists, built: D-115).

## 60.1. Financial preset labels

| Preset | Rule id | Rule | Label |
|---|---|---|---|
| Financial | `fin-credit-card` | Payment card number (Luhn-validated) | `CARD-NO` |
| Financial | `fin-amex` | American Express card number | `CARD-NO` |
| Financial | `fin-bsb` | Australian BSB | `BSB` |
| Financial | `fin-iban` | IBAN | `IBAN` |
| Financial | `fin-swift` | SWIFT/BIC code | `SWIFT` |
| Financial | `fin-invoice` | Invoice identifier | `INVOICE` |
| Financial | `fin-amount` | Currency amount | `AMOUNT` |
| Financial | `fin-account` | Bank account number | `ACCOUNT` |

A BSB written without a hyphen is matched only after the word `BSB`, and a SWIFT code outside Australia only when it holds a digit or follows `SWIFT` or `BIC`, because the bare shapes are ordinary numbers and words. An amount may have its currency before or after it, and a word such as `million` (D-169).

Every Financial rule has category `financial`. "Other configured currencies" and user-configurable account identifiers are met by custom rules; no separate configuration exists.

## 60.2. Credential preset labels

| Preset | Rule id | Rule | Label |
|---|---|---|---|
| Credential | `cred-stripe-live` | Stripe live secret key | `API-KEY` |
| Credential | `cred-stripe-test` | Stripe test secret key | `API-KEY` |
| Credential | `cred-github-token` | GitHub token | `TOKEN` |
| Credential | `cred-aws-access-key` | AWS access key id | `API-KEY` |
| Credential | `cred-jwt` | JSON Web Token | `TOKEN` |
| Credential | `cred-private-key` | PEM private key block | `PRIVATE-KEY` |
| Credential | `cred-private-key-line` | One 64-character line of a private key | `PRIVATE-KEY` |
| Credential | `cred-password-assignment` | Password assignment | `PASSWORD` |
| Credential | `cred-api-key-assignment` | API key assignment | `API-KEY` |
| Credential | `cred-token-assignment` | Token assignment | `TOKEN` |
| Credential | `cred-connection-string` | Connection string | `CONNECTION-STRING` |

`cred-private-key` covers the block from its first line to its last. Where each line is a paragraph of its own, as in DOCX, the first line and every full line are removed and a shorter last line stays (D-169).

Every Credential rule has category `credential`. For the password, API-key and token assignment rules only the value after the label is redacted, so the label (`password=`) survives, in both engines (D-107).

# 61. File Validation

Input files must be validated using:
```Text
File Extension
      +
File Signature / Magic Bytes
      +
Format Parser Validation
```
Extension mismatches shall generate warnings or rejection depending on severity.

Current behaviour (D-97): a signature/extension mismatch is warned on open and in the job report (`formats::extension_mismatch_warning`). Every path from the frontend is validated in Rust before it is opened: traversal components, NUL bytes and paths outside the authorised root are refused with `PATH_NOT_PERMITTED` (`commands/mod.rs`, D-02; the shipped app never sets the root, so that last check is not in effect: STATUS "Known faults", 9), and an input larger than 512 MiB is refused with `RESOURCE_LIMIT_EXCEEDED`.

## 61.1. Replacement interface

The settings panel offers the three replacement modes (section 38.1):

| Mode | Shown as |
|---|---|
| `fixed` | Replace with a fixed tag |
| `labelled` | Replace with a label naming the kind of value |
| `blank` | Blank out, preserving length |

The choice persists as `default_replacement_mode`.

When `labelled` is selected, the panel shows a **Tag prefix** field, defaulting
to `RDT`, that persists as `default_label_prefix`. The field may be left
empty. A prefix that breaks section 13.0.1 is rejected with the constraint named.

When the user selects `fixed` or `labelled` for a PDF job, the panel states that
the output layout will differ from the input (section 29.1). A reversible job
accepts every replacement mode (sections 38.1.2 and 39), so the panel refuses no
combination and names no substitute mode.

The rule editor offers a **Label** field for a custom rule, with help text
stating that it is used when the job replaces matches with labels. The field is
optional and its absence is not an error. The rule list shows a rule's label as
a badge, so a user can see which rules will produce which tag.

When Reversible + Encrypted Recovery is selected with `fixed` or `blank`, or for a format not rated for rehydration (37.5), the panel states that AI rehydration is unavailable and only exact restoration works (38.3). The panel never shows a rehydration control for such a job. Current behaviour (D-104): the pre-job notice covers unrated formats.

The interface highlights written tags in the preview and shows the default prefix in its help text. Current behaviour (D-105): the interface uses the RDT default (preview highlight, help text, test set-up).

## 61.2. Security of labels

**A label reveals the kind of value, not the value.** `[RDT-SSN-0001]`
states that an SSN was here; it does not state which one. The information
disclosed is a classification the rule author already chose, and the rule is
visible in the application's own settings.

**Labels are more guessable than a uniform tag.** A reader who knows the presets
can infer what a tag replaced. This is the purpose of the feature, but it is a
disclosure that `fixed` mode does not make. The owner accepted it when
`labelled` became the default (D-166); a user who does not want it selects
`fixed`.

**A label and a prefix are validated before use.** Neither can contain `]` or a
newline, so neither can terminate its own tag early and inject text into the
document.

**The recovery container is unchanged in strength.** Originals are encrypted
with AES-256-GCM under an Argon2id-derived key, exactly as before. Adding a
label to the payload adds no new plaintext outside the container.

**Irreversible means irreversible.** A labelled tag in an irreversible job is
not a recovery hint; there is no container to restore from. The interface says
so (section 42).

**Case-folded numbering discloses equality of case variants.** Under a
case-insensitive rule, a reader learns that two gaps differ at most in
capitalisation. The rule author chose case-insensitive matching, so the
disclosure follows from the rule, not from the value.

## 61.3. Output destinations

Every destination the user names for a written file must carry a file type. The
native save dialog does not append one, and its filter always offers "All
files", so a name with no type is a real outcome rather than a hypothetical one.

The rule is enforced twice:

1. **In the interface**, before anything is written. A name with no file type is
   refused and the user is told what to add; the job does not run. A name whose
   type does not match the document is confirmed first and written only after
   that confirmation, because the bytes keep the document's real format whatever
   the name says.
2. **In the command layer**, so a request that does not come from the interface
   is refused too (section 9). `validate_output_path` rejects a destination with
   no file type with `MissingFileType` (section 67). A trailing dot yields an
   empty extension and a dot-file yields none, so both are refused, which is the
   same rule the interface applies.

The four destinations are the redacted output, an exported copy, the restore
target and the recovery container. The recovery container's type is
`.rcpt` (section 47); the other three take the document's own type.

A restore destination given as a bare file name (no directory) is written beside
the redacted document being restored, never in the process working directory,
which for an installed application is wherever it was launched from. Evidence:
`src-tauri/tests/restore_destination.rs`.

The destination's type is deliberately **not** compared against the document's
type as an error. Nothing in the write path consults the destination's
extension: `apply_redactions` selects its writer from the *input* format, and
`save_redacted_document` copies bytes. A mismatch is therefore a disclosure to
the user, not a fault to refuse.

# 62. Testing Requirements

The feature is complete when all of the following are covered by tests that
fail without it:

| Area | Cases |
|---|---|
| Replacement | `labelled` writes `[RDT-SSN-0001]`; a rule with no label takes the built-in category map's label, else `ENTITY` (13.1, D-100); `blank` still blanks; a label is never re-scanned |
| Prefix | An empty prefix writes `[SSN-0001]`; a custom prefix writes `[X-SSN-0001]`; a prefix containing `]`, a newline, a space or more than 32 characters is rejected with `InvalidSettings`; a missing `default_label_prefix` behaves as `RDT` |
| Numbering | Two occurrences of one value share a number; a third distinct value gets the next; numbering follows first appearance in document order; the same value matched by two rules gets one tag whose label follows the precedence rule; the ten-thousandth distinct value is `10000`; two runs over one input produce identical output |
| Case comparison | Under a case-sensitive rule, `Proposal` and `PROPOSAL` receive two numbers; under a case-insensitive rule they share one; a value matched by rules that disagree on case sensitivity uses an exact key |
| Document order | Numbers follow the per-format order in 38.1.1.1; a value found only in metadata receives the next unused number, after all body values |
| Numbering security | A number is not derived from the value, so two different values with the same shape do not collide |
| Validation | A label that is empty, too long, or contains `]` is rejected with `InvalidRule`; a rule with no label is accepted |
| Presets | Every built-in preset rule has a label; every label satisfies the character rule |
| Serialisation | A rule JSON without `label` deserialises and behaves as `fixed`; a version 1 container still restores |
| Recovery | A labelled job records the tag; restoration of a labelled document is byte-identical to the original; **two occurrences of one value sharing a tag restore to their own positions**; two rules sharing a label restore correctly; case variants sharing a tag restore to their own capitalisation |
| Verification | A labelled document passes verification; no written tag is reported as a residual match; a tag is recognised by recorded position, so original text beginning with `[RDT-` is still checked |
| Metadata and raw content | A PDF whose body text is clean but whose Info dictionary holds a match fails verification; a match in the decoded bytes of any object or stream fails verification |
| PDF layout | A `Fixed` or `Labelled` PDF job removes the original text from the content stream; each adjusted line yields one `LAYOUT_ADJUSTED` warning; substituted fonts are listed in the report |
| PDF mode restriction | No mode is refused: a reversible PDF job with `Blank`, `Fixed` or `Labelled` succeeds, writes a container, and restores |
| Irreversible | No container is written; the label and number are still present; the extended warning is shown |
| Interface | The mode selector persists the choice; the prefix field appears for `labelled` and persists; the label field appears for a custom rule; the rule list shows the label badge; the PDF layout notice appears |
| Theme | light, dark and system render correctly; the quick toggle switches themes; system follows OS changes; the choice persists; an invalid value falls back to system; changing theme does not alter document-processing results |
| Detection | A reference-list name is detected; a label-context rule matches only after its keyword; a `$1,250,000 project cost` is a candidate and `3 milestones` is not; a date without schedule context is not redacted and a date inside the keyword window is; every built-in rule still validates unchanged under the extended schema |
| Review | A high-confidence match is preselected and can be deselected; a candidate match is unselected; a low-confidence OCR match is never preselected; evidence is absent from the default frontend result |
| Modes | Exactly two redaction modes exist in Rust, TypeScript and the settings schema; a reversible labelled job writes a format 3 container with `recovery_mode = rehydration_capable`; a reversible `fixed` or `blank` job writes format 3 with `recovery_mode = standard` and still restores exactly; a format 4 container records `rehydration.supported` with a reason when false; a version 2 container restores exactly and is refused for rehydration; rehydration is offered only on a hash mismatch, after the notice of 44.2.1, and only when supported |
| Original parts | A reversible DOCX job restores a pixel-redacted image and the cleared `docProps/core.xml` byte-identically by exact restore and by rehydration; a part changed after redaction is left and reported (43.4) |
| Verification counting | A hit inside a format-required structural name does not count as a residual match; a hit in content or in a real document property does (69, D-77) |
| Page count | A PDF with a properties block counts only its pages (1); a two-page PDF reports 2; a text file reports 0 (12.1; `page_count.rs`) |
| Restore destination | A bare restore file name is written beside the redacted document, not in the working directory (61.3; `restore_destination.rs`) |
| Verification notice code | An informational job notice (a format not rated for rehydration, and text that already looks like a tag, 40.5) is reported as `NOTICE`, never `GENERAL`, because `GENERAL` means a verification step could not run and reads as FAILED (70.1; `verification_notice_codes.rs`) |
| Interface feedback and keyboard | Export and Verify state why they are disabled, for each gate state; the rule tabs move, wrap and activate by keyboard; a dialog holds focus, closes on Escape and returns focus; the preview note says detected values are hidden; Settings lists planned features as disabled (6.5, 6.6; vitest `ActionBar.blocked`, `RulesPanel.keyboard`, `useModalBehaviour`, `DocumentPreview.hint`, `SettingsDialog.features`, and the browser flows in `e2e/gui_evaluation.e2e.ts`) |
| Relabelled tags | A returned tag with the job's prefix and an expected tag's number under another label is that tag's single Altered candidate; a different prefix, or a number written differently (`01` for `0001`), is not; when a same-number tag exists, edit-distance candidates are not offered (45.6, D-164; `reconciliation::tests`) |

Where the tests are. Rust unit tests sit beside the code (`cargo test --lib`); cross-module tests are in `src-tauri/tests/`; frontend tests are `src/**/*.test.ts(x)` (vitest); the Python reference engine's suite is `tests/` (pytest). `tests/traceability.json` and `docs/REQUIREMENT_TRACEABILITY.md` map requirements to tests, and `tools/audit_test_coverage.py` audits the mapping. Where the **Detection** and **Review** rows above describe a feature still deferred in 72.1, its tests are required when it is built and do not gate release 1; built features are tested now. The row "a high-confidence match is preselected" applies to the candidate review as shipped (17.1).

## 62.1. Test quality gates

The seven test quality gates of the test-suite specification (spec 1.2 section 20) are checked statically by `tools/verify_quality_gates.py` over `tests/`, `src/**/*.test.ts[x]` and `src-tauri/tests/`. No test is run by this check.

- **Enforced** (a failure fails the gate): Gate 1, traceability: every test file cites a requirement, contract or assessment item (a `Requirement:` tag, a TRD or spec section, a `DEF-n` or `D-n` item, or a PRD identifier). Gate 7, no weakening: no `pytest.mark.skip`/`skipif`, no `#[ignore]`, no `it.skip`/`.only`/`.todo`/`xit`, and no `xfail` unless it is `strict=True` with a reason citing an open `DEF-n` of 72.1. A file the checker cannot parse fails.
- **Reported** as counts: Gate 2 (`Technique:` tag), Gate 3 (`Oracle:` tag), Gate 6 (synthetic-data marker).
- **Manual review**: Gate 3 provenance of expected values, Gate 4 (fails when the feature is broken), Gate 5 (determinism).
- A runtime `pytest.skip()` (an environment check, such as Tesseract absent) is reported as a warning, not a failure.

(D-154)

---
# 63. Testing Requirements — Rehydration Workflow

## 63.1. Placeholder Unit Tests

Test:
- Unique ID generation.
- Sequence generation.
- Category generation.
- Custom prefixes.
- Per-rule labels and the label precedence of 38.1.1.1.
- Collision detection.
- Invalid identifier rejection.
- Existing placeholder text in source documents.
- Multiple entities with identical original text.
- Multiple occurrences of the same entity.
- Mapping serialisation.
- Mapping validation.

## 63.2. Recovery Tests

Test:
- AI-assisted recovery payload generation.
- AES-256-GCM encryption.
- Argon2id key derivation.
- Incorrect password.
- Tampered ciphertext.
- Invalid authentication tag.
- Invalid recovery version.
- Invalid mapping schema.
- Missing mapping fields.
- Duplicate entity IDs.
- Duplicate placeholder identifiers.
- Recovery/document association mismatch.
- Compatibility with existing recovery formats.

## 63.3. Reconciliation Tests

Test at minimum:
1. All placeholders returned unchanged.
2. One placeholder missing.
3. All placeholders missing.
4. Unknown placeholder added.
5. Placeholder sequence altered.
6. Placeholder prefix altered.
7. Placeholder category altered.
8. Placeholder duplicated.
9. Expected repeated occurrence preserved.
10. Additional valid occurrence introduced.
11. Placeholder split across text runs.
12. Placeholder split across paragraphs.
13. Placeholder moved to another section.
14. Placeholder moved to another table cell.
15. Placeholder moved to another spreadsheet cell.
16. Placeholder moved to another slide.
17. Placeholder removed by AI rewriting.
18. Placeholder changed by punctuation.
19. Placeholder changed by whitespace.
20. Similar-looking but incorrect placeholder.
21. Two candidate mappings with ambiguous context.
22. Unknown placeholder with a valid-looking sequence number.
23. Malformed document.
24. Unsupported embedded content.
25. Recovery package for another document.

Coverage as of 2026-11-30: `reconciliation::tests` and `src-tauri/tests/ai_assisted_end_to_end.rs` cover cases 1 to 10, 17, 20 to 22 and 25 by name; `reconciliation::dev27_named_cases` and `src-tauri/tests/reconciliation_cases.rs` cover 11 to 16, 18 and 19 (D-108; 15 and 16 are refused by the D-66 gate). Cases 23 and 24 are covered only through the general adapter tests.

Current behaviour (D-128): with PPTX and XLSX rated, cases 15 and 16 are exact matches when a tag moves to another spreadsheet cell or slide (`src-tauri/tests/reconciliation_cases.rs`); a returned PDF is still refused before it is opened.

## 63.4. Restoration Tests

Test:
- Exact placeholder restoration.
- Repeated placeholder restoration.
- Different entities with identical original text.
- Preservation of non-sensitive AI modifications.
- Preservation of document structure.
- Missing placeholder behaviour.
- Unknown placeholder behaviour.
- Altered placeholder behaviour.
- User-confirmed conflict resolution.
- User-rejected conflict resolution.
- Unresolved conflict behaviour.
- Restoration cancellation.
- Failed output write.
- Output reopening.
- Output verification.
- Source document unchanged.
- Returned document unchanged.

## 63.5. Format-Specific Tests

Every supported format must include labelled reversible redaction, import, reconciliation, rehydration, and verification tests before the feature can be declared supported for that format.

Include regression fixtures for:
- Simple text.
- Repeated entities.
- Multiple entities.
- Unicode.
- Formatting changes.
- Reordered paragraphs.
- Deleted sections.
- Added sections.
- Tables.
- Headers and footers.
- Hidden content.
- Metadata.
- Large documents.
- Malformed documents.
- Unsupported embedded content.

Test and release gating follows the 37.5 rating: only a format whose rating allows it is released for rehydration.


## 63.6. Rehydration policy tests

Test: an exact tag is reconstructed only after the approvals of 46.6; an altered tag is reconstructed only after the user confirms its single reported candidate, and an ambiguous tag never (D-68); a repeated valid tag within the recorded count is not an error and an extra occurrence is reported; category and high-risk approvals are enforced in the backend; the plaintext mapping never crosses the IPC boundary; a tag copied from another job is not accepted without the correct authenticated container; and the strict restoration path is byte-for-byte unchanged by the new operation.

# 64. Compatibility

| Existing behaviour | After this change |
|---|---|
| A job with no mode set | Runs `fixed`, unchanged |
| A rule with no `label` field | Deserialises with `label: None`, unchanged |
| A settings file with no `default_label_prefix` | Behaves as `RDT`; so the written tag changes unless the file sets a prefix |
| A version 1 recovery container | Restores as before |
| A PDF request that names no replacement mode | Continues to use `blank`; the application always names one (38.1.2) |
| A reversible PDF job with `blank`, `fixed` or `labelled` | Restoration allowed  |
| Verification that recognised tags by the `[RDT-` prefix | Recognises tags by recorded position (section 38.1.1.2) |
| A job with the default fixed tag | Writes `[RDT]` |
| A version 1 or version 2 recovery container | Restores exactly as before; cannot be rehydrated (43.2) |
| A reversible job | Writes a version 3 container; a build that knows only version 2 refuses it (43.2) |
| A format 3 container written before `original_parts` existed | Restores text exactly; images and properties stay as redaction left them (43.4) |
| A format 3 container with a 128-bit job nonce | Reads and rehydrates unchanged (44.3, D-101) |

Apart from the changed defaults of D-K (the fixed tag `[RDT]` and the prefix `RDT` for a settings file that does not name them), no existing job, rule file, settings file or recovery container changes meaning.

# 65. Temporary Files

Temporary processing files must:

- Use an application-controlled temporary directory.
- Use unpredictable filenames.
- Not overwrite unrelated files.
- Be deleted after successful completion.
- Be cleaned after recoverable failures where practical.

Sensitive temporary files must not persist longer than necessary.

Currently, `storage::SecureTempFile` (built on `tempfile`, removed on drop, D-12) exists and is tested, and the recovery container and the format 4 migration are written to a temporary file and renamed. Current behaviour (D-96): the output is staged in an application-controlled temporary directory (`storage::SecureTempDir`) and moved into place.

# 66. Logging

Logs may contain:
```Text
Timestamp
Log level
Operation
Job ID
Document type
Processing duration
Error code
```
Logs must not contain:
```Text
Document text
Matched original text
Passwords
Encryption keys
Recovery plaintext
Sensitive OCR text
```
Example acceptable log:
```Text
2026-09-19T12:33:21Z INFO job=7fa2 pdf redaction completed matches=14
```
Unacceptable:
```Text
INFO Redacted TFN 123456789
```

Currently, `env_logger` is initialised at level `warn` (`lib.rs`) and no production code path writes a log record, so there is no log file and no log directory (55). The prohibition above is met by the absence of logging, not checked by a test. Structured operational logging is deferred (DEF-9); when it is added, a test must assert that no matched value reaches a log.

# 67. Error Model

Backend errors shall use structured error types.

Example:
```Rust
pub enum RedactifyError {
    UnsupportedFileType,
    UnsupportedReplacementMode,
    MissingFileType,
    InvalidDocument,
    CorruptedDocument,
    InvalidRule,
    InvalidSettings,
    RegexError,
    EncryptionError,
    PasswordRequired,
    AuthenticationFailed,
    InvalidRecoveryFile,
    RecoveryHashMismatch,
    RecoveryModeMismatch,
    RecoveryFormatMismatch,
    InvalidRestorationRequest,
    RehydrationFormatNotSupported,
    IoError,
    OcrError,
    VerificationFailed,
    Cancelled,
    ResourceLimitExceeded,
    PathNotPermitted,
    CommandNotPermitted,
}
```

This is the shipped enum (`src-tauri/src/error.rs`, 24 variants). Each variant has a stable code, its name in upper snake case (for example `RECOVERY_MODE_MISMATCH`), and a safe user message; an OS `io::Error` message is discarded because it can contain a path (D-15). Four variants were added for rehydration:

| Variant | Code | Raised when |
|---|---|---|
| `RecoveryModeMismatch` | `RECOVERY_MODE_MISMATCH` | A standard container is used where a rehydration-capable one is required (44.2) |
| `RecoveryFormatMismatch` | `RECOVERY_FORMAT_MISMATCH` | The returned document's format differs from the container's recorded format (45.2) |
| `InvalidRestorationRequest` | `INVALID_RESTORATION_REQUEST` | A decision names an unknown placeholder, repeats one, invents a candidate or confirms an ambiguous association (46.4) |
| `RehydrationFormatNotSupported` | `REHYDRATION_FORMAT_NOT_SUPPORTED` | Rehydration is requested for a format not rated in 37.5 |
Five of those variants are raised by the shipped code but were absent from
version 1.1 of this document: `MissingFileType` (section 61.3),
`PasswordRequired`, `ResourceLimitExceeded`, `PathNotPermitted` and
`CommandNotPermitted`. Their stable codes are `MISSING_FILE_TYPE`,
`PASSWORD_REQUIRED`, `RESOURCE_LIMIT_EXCEEDED`, `PATH_NOT_PERMITTED` and
`COMMAND_NOT_PERMITTED`. `PasswordRequired` is distinct from `EncryptionError`
because the two need different responses: the first is an input the user can
supply, the second is a fault with no user action, and reporting the first as
the second produced an unhelpful "Encryption failed." with nothing to act on.

The frontend should receive:
```JSON
{
  "code": "RECOVERY_HASH_MISMATCH",
  "message": "The recovery file does not match the selected document."
}
```
Internal stack traces must not be shown to normal users.

# 68. Error Handling

Add the following error categories.

| Error ID | Error                                 | Required behaviour                              |
| -------- | ------------------------------------- | ----------------------------------------------- |
| REC-001  | Invalid recovery container            | Reject recovery file.                           |
| REC-002  | Unsupported recovery version          | Reject safely and report version.               |
| REC-003  | Recovery authentication failure       | Stop processing.                                |
| REC-004  | Recovery/document association failure | Warn or block restoration.                      |
| PH-001   | Placeholder collision                 | Generate alternative or request review.         |
| PH-002   | Invalid placeholder format            | Reject identifier.                              |
| PH-003   | Duplicate entity identifier           | Reject invalid mapping.                         |
| PH-004   | Invalid placeholder mapping           | Stop restoration.                               |
| RCN-001  | Missing placeholder                   | Report and leave unresolved.                    |
| RCN-002  | Unknown placeholder                   | Report and do not restore.                      |
| RCN-003  | Altered placeholder                   | Require review.                                 |
| RCN-004  | Ambiguous candidate                   | Require review.                                 |
| RCN-005  | Unsupported location                  | Block or partially restore according to policy. |
| RST-001  | Invalid restoration decision          | Reject decision.                                |
| RST-002  | Restoration conflict                  | Stop affected replacement.                      |
| RST-003  | Output verification failure           | Do not report full success.                     |

Error messages must be actionable and must not reveal original sensitive values.

The identifiers above are categories of required behaviour. The application reports them through its error codes and statuses: REC-001 and REC-002 through `INVALID_RECOVERY_FILE`; REC-003 through `AUTHENTICATION_FAILED`; REC-004 through `RECOVERY_FORMAT_MISMATCH`, `RECOVERY_MODE_MISMATCH`, `RECOVERY_HASH_MISMATCH` and the `Blocked` reconciliation status (45.10); PH-001 by skipping tag numbers the source already uses, with a warning that gives a count (D-99); PH-002 to PH-004 through `INVALID_RECOVERY_FILE` on payload validation and `INVALID_SETTINGS` on configuration; RCN-001 to RCN-005 through `PlaceholderStatus` values in the reconciliation report (45.8); RST-001 and RST-002 through `INVALID_RESTORATION_REQUEST`; and RST-003 through `VERIFICATION_FAILED` or a non-`Complete` restoration status. Current behaviour (D-124): they are also emitted as diagnostic identifiers. An error payload carries `diagnostic` (REC-001, which also covers REC-002 and PH-002 to PH-004; REC-003; REC-004; RST-001; RST-003), each reconciliation result carries RCN-001 to RCN-005 by status, a `Blocked` report carries REC-004, and a restoration whose written output did not verify carries RST-003. PH-001 and RST-002 have no separate identifier.

# 69. Output Verification

Verification must be treated as a separate processing stage.

Example:
```Text
Redaction
    ↓
Save
    ↓
Re-open Output
    ↓
Extract Content Again
    ↓
Execute Original Rules
    ↓
Inspect Metadata
    ↓
Scan Raw Object Content
    ↓
Generate Verification Report
```
A document must not be marked:
```Text
Verified
```
unless verification succeeds.

Verification re-runs the original rules over three inputs:

1. The extracted content.
2. Every metadata field.
3. For container formats, the decoded bytes of every object, stream or archive
   member in the file.

A match in any of the three fails verification. Written tags are excluded by
recorded position (section 38.1.1.2).

**What is counted (owner decision D-77).** In input 3, text that the file format
itself requires and that a reader never sees is not document content and is
not counted: for OOXML packages, part names, content types, relationship types
and targets, and theme and style names (`formats/mod.rs`). Readable text,
comments, headers and footers, notes and real document properties are still
counted. Before D-77, such names produced a false `FAILED` (for example
`remaining = 11` on a DOCX with no readable match).

# 70. Verification Report

Example:
```Rust
pub struct VerificationReport {
    pub passed: bool,
    pub checked_rules: usize,
    pub remaining_matches: usize,
    pub metadata_checked: bool,
    pub raw_content_checked: bool,
    pub warnings: Vec<VerificationWarning>,
}
```
`VerificationWarning` carries a code and a count. Defined codes include:

| Code | Meaning |
|---|---|
| `UNSUPPORTED_OBJECT` | An embedded object the format adapter cannot inspect |
| `LAYOUT_ADJUSTED` | A PDF line whose geometry, spacing or font size differs from the original (section 29.1). One warning per line. |
| `FONT_SUBSTITUTED` | A PDF font replaced by a metric-compatible substitute (section 29.1). One warning per substitution. |

Possible result:
```Text
Verification Status: PASSED

Rules checked: 11
Matches remaining: 0
Metadata checked: Yes
Raw content checked: Yes
Layout adjusted lines: 40
Fonts substituted: 3
Embedded objects: 1 unsupported object
```
Unsupported content should prevent an unqualified claim of complete sanitisation.

## 70.1. The report as implemented

The shipped report is the structure above plus:

| Field | Meaning |
|---|---|
| `ocr_checked` | Whether every picture in the output was read. `false` with no unscannable content is not a failure |
| `output_reopened` | Whether the saved output was reopened and re-extracted |
| `annotations_checked` | Whether comments and annotations were inspected |
| `output_sha256` | SHA-256 of the saved output, when it could be read |
| `warnings[].code`, `.count`, `.message` | A coded warning. The codes emitted today are `UNSUPPORTED_OBJECT`, `LAYOUT_ADJUSTED`, `FONT_SUBSTITUTED`, `NOTICE` (information about a job; no verification step was skipped, so it does not by itself fail the verdict) and `GENERAL` (a verification step that could not run, or an expected placeholder missing from the saved output, 71.1; the verdict is "failed"). The rehydration-rating notice, the existing tag-shaped text notice (40.5) and the extension mismatch warning (61) are reported as `NOTICE` |

Each decoded container object that is scanned is scanned in full (D-133). These
bounds apply:

- At most 512 container objects are scanned (`MAX_RAW_OBJECTS`). A document with
  more is reported as not fully inspected (`UNSUPPORTED_OBJECT`) rather than as
  clean.
- An archive member or a decompressed PDF stream larger than 256 MiB
  (`MAX_MEMBER_BYTES`), or an image file larger than that, is not truncated: the
  contents cannot be enumerated, so verification fails. An archive with more than
  8 192 members (`MAX_ARCHIVE_MEMBERS`) also fails.
- PDF streams are read with no filter, ASCIIHex, ASCII85, Flate or LZW, in chains
  of up to 8 filters, with PNG predictors; the 256 MiB bound applies while
  decoding (D-134). A damaged stream, or one using any other filter or predictor,
  is searched as far as it was read, is counted in an `UNSUPPORTED_OBJECT`
  warning, and the output does not pass. Image streams are not part of the raw
  scan; the OCR checks cover them.

`passed` is not a verdict on its own. The backend clears it for any document with
an uninspected part, so the interface derives "verified", "verified with
warnings" and "failed" from the counts and codes, never from `passed` alone.

The application's own `passed` is not independent evidence. Release checks
re-read outputs with readers the application does not use (`pikepdf`,
`pdfplumber`, `pypdf`, `zipfile` with `lxml`; `tools/verify_ai_assisted.py`,
D-48), after stripping written tags, as `AGENTS.md` requires.

# 71. Verification Requirements

## 71.1. Sanitised Document Verification

After a reversible labelled redaction, verification must confirm:

- Expected placeholders are present.
- Selected sensitive values are absent from supported inspected content.
- Hidden content has been handled according to adapter capabilities.
- Metadata sanitisation has been performed where required.
- The output can be reopened.
- Unsupported content is reported.

## 71.2. Reconciliation Verification

Before restoration, verification must confirm:

- The recovery container is valid.
- The recovery authentication succeeds.
- The mapping schema is supported.
- The returned document is supported.
- Placeholder identifiers are correctly classified.
- Required conflict decisions are resolved.
- Unsupported locations are identified.

## 71.3. Restored Document Verification

After restoration, verification must confirm:

- Approved placeholders have been replaced.
- Unknown placeholders have not been incorrectly restored.
- Unresolved placeholders remain unchanged.
- Restored output is structurally valid.
- Non-sensitive AI modifications remain where supported.
- Output can be reopened.
- The original and imported documents remain unchanged.
- Verification limitations are reported.

Verification must not rely solely on the successful completion of replacement operations.

The saved output must be reopened and independently inspected where practical.

# 72. Deferrals and history

## 72.1. Deferred (planned for a later release)

This is the register of work that is not part of release 1. A deferral (DEF-n) is planned for a later release: nothing listed here may be presented as supported, and an item starts only after an owner decision that brings it into a release. Closing an item means changing the code, adding a test that fails without the change, stating the behaviour as a requirement in the body, and removing the row. A gap found later between this document and the shipped code is a defect: it is recorded in `docs/IMPLEMENTATION_DECISIONS.md` and either fixed or brought to the owner. Identifiers are not reused, so the numbering has gaps.

| Id | Section | Remaining item | Record |
|---|---|---|---|
| DEF-1 | 15, 59.5 | Schedule-context dates; Excel (XLSX) project-register import | D-118 built the category, the preset and register import as a reference list |
| DEF-2 | 3.3.1, 3.4 | `detection/` module; label-context and proximity rules; named validators | D-119 built the candidate keyword window |
| DEF-4 | 10.1 | `analyse_evidence` (research item) | D-D = A; D-115 built the rest of the evidence model |
| DEF-5 | 13.0.2 | Rule-level `context` rules; matching by a rule's `reference_list` name | D-120 validates the fields; `context` is refused until built |
| DEF-6 | 59.3, 59.4 | Person-name detection beyond the optional name-sequence rule; amount counter-example rule; attributed quotations | D-121 built address candidates and optional name sequences |
| DEF-7 | 34 | OCR preprocessing (rotation, scaling, contrast, noise) | D-122: deskew and upscaling measured, no gain, not shipped |
| DEF-9 | 54.5, 66 | Structured operational logging with a no-value-in-logs test | D-125 (nothing is logged) |
| DEF-11 | 48.5.2, 48.5.4, 48.5.6 | `audit/1` and `marker/1` schemas, static manifest for formats 1–3, independent cryptographic review; enabling the format 4 writer | D-O, RFV-07 |
| DEF-13 | 40.4 | Splitting a shared tag into two entities | D-126 built keeping single occurrences |
| DEF-15 | 36, 37.5, 43.4 | Rehydration of images; original-pixel restore for PDF scans and standalone images. (PDF text rehydration is done: D-138) | D-E = A, widened by D-116, D-128 and D-138 |
| DEF-16 | 59.2.3 | Local model for contextual classification. Research note and experiment: `docs/research/DEF16_local_model_spike.md` (D-117, D-131: feasible in `rten`; not built). Settings lists it as a planned, disabled feature (6.6); brief: `docs/research/DEF16_lightweight_llm_brief.md` | D-D = A, D-117, D-131 |
| DEF-17 | 59.6 | Signed rule packs (Settings lists it as a planned, disabled feature, 6.6) | D-C = A; unsigned-pack warning (D-115) and SHA-256 pins (D-129) are built |
| DEF-18 | 43.3 | Per-entry tag position in the redacted document (removes the literal-tag limitation) | D-130 |
| DEF-19 | 48.5.6 | Audit checkpoint, proposed design (not yet decided): a hash-chained, HMAC-protected `audit/1` log inside the format 4 payload (one record per rehydration or migration: time, operation, counts, job nonce, previous-record hash; no values or tags), and the latest chain hash plus recovery id kept outside the container in the user's local application data, protected by the OS (DPAPI, Keychain, Secret Service), to detect a container rolled back to an older copy. Recovery: a missing checkpoint warns and re-anchors only on an explicit user action; a mismatched one refuses rehydration but still allows strict restore. Offline only | D-114; a later release; gates RFV-07 |

## 72.2. History

Implemented but absent from version 1.1, and now specified: semantic label derivation (13.1), `FormatOptions` (27.1), the service layer (3.2), the verification report (70.1), the Python engine (73), output destinations (61.3), the additional error variants (67).

Withdrawn in 1.2: `ReplacementMode::ByType` (a `[REGEX]`-style tag; not part of 38.1 and unreachable from the interface) and the unused `ProcessingJob`, `JobState` and `progress` types (21).

Documentation defects corrected in 1.2 (1.4 section numbers): the never-built 1.1 tree (5); the restriction of PDF restoration to `Blank` (43.3); five omitted error variants (67); fifteen listed extensions where the code accepts twenty (24); the XLSX formula warning's scope (31); the two OCR switches, now one (56, 27.1); third-party fixtures `test.pdf` and `test.docx` in the repository root, both now gitignored; the absence-of-logging basis of 66.

Corrected on approval (2026-11-29): the former known-deviation rows that said one-tag-per-value (38.1.1.1), rehydration availability (38.3), rehydration (44.2), format 3 (43.2) and format 4 (48.5) were unimplemented. All are implemented, and the gaps then recorded against them have since been closed. Per-word OCR confidence in Rust (35) is implemented through the vendored `ocrs` patch (D-41). Restoration re-opens its output and refuses success if a recorded tag remains (52 step 10).

Closed on 2026-11-30 (D-132). The 28 approved deviations of the 2026-11-29 approval (DEV-1 to DEV-28) are all closed, and the behaviour that closed them is part of the requirements in the body of this document. The deferred items DEF-3 (reference lists), DEF-8 (job registry and progress), DEF-10 (diagnostic identifiers), DEF-12 (UI end-to-end tests) and DEF-14 (in-document marker) are built. What each item was and how it was closed is recorded in `docs/IMPLEMENTATION_DECISIONS.md` (D-85 to D-131). Earlier text that cites section 72.3 for history refers to this subsection, and text that cites 72.2 for deferrals refers to 72.1.

Corrected on 2026-12-19: `tools/verify_quality_gates.py` had no entry point from the initial commit, so the gate's quality-gate checks reported PASS without checking anything (D-156); `tools/verify_ai_assisted.py` looked for a `.redactify` recovery file where the app writes `.rcpt` (D-157). Added: Clippy, Rustfmt, ESLint and Prettier to the local gate and to CI (D-153, D-160); dependency audits to the release workflow (D-161). Removed: the `qg-lang-py` check, which repeated `quality-gates` without the Rust files (D-155). Retired: `tools/verify_release.py` and `scripts/verify-release.ps1`, whose frontend build and offline check moved into the full local gate (D-162).

Corrected on 2026-12-20 (D-164, amending D-152): reconciliation offers a relabelled tag with the same prefix and number as its expected tag's single candidate, ahead of edit-distance candidates (45.6). Found when `test-1-AI-edited.docx` restored 0 of 26 values.

Corrected on 2026-12-20: the registered-command count in section 8 said 45; the table lists, and `lib.rs` registers, 48. Section 6.5 cited `docs/gui_evaluation.md`, which was never committed; it now cites the local report `docs/Reports/02122026_GUI_EVALUATION.md`.

# 73. The Python engine

The repository ships a second, independent engine: the `redactify/` Python
package, its CLI (`python -m redactify`, subcommands `detect`, `redact`,
`recover`, `analyse` and `presets`) and its pytest suite under `tests/`. It is a
**reference and test engine and is not shipped** in any build (owner decision
D-3); the GUI does not need it. It runs in the same verification gate as the
Rust application, so a green gate covers both.

Its roles are fixed:

- It is **authoritative for preset patterns** (D-64, WP1 Q-I). Current behaviour (D-107): the Rust presets are at parity with the Python table.
- Rust is the reference for labelled numbering, the value key and the recovery container formats (D-L = A). Python checks them independently (`tools/verify_ai_assisted.py`, the value-key cross-check) but does not implement labelled numbering.

Its replacement modes are its own and are **not** the modes of section 38.1:

| Mode | Output |
|---|---|
| `char` (the default) | one `█` per matched character — length-preserving |
| `fixed` | `[RDT]` |
| `type` | a tag derived from the match type, e.g. `[REGEX]` |
| `category` | a tag derived from the rule category, e.g. `[PII]` |
| `tag` | an alias of `fixed` |

It has no `blank` mode and no labelled numbering; those are Rust-side features.

The two engines are separate implementations that share a rule model and a job
shape, not code. Where a requirement in this document names behaviour of "the
application", it means the Rust engine unless the section says otherwise; the
Python engine's own behaviour is specified by its suite and its CLI, and the
sections that describe container-internal work (29, 29.1, 30, 38, 43, 47 to 53, 69) are
about the Rust engine.

# 74. Acceptance Criteria — Technical Implementation

The implementation is considered complete only when:

- Existing redaction modes continue to work.
- The two redaction modes are the only modes, and a reversible labelled job produces a rehydration-capable container, and format 4 is released only after independent cryptographic review.
- Placeholder generation is implemented in Rust.
- Placeholder collision detection is implemented.
- Entity and occurrence models are implemented.
- Placeholder mappings are encrypted.
- Recovery format versioning is implemented.
- Existing recovery compatibility is tested.
- AI-modified documents can be imported.
- Reconciliation is implemented independently of restoration.
- Exact placeholder matching works.
- Missing placeholder detection works.
- Unknown placeholder detection works.
- Altered placeholder detection works.
- Duplicate occurrence analysis works.
- Ambiguous cases require user review.
- User conflict decisions are validated in Rust.
- AI-assisted restoration preserves supported AI modifications.
- Restored output is independently verified.
- Unsupported content is reported.
- Source and returned documents remain unchanged.
- Sensitive values are absent from logs and frontend persistent storage.
- No automatic external AI communication is implemented.
- Unit tests pass.
- Integration tests pass.
- Security tests pass.
- End-to-end tests pass.
- Release build passes offline/network-isolation checks.


- Detection presets are implemented as local, reviewable candidates, with Python first and Rust at parity.
- Every statement of support for a format follows the 37.5 rating.
- Strict restoration and irreversible redaction are regression-tested unchanged.
- Formats 1 to 3 remain readable; migrations to format 4 are by copy and never in place; the format 4 writer is enabled only after the independent cryptographic review (48.5).
# 75. Implementation Priorities

This is project process, not a technical requirement of the software. It is in Appendix A; the section number is kept so that references still resolve.

# 76. Technical Constraints

The following constraints are mandatory.

1. Do not move cryptographic operations into React.
2. Do not expose decrypted placeholder mappings to the frontend.
3. Do not store original sensitive values in plaintext.
4. Do not automatically upload documents to external AI tools.
5. Do not assume an AI-modified document will retain the original document hash.
6. Do not use the strict restoration hash check as the sole validation mechanism for AI-assisted restoration.
7. Do not automatically restore altered or ambiguous placeholders.
8. Do not treat unknown placeholders as valid mappings.
9. Do not assume identical original text always represents the same entity.
10. Do not use raw character offsets as a universal restoration strategy.
11. Do not overwrite the original or imported document by default.
12. Do not report full restoration when unresolved required placeholders remain.
13. Do not claim complete format support when relevant content structures are not inspected.
14. Do not silently ignore unsupported document content.
15. Do not allow malformed recovery data to trigger unbounded resource allocation.
16. Do not allow user-supplied placeholder formats to bypass collision detection.
17. Do not trust frontend-supplied restoration decisions without backend validation.
18. Do not sacrifice document integrity or security to preserve formatting.


19. Do not introduce a second placeholder or tag syntax without an owner decision.
20. Do not add AI-assisted fields to a version 2 recovery payload.
21. Do not run a local model through a server process (for example vLLM, SGLang or Ollama), an HTTP endpoint or a vendor cloud mode.
22. Do not persist a reference list in plaintext.
23. Do not reconstruct a tag that is not an exact match, except an Altered tag whose single reported candidate the user has explicitly confirmed (D-68).
24. Do not log, cache or write a rendered page image (80.3, D-143).

# 77. Definition of Done

The rehydration workflow is ready for release only when:

- PRD requirements are traceable to implementation requirements.
- Recovery format documentation is updated.
- Architecture documentation is updated.
- Threat model is updated.
- Format support documentation is updated.
- Testing documentation is updated.
- Placeholder mapping is encrypted and authenticated.
- Reconciliation is deterministic for exact matches.
- Ambiguous matches require user intervention.
- Restoration preserves supported non-sensitive modifications.
- All output is independently verified.
- Security tests pass.
- Format-specific regression tests pass.
- Offline operation is verified.
- No unsupported feature is represented as fully supported.
- Release documentation identifies known limitations.

# 78. Coding Agent Implementation Directive

This is project process, not a technical requirement of the software. It is in Appendix B; the section number is kept so that references still resolve.

# 79. Owner decisions

This table is the authoritative register for the letters D-A to D-Q. Every row is decided. Rows of `docs/IMPLEMENTATION_DECISIONS.md` are cited as D-n (numeric).

| ID | Question | Decision | Date and record | Code status |
|---|---|---|---|---|
| D-A | Token identity across rules | B: one tag per distinct value key within a job, through format 3 | 2026-11-21, D-64, D-67, D-71 | Implemented (D-94) |
| D-B | Reference-list storage | A: memory only, one job | 2026-11-21, D-64 | Implemented in Rust and Python (D-115) |
| D-C | Rule-pack signing | A: defer; import unsigned with schema and regex limits | 2026-11-21, D-64 | Limits D-98; signing DEF-17 |
| D-D | Local model | A: research spike only | 2026-11-21, D-64; confirmed 2026-11-30, D-117; experiment D-131 | Research note and experiment done; nothing in code (DEF-16) |
| D-E | First rehydration formats | A: DOCX, TXT, Markdown; widened to CSV, JSON, HTML, then PPTX, XLSX | D-66; 2026-11-30, D-116, D-128 | Implemented; gate before opening D-103 |
| D-F | Provenance mechanism | Random 256-bit job nonce shown for manual comparison, tag-set association (Blocked) and adapter provenance; plus an in-document marker (a property in DOCX, PPTX and XLSX; a footer in TXT, Markdown and HTML) | 2026-11-29, D-80 (with D-57, D-61, D-66); amended 2026-11-30, D-115 | 256-bit nonce D-101; marker D-115 |
| D-G | Credit-card rule ownership | A: keep in both PII and Financial | 2026-11-21, D-64, D-67; confirmed 2026-11-29 | Implemented |
| D-H | Second placeholder syntax | A: none; one syntax `[<PREFIX>-<LABEL>-<NNNN>]` | 2026-11-29, D-79 | Knobs locked D-100 |
| D-I | Default replacement mode for a reversible job | B: keep `fixed`, with the not-rehydration-capable notice; replaced by `labelled` | 2026-11-29, D-79; 2026-12-21, D-166 | Implemented; notice D-104 |
| D-J | Value key and label precedence | A: NFC, trim, whitespace collapse, edge punctuation, fold only when every matching rule is case-insensitive; label of highest priority then smallest rule id | 2026-11-29, D-81 | Implemented (D-94) |
| D-K | Default tag prefix | A: `RDT`, a changed default for settings without the field | 2026-11-21, D-64, D-67; confirmed 2026-11-29 | Implemented; UI D-105 |
| D-L | Reference engine for numbering and containers | A: Rust, with independent Python verification | 2026-11-29, D-79 | Implemented |
| D-M | Scope of the `Legal` category | A: defined (59.2.2), labels CASE-NO, COURT, CITATION, DOCKET, PRIVILEGE, WORK-PRODUCT; rehydration-eligible, PRIVILEGE and WORK-PRODUCT high-risk | 2026-11-29, D-82 | Implemented D-102 |
| D-N | Recovery format naming scheme | As in 48.5 | Decided | Implemented for format 4 |
| D-O | Timing of the hardened format | Format 4 in release 1, gated by independent review | Decided, D-69 | Built behind `recovery-v4` (DEF-11) |
| D-P | Suite ids | `RCS-0` formats 1–3, `RCS-1` format 4 | Decided | Implemented |
| D-Q | Format 3 in the field | Format 3 frozen (RFV-03), amended to include `original_parts` | Decided; amended 2026-11-29, D-83 | Implemented |

Decisions D-118 to D-130 (2026-11-30, `docs/IMPLEMENTATION_DECISIONS.md`) resolve deferrals DEF-1, DEF-2, DEF-5 to DEF-10, DEF-13, DEF-15, DEF-17 and DEF-18 as recorded in 72.1 and 72.2; D-127 records a pre-existing OOXML entity defect. D-128 widens D-E; the others amend no lettered decision above. D-131 records the DEF-16 experiment.

**WP1 question letters.** `docs/Reports/21112026_WP1_OWNER_QUESTIONS.md` and its answers in D-64 used the letters D-A to D-L for a different question list. Those letters are not this register's. They are cited as "D-64 WP1 Q-x":

| WP1 letter | WP1 question | Answer | Corresponds to |
|---|---|---|---|
| Q-A to Q-D | As D-A to D-D above | As above | D-A to D-D |
| Q-G | Credit-card rule | A, keep in both | D-G |
| Q-H | Labelled tag prefix | B, migrate to `RDT` | D-K |
| Q-I | Python–Rust preset parity | A, Python authoritative for preset patterns | 73, D-107 |
| Q-J | Preset schema versioning | A, additive optional fields, `schema_version` stays 1 | 13.0.2 |
| Q-K | High-risk taxonomy | C, user-marked only, never set by a preset | 13.0.2, 46.6 |
| Q-L | Jurisdiction data source | A, per-jurisdiction JSON preset packs | 59.3 |

**Later implementation decisions that this document absorbs:** D-60 (grouping policy, superseded by D-H and D-100), D-68 (confirmable altered tags, 45.6, 46.4), D-69 (format 3 for every reversible job, format 4 writer gated), D-70 and D-73 (format 4 cryptographic design, 48.5), D-71 (one value key in both paths), D-72 (KDF bounds and secret handling, 50, 53), D-74 and D-75 (original parts, 43.4), D-76 (partial-word warning, 58), D-77 (verification counting, 69), D-3 (Python not shipped, 73).

No agent takes a decision in this register. A change to the recovery format, the tag syntax or a protected file needs written owner approval.

# 80. Manual region redaction

Owner decision D-143. This section describes behaviour that shipped; the
decision record is `docs/IMPLEMENTATION_DECISIONS.md` and the command shapes are
in `docs/IPC_SPEC.md`.

## 80.1. Purpose and scope

A user may mark rectangular regions on a page of a PDF or on a standalone image.
The content under each region is removed from the output. This covers content no
rule can describe: a signature, a stamp, a photograph, handwriting. It supports
PDF and the standalone image formats (PNG, JPEG, TIFF, BMP, GIF) only, and only
in Irreversible Sanitisation.

## 80.2. Region data

A region is `{ page, x, y, width, height }`.

- `page` is an integer of at least 1. A standalone image has one page, page 1.
- `x`, `y`, `width` and `height` are fractions of the page's width and height as
  displayed, origin at the top left, `y` growing downward. Fractions make a region
  independent of screen DPI and zoom. A rotated PDF page is handled in displayed
  orientation.
- All four are finite. `x >= 0`, `y >= 0`, `width > 0`, `height > 0`,
  `x + width <= 1` and `y + height <= 1`, each with a tolerance of `1e-6`.
- `page` shall not exceed the document's page count.
- At most 500 regions are held for a document.

A region that breaks any rule is refused with `InvalidRule` carrying a sentence
naming the rule broken. No part of the set is stored.

## 80.3. Page preview

`render_page_preview(document_id, page, max_width_px)` returns the page as a PNG
so the user can draw on it. `max_width_px` is clamped to 200 through 2000. The
result carries `page`, `page_count`, `width_px`, `height_px` and `png_base64`. A
PDF page is rendered with the bundled PDFium; if the library is missing the
command fails the way rehydration does. An image is decoded and scaled.

The image holds original content, so it is returned only on an explicit command,
held by the frontend only as stated in 7, and never logged, cached or written by
the backend (76.24). The print preview (54.6, D-150) shows these pages for Original,
and `render_redacted_page(page, max_width_px)` draws the held redacted result the
same way.

## 80.4. Session state and commands

- `set_manual_regions(document_id, regions)` replaces the set for that document
  after validating every region against 80.2 and returns the count held. It
  refuses a document that is not a PDF or an image with `UnsupportedFileType`.
- `clear_manual_regions(document_id)` empties the set.
- The set is held in session memory only and is never written to disk. Opening a
  document and closing a document clear it. Regions belong to the document id
  they were set for.

## 80.5. Applying regions

`apply_redactions` applies the regions set for its `document_id`.

1. A job with regions and a reversible mode is refused with
   `UnsupportedReplacementMode`, before any output or recovery file is written.
2. A job with regions on a format other than PDF or a standalone image is refused
   with `UnsupportedFileType`, before anything is written.
3. The "at least one enabled rule" check in `apply_redactions` is satisfied by at
   least one region. A job with regions and no rules runs.
4. Rules and regions are applied together; a match and a region may overlap.
5. PDF: every text-showing operation whose glyph box intersects a region is
   removed from the page content as `blank` mode does; the pixels of every raster
   image inside a region are painted black and the image re-encoded; an opaque
   black rectangle is then drawn over the region. After the output is written,
   every page that has a region is replaced by a picture of itself, drawn by
   PDFium at 200 dpi, and the page's text, annotations and old content are
   removed, so vector drawings, inline images and images inside forms under a
   region do not survive (D-181). Text on such a page can no longer be selected
   or searched. Without PDFium the job fails.
6. Standalone image: every pixel inside a region is painted black and the image
   re-encoded in its own format with embedded metadata dropped, as an image job
   does.

Matching of text to a region uses PDFium's exact character boxes; when they cannot
be aligned to the content stream, estimated boxes with padding are used. Text
touching a region's edge may therefore be removed. A removed character becomes
spaces sized from the font's `/Widths`, so the rest of the line stays in place. A
standard font with no `/Widths` uses a 250/1000 space, so following text can shift
a little. Text shown through hexadecimal strings, composite (CID) fonts or form
XObjects is removed the same way (29). Text whose font does not say which
characters it draws may stay; 80.6 reports it as a failure.

## 80.6. Verification

After writing, the output is read again (69).

- PDF: no text whose glyph box intersects a region remains on the page, and every
  raster pixel inside a region is black. A failure is `VerificationFailed`.
- Image: every pixel inside a region is black.
- The report carries a `NOTICE` for every PDF page that has a region, naming the
  page and saying that the page was replaced by a picture of itself, so its text
  can no longer be selected or searched (D-181). The notice never repeats content.
- A region is placed in the page as displayed: the crop box (direct, by
  reference or with reversed corners) clipped to the media box. Removal and this
  check use the same box (F7, F44).
- **Verify Redaction** on an output the session wrote with regions runs this
  check again, so re-verifying cannot drop it (F34).
- Verification cannot find sensitive content outside the regions and outside the
  rules, as for every job.

## 80.7. Out of scope

Reversible regions, regions in DOCX, PPTX or XLSX, undo
history kept on disk, saving a region set between sessions, and drawing by
keyboard.

# Appendices: project process

## Appendix A. Implementation Priorities (formerly section 75)

The phase plan of 1.3 is complete except for the deferrals in 72.1. Status on 2026-11-30:

| Phase | Scope | Status |
|---|---|---|
| 0 | Owner decisions and design | Done: every decision in section 79 is decided. The independent cryptographic review that gates the format 4 writer is not yet planned (DEF-11) |
| 1 | Data model and recovery (entity, occurrence, mapping, payload versions, compatibility tests) | Done (41, 43.2) |
| 2 | Placeholder generation (identifiers, entity grouping, occurrences, collisions, pipeline integration) | Done (D-94, D-99, D-100). Frontend placeholder configuration is withdrawn by D-H (40.2) |
| 3 | Sanitised document export (adapters, container, reopen, verify) | Done |
| 4 | Reconciliation (import, authenticate, extract, classify, report, review UI) | Done (D-109) |
| 5 | Rehydration (decisions, restore, separate output, reopen, verify, report) | Done for DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX, XLSX and PDF (D-116, D-128, D-138); approval policy done (D-85, D-89, D-95), cancellation status D-111 |
| 6 | Format coverage and hardening | Done for release 1 (D-92, D-93, D-96 to D-98, D-106, D-108); image rehydration DEF-15 |

Remaining work is the deferred list (72.1), which includes the items of 48.5.6 that gate RFV-07 (audit checkpoint and the independent cryptographic review). Deferred items are started only after an owner decision that brings them into a release.

## Appendix B. Coding Agent Implementation Directive (formerly section 78)

The existing Redactify architecture must be extended, not replaced.

The coding agent must:

1. Inspect the existing codebase before implementation.
2. Reuse existing recovery, crypto, format adapter, verification, and job infrastructure.
3. Identify which requirements are already implemented.
4. Identify which requirements need modification.
5. Identify which requirements need new implementation.
6. Avoid duplicating existing functionality.
7. Preserve existing standard reversible redaction behaviour.
8. Preserve existing irreversible redaction behaviour.
9. Implement AI-assisted restoration as a separate workflow.
10. Add tests before declaring a feature complete.
11. Update documentation and traceability.
12. Record unresolved design decisions rather than silently inventing security-sensitive behaviour.

The implementation must prioritise:

1. Correct restoration.
2. Document integrity.
3. Security.
4. Accurate reconciliation.
5. Verification.
6. Maintainability.
7. Format fidelity.
8. Performance.
9. User experience.

Do not sacrifice document integrity, security, or restoration correctness for convenience or speed.

## Baseline section migration map

The rows for 72.1 to 72.4 show the section 72 layout before 2026-11-30. Since D-132, deferrals are in 72.1 and history is in 72.2.

| TRD 1.2 section | TRD 1.3 section | TRD 1.4 section |
|---|---|---|
| 1 | 1 | 1 |
| 2 | 2 | 2 |
| 2.1 | 2.1 | 2.1 |
| 3 | 3 | 3 |
| 3.1 | 3.1 | 3.1 |
| 3.2 | 3.2 | 3.2 |
| 4 | 4 | 4 |
| 5 | 5 | 5 |
| 6 | 6 | 6 |
| 6.1 | 6.1 | 6.1 |
| 6.2 | 6.2 | 6.2 |
| 6.2.1 | 6.2.1 | 6.2.1 |
| 6.2.2 | 6.2.2 | 6.2.2 |
| 6.2.3 | 6.2.3 | 6.2.3 |
| 6.2.4 | 6.2.4 | 6.2.4 |
| 6.2.5 | 6.2.5 | 6.2.5 |
| 6.2.6 | 6.2.6 | 6.2.6 |
| 6.2.7 | 6.2.7 | 6.2.7 |
| 6.2.8 | 6.2.8 | 6.2.8 |
| 7 | 7 | 7 |
| 8 | 8 | 8 |
| 9 | 9 | 9 |
| 10 | 11 | 11 |
| 11 | 12 | 12 |
| 12 | 13 | 13 |
| 12.1 | 13.0.1 | 13.0.1 |
| 12.2 | 13.1 | 13.1 |
| 13 | 14 | 14 |
| 14 | 15 | 15 |
| 15 | 16 | 16 |
| 16 | 17 | 17 |
| 17 | 18 | 18 |
| 18 | 19 | 19 |
| 19 | 20 | 20 |
| 19.1 | 20.1 | 20.1 |
| 20 | 21 | 21 |
| 21 | 22 | 22 |
| 22 | 24 | 24 |
| 23 | 25 | 25 |
| 24 | 26 | 26 |
| 25 | 27 | 27 |
| 25.1 | 27.1 | 27.1 |
| 26 | 28 | 28 |
| 27 | 29 | 29 |
| 27.1 | 29.1 | 29.1 |
| 28 | 30 | 30 |
| 29 | 31 | 31 |
| 30 | 32 | 32 |
| 31 | 33 | 33 |
| 32 | 34 | 34 |
| 33 | 35 | 35 |
| 34 | 36 | 36 |
| 35 | 38 | 38 |
| 35.1 | 38.1 | 38.1 |
| 35.2 | 38.1.1 | 38.1.1 |
| 35.2.1 | 38.1.1.1 | 38.1.1.1 |
| 35.2.2 | 38.1.1.2 | 38.1.1.2 |
| 35.3 | 38.1.2 | 38.1.2 |
| 36 | 39 | 39 |
| 37 | 42 | 42 |
| 38 | 43 | 43 |
| 38.1 | 43.1 | 43.1 |
| 38.2 | 43.2 | 43.2 |
| 38.3 | 43.3 | 43.3 |
| 39 | 47 | 47 |
| 40 | 49 | 49 |
| 41 | 50 | 50 |
| 42 | 51 | 51 |
| 43 | 52 | 52 |
| 44 | 53 | 53 |
| 45 | 55 | 55 |
| 46 | 56 | 56 |
| 47 | 57 | 57 |
| 48 | 58 | 58 |
| 49 | 59 | 59 |
| 49.1 | 59.1 | 59.1 |
| 50 | 60 | 60 |
| 50.1 | 60.1 | 60.1 |
| 50.2 | 60.2 | 60.2 |
| 51 | 61 | 61 |
| 51.1 | 61.1 | 61.1 |
| 51.2 | 61.2 | 61.2 |
| 51.3 | 61.3 | 61.3 |
| 52 | 62 | 62 |
| 53 | 64 | 64 |
| 54 | 65 | 65 |
| 55 | 66 | 66 |
| 56 | 67 | 67 |
| 57 | 69 | 69 |
| 58 | 70 | 70 |
| 58.1 | 70.1 | 70.1 |
| 59 | 72 | 72 |
| 59.1 | 72.1 | 72.1 |
| 59.2 | 72.2 | 72.2 |
| 59.3 | 72.3 | 72.3 |
| 59.4 | 72.4 | 72.4 |
| 60 | 73 | 73 |