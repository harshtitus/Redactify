# Redactify: Concept of Operations

Status: proposal for owner review. This document describes what Redactify should do and why. It is not an implementation brief. Agent instructions live in the two work-package briefs (`WP1`, `WP2`).

Every requirement below carries a status tag:

| Tag | Meaning |
|---|---|
| **[EXISTS-V]** | Exists and was verified in the 19 Nov 2026 snapshot (source or test cited). |
| **[EXISTS-U]** | Described in the repository documents; not verified in source. |
| **[NEW]** | New requirement, not implemented. |
| **[PROPOSED]** | Design idea needing technical investigation before it becomes a requirement. |
| **[OWNER]** | Cannot be decided by an agent; listed in section 12. |

A development agent must re-verify every **[EXISTS-V]** item before relying on it.

---

## 1. Purpose

Redactify is a local, offline desktop tool that de-identifies documents before they leave the user's device, keeps the original values in an encrypted local recovery container, and can later restore them.

The differentiating workflow is: sanitise locally, process the sanitised document with an external AI service, then selectively and knowingly reinsert approved original values into the returned document. **[NEW]** for the last step; the rest is **[EXISTS-V]**.

Objectives: protect, de-identify with meaningful labels, enable external processing, reconstruct under control, and sanitise permanently when no recovery is wanted.

## 2. Actors and responsibilities

| Actor | Responsibility |
|---|---|
| Document owner | Chooses the document and decides what may be disclosed. Accountable for the final review. |
| Redactify | Detects candidates, replaces approved matches, verifies output independently, keeps recovery data locally. |
| External AI provider | Receives only the sanitised document. Outside Redactify's control. |
| Authorised reviewer | Approves reconstruction of selected original values. |
| IT/security administrator | Defines approved policies, presets and operating constraints. |

## 3. Architecture and boundaries

Redactify keeps its existing layered architecture **[EXISTS-U, verify]**: React/TypeScript presentation; thin Tauri command and IPC boundary; Rust application service and processing engine; format adapters; independent verification; encrypted local recovery subsystem. Python is the behavioural reference engine **[EXISTS-V, owner decision D-a]**: new behaviour is built and tested in Python first, then Rust matches it.

Rules that do not change:

- Offline operation. No HTTP server, no remote service, no network dependency, no automatic upload.
- The frontend does no cryptography, no recovery-mapping logic and no detection logic.
- The Tauri layer validates and delegates to the Rust service.
- The `.rcpt` container is never uploaded anywhere.

## 4. Primary lifecycle

1. Import a document (DOCX, PDF, XLSX, PPTX, TXT, images and the other supported formats).
2. Enable presets and custom rules; Redactify proposes candidate matches **[NEW for new presets]**.
3. The user reviews, approves or rejects matches.
4. Redactify writes the sanitised document and, for reversible mode, a `.rcpt` container.
5. Optional: the user gives the sanitised document to an external AI service (never the container).
6. The user imports the returned document and the container, and approves reconstruction **[NEW]**.
7. Redactify reinserts approved values, verifies the result independently and reports.

Four operations stay separate and separately labelled in the interface: **Redact**, **Restore original sanitised document** (exact), **Rehydrate AI-modified document** (new), **Irreversibly sanitise**.

## 5. Replacement modes and the token model

Modes **[EXISTS-V]**: fixed (`[REDACTED]`), labelled, blank. Blank replacement substitutes whitespace or a format-specific blank; it does not guarantee visual layout in proportional fonts, tables or PDFs.

**Real tag format [EXISTS-V]** (labelled-redaction spec): `[REDACTED-<LABEL>-<NNNN>]`, for example `[REDACTED-SSN-0001]`. The number identifies a distinct value **matched by the same rule**; it has four or more digits and is not capped. The label is a coarse category written once per rule, taken from the rule's label or derived locally (WordNet supersense, Lesk, part-of-speech vote, shape; `engine/semantic.rs`). A rule with no label falls back to the fixed tag. A tag is never re-scanned. **No other tag syntax may be introduced without an owner decision.**

Three concepts must stay distinct in every design:

| Concept | Meaning |
|---|---|
| Occurrence | One place where a sensitive value appears. |
| Distinct value | The underlying value (for example one person's name). |
| Token identity | The tag that represents that value in the sanitised document. |

Labelled tags disclose the category and recurrence of values. Users must be able to choose fixed replacement when even the category is confidential.

**Cross-rule token identity [OWNER, D-A].** Today the same person matched by two different rules receives two different numbers. Requiring one token across presets changes the labelled-redaction spec and probably the recovery format (version 2 is the only version accepted today **[EXISTS-V]**).

## 6. Preset detection

### 6.1 What exists today **[EXISTS-V]**

Three built-in, regex-based presets: `pii` (9 rules: email, SSN, AU mobile, AU landline, generic phone, AU TFN, AU ABN, AU postcode, credit card), `financial` (7 rules: credit card, Amex, BSB, IBAN, invoice, amount, account) and `credential` (9 rules: API keys, tokens, private keys, connection strings and similar). Users can save, list, delete, rename, import and export custom presets (commands in `commands/rules.rs`). Nothing in the current rules detects people's names, street addresses, project names, stakeholders, deadlines or quotations. The credit-card rule appears in both `pii` and `financial` (rule ownership is an open question).

### 6.2 Proposed policy domains **[NEW]**

Three domains, which may share mechanisms but not necessarily sensitivity classes, retention rules or reconstruction permissions:

- **PII**: personal identifiers and quasi-identifiers (names, addresses, contact details, employee numbers, dates of birth, government identifiers).
- **Financial**: bank names, account identifiers, salaries, invoice and project amounts, quotes and tender prices, payment terms, attributed quotations.
- **Project**: project names and codes, stakeholders, activity locations, and dates that are linked to a task, milestone, deadline or contract event.

Organisation names belong to an Organisation/Commercial category, not to person PII. Dates are redacted only when schedule context is present; redacting every date would make documents useless to analyse.

### 6.3 Detection methods, in staged order

1. **Stage 1 [NEW]:** deterministic rules: patterns, checksum validators, label-context rules (for example a value after "BSB"), proximity rules, user-supplied reference lists (employee, customer, project, stakeholder lists), custom rules.
2. **Stage 2 [PROPOSED]:** deterministic context heuristics (title plus capitalised sequence, "Name:" labels, quotation plus attribution verb) with a documented false-positive budget.
3. **Stage 3 [PROPOSED, research only]:** a local model for contextual classification. OCR and classification are separate capabilities with separate tests. A model's confidence output is not a calibrated probability of sensitivity.

### 6.4 Review model

- High-confidence matches are **preselected** for approval and can be deselected. A score never authorises a destructive change by itself.
- Candidate and ambiguous matches are shown unselected.
- Four notions are kept apart: rule certainty, format-validation result, contextual-classification confidence and OCR recognition confidence. OCR bands already exist **[EXISTS-V]** (high at least 0.90, medium at least 0.75, low below that; TRD section 33). Low-OCR-confidence matches are never auto-selected.
- Redactify prefers missing less over fewer false positives, provided review is efficient.
- Each match carries: preset, rule id and version, category, matched text, confidence band and its kind, location, proposed tag, review status, high-risk flag.
- Wording is always "candidate sensitive information for user review". Redactify does not claim to find all sensitive content or to guarantee anonymity.

### 6.5 Reference data and rule packs

- Reference lists (employees, customers, projects, stakeholders) are sensitive. Storage and retention are **[OWNER, D-B]**. Recovery mappings stay in the authenticated `.rcpt` container and are never mixed with reference lists.
- Rule packs extend the existing preset import/export **[EXISTS-V]**. Signing, trust anchors, key rotation and revocation are **[OWNER, D-C]** and deferred. Any imported regex needs size and complexity limits, signed or not.

### 6.6 Residual-risk review **[PROPOSED]**

Start with deterministic warnings (repeated unredacted capitalised names, unredacted dates near redacted ones, low-OCR text). Never present it as complete.

## 7. Exact restoration versus AI rehydration

| Property | Exact restoration **[EXISTS-V]** | AI rehydration **[NEW]** |
|---|---|---|
| Input | The sanitised document as written | A document returned by an external system |
| Integrity check | SHA-256 of the redacted document; mismatch stops restoration | Container authentication plus token validation; no document hash is expected to match |
| Changes to document | Not expected | Expected |
| Missing or unknown tokens | Failure | Reported; never guessed |
| Output | Original document | Returned document with approved values reinserted |

The existing hash check is never removed or bypassed. Rehydration is a separate, controlled-disclosure operation: a recognised token proves a mapping exists, not that its new context is safe. Requirements:

- Authenticate and decrypt the container before parsing any payload.
- Exact token matches only in the first release; `[REDACTED-NAME 0001]` is an altered token, not a match.
- Track expected and observed occurrences. A repeated valid token is not a duplicate error; an extra occurrence beyond the recorded count is flagged.
- Show every proposed substitution with surrounding context, and require approval by category; require separate approval for high-risk categories (account numbers, salaries, health, government identifiers, user-marked).
- Provide a provenance mechanism tying returned tokens to the originating job (design is **[OWNER, D-F]**). Token labels and numbers alone are predictable and are not provenance.
- Keep original values inside the Rust backend; no logging; no plaintext mapping on disk.
- First formats: DOCX, TXT, Markdown, subject to an adapter feasibility check **[OWNER, D-E]**. A format that cannot be substituted safely fails closed with an explanation.

## 8. Primary scenario: external AI document review

1. Redact a 40-page DOCX with PII, Financial and Project presets; review matches.
2. Export the labelled document and the container; optionally copy a user-visible AI hand-off prompt telling the AI to keep every tag exactly, not to rename or split tags, not to invent values, and to return the same file type.
3. Submit only the sanitised document to the AI service.
4. Import the returned document and the container; review validation results and approve categories.
5. Receive the reconstructed document and a verification report. The returned file and the container are never modified.

Other scenarios (financial analysis, technical documentation, HR, contract review, permanent sanitisation) follow the same pattern; permanent sanitisation creates no container, keeps no recovery mapping and writes no original values to logs or temporary files. Redactify does not promise erasure from memory or operating-system storage.

## 9. Security and privacy

- AI provider retention and training are outside Redactify's control.
- Labelled tags expose categories and recurrence.
- Remaining text (dates, titles, locations, events) may still identify a person.
- A returned document is untrusted input: no path access, no execution, bounded parsing.
- A container is selected by authenticated content and association, never by filename.
- Cross-job token collisions, token copying and token transplantation are explicit threats.
- No detection, OCR or rehydration step may make a network call.

## 10. Non-goals

No guarantee of anonymity or complete detection; no legal-privilege or security-classification decisions; no cloud detection; no automatic reconstruction of altered, unknown or missing tokens; no automatic upload.

## 11. Work packages

| WP | Scope | Status |
|---|---|---|
| WP0 | Preserve and regression-test the foundation (redaction, exact restoration, irreversible mode, OCR, existing presets) | Continuous |
| WP1 | Detection presets: PII, Financial, Project; reference lists; context rules; review workflow | Brief ready (read-only design phases first) |
| WP2 | AI rehydration: separate operation, validation, provenance, approval, formats | Brief ready (read-only design phases first) |
| WP3 | Later: signed rule packs, local model research, residual-risk screen, Legal/Technical/Health/Government packs, PDF/XLSX/PPTX rehydration | Not started; needs WP1 and WP2 outcomes |

WP1 and WP2 design phases may run in parallel because they are read-only. Implementation of WP2 depends on decision D-A and D-F.

## 12. Owner decision register

| ID | Question | Options | Recommended |
|---|---|---|---|
| D-A | Token identity across rules | A) keep per-rule; B) one token per distinct value within a job via a normalised value key, with a format-version bump and migration test; C) per preset | **B**, as its own decision and its own change, not bundled with presets |
| D-B | Reference-list storage | A) held in memory for one job, not persisted; B) persisted, encrypted with a separate key; C) persisted in plain local configuration with a warning | **A** for the first release |
| D-C | Rule-pack signing | A) defer, import unsigned with schema and regex limits; B) signed packs now | **A** |
| D-D | Local model | A) research spike only; B) include in first release | **A** |
| D-E | First rehydration formats | A) DOCX, TXT, Markdown; B) TXT and Markdown only; C) all formats | **A**, if the adapter assessment passes |
| D-F | Provenance mechanism for returned tokens | The agent proposes options with trade-offs | decided after the WP2 design |
| D-G | Ownership of the credit-card rule (in `pii` and `financial`) | A) keep both; B) single owner | **B** |

Any decision that changes the recovery format, the tag syntax or a protected file needs written owner approval before implementation.
