# Redactify — UI/UX & Implementation Specification

**Purpose:** Implementation contract for an AI coding agent generating the Redactify desktop application in React + TypeScript, Tauri, and Rust.

**Authoritative sources:** `REDACTIFY_PRD.md`, `REDACTIFY_TRD_1_4.md`, and the supplied Redactify UI reference screenshot.

> **Source note:** The referenced HTML file was not available in the accessible project files when this document was generated. This specification therefore uses the supplied screenshot plus the PRD/TRD. If the original HTML is later supplied, inspect it and preserve useful existing behaviour where it does not conflict with the PRD/TRD.

---

# 1. Agent Directive

Build a real secure desktop application, not a static mock-up.

The application shall:

- use React + TypeScript for presentation and interaction;
- use Tauri as the desktop runtime;
- use Rust for document processing, matching, sanitisation, encryption, recovery, verification, filesystem operations, and security-sensitive logic;
- use typed Tauri IPC;
- operate normally without internet connectivity;
- never upload documents or sensitive data to external services;
- preserve source documents by default;
- provide irreversible sanitisation and reversible redaction with encrypted recovery;
- provide PII and financial presets;
- support user-defined literal, phrase, and regex rules;
- clearly report unsupported or uninspected content;
- verify the actual saved output before allowing a successful export state.

Do not weaken security or document-integrity requirements to simplify implementation. Record major architectural decisions in ADRs.

---

# 2. Technology Stack

| Layer | Required technology |
|---|---|
| Desktop | Tauri |
| Frontend | React + TypeScript |
| Build | Vite |
| Backend | Rust |
| IPC | Tauri commands/events |
| State | Zustand or React Context |
| Styling | CSS Modules or Tailwind CSS |
| Encryption | AES-256-GCM |
| Password KDF | Argon2id |
| Hashing | SHA-256 |
| Configuration | Versioned JSON |
| Recovery | `.rcpt` encrypted container |
| OCR | Locally bundled OCR engine |
| Frontend tests | Vitest + React Testing Library |
| Rust tests | `cargo test` |
| E2E | Playwright or Tauri-compatible tooling |
| Static analysis | ESLint + TypeScript + Clippy |
| Formatting | Prettier + rustfmt |

No cloud document processing, remote OCR, CDN runtime dependencies, telemetry, or mandatory online update service.

---

# 3. Target Repository Architecture

> **Superseded for file layout** by section 5 of `REDACTIFY_TRD_1_4.md`, which records the shipped tree. The tree below was an early target and was not built. The separation of layers it asks for still applies.

```text
redactify/
├── src/
│   ├── app/
│   ├── components/
│   │   ├── common/
│   │   ├── layout/
│   │   ├── document/
│   │   ├── rules/
│   │   ├── preview/
│   │   ├── verification/
│   │   ├── recovery/
│   │   └── dialogs/
│   ├── features/
│   │   ├── document/
│   │   ├── rules/
│   │   ├── presets/
│   │   ├── redaction/
│   │   ├── verification/
│   │   ├── recovery/
│   │   ├── settings/
│   │   └── jobs/
│   ├── state/
│   ├── ipc/
│   ├── types/
│   ├── hooks/
│   ├── utils/
│   ├── styles/
│   │   ├── tokens.css
│   │   └── globals.css
│   └── main.tsx
│
├── src-tauri/
│   ├── capabilities/
│   └── src/
│       ├── commands/
│       ├── application/
│       ├── domain/
│       ├── formats/
│       │   ├── txt/
│       │   ├── csv/
│       │   ├── json/
│       │   ├── markdown/
│       │   ├── pdf/
│       │   ├── docx/
│       │   ├── xlsx/
│       │   ├── pptx/
│       │   ├── html/
│       │   └── image/
│       ├── matching/
│       ├── ocr/
│       ├── security/
│       ├── verification/
│       ├── infrastructure/
│       └── errors/
│
├── tests/
│   ├── fixtures/
│   ├── frontend/
│   ├── backend/
│   ├── integration/
│   └── e2e/
└── docs/
    ├── architecture/
    ├── security/
    └── adr/
```

Keep presentation, application orchestration, domain logic, format adapters, security, and infrastructure separate.

---

# 4. UI/UX Design Contract

The supplied screenshot is the visual reference. The application should look like a professional Windows document-security tool rather than a generic web dashboard.

## 4.1 Visual language

The application shall provide light and dark themes. The default theme
preference shall be `system`, meaning the application follows the operating
system's current light or dark appearance.

Use design tokens rather than hard-coded colours in components. Both themes
shall use the same layout, component structure, interaction patterns and
information hierarchy.

### Light theme

Use:

- light blue/grey application background;
- white content surfaces;
- dark navy text;
- blue primary actions;
- red destructive actions;
- green success indicators;
- amber warning indicators;
- subtle borders and shadows;
- rounded panels and controls;
- strong visual hierarchy;
- compact professional information density.

```css
:root,
:root[data-theme="light"] {
  --color-app-bg: #eef4f9;
  --color-surface: #ffffff;
  --color-primary: #1597d3;
  --color-primary-dark: #12304a;
  --color-danger: #df5a5a;
  --color-success: #15915f;
  --color-warning: #e5a928;
  --color-text: #13283d;
  --color-muted: #6d8298;
  --color-border: #d9e4ed;
  --radius-sm: 6px;
  --radius-md: 10px;
  --radius-lg: 16px;
}
```

### Dark theme

Use a professional dark interface with sufficient contrast, visible borders and
clearly distinguishable controls. Avoid pure black backgrounds and pure white
text where they reduce comfort or obscure non-text UI elements.

```css
:root[data-theme="dark"] {
  --color-app-bg: #101822;
  --color-surface: #17222e;
  --color-surface-raised: #1e2c3a;
  --color-primary: #4fb3e8;
  --color-primary-dark: #9fd7f4;
  --color-danger: #f07a7a;
  --color-success: #4fc48d;
  --color-warning: #f2bc4d;
  --color-text: #e8eef4;
  --color-muted: #9db0c2;
  --color-border: #2c3b4a;
}
```

Exact visual values may be tuned to match the supplied screenshot and
accessibility requirements.

### Theme application

The active theme shall be applied through a stable root attribute:

```html
<html data-theme="light">
```

or:

```html
<html data-theme="dark">
```

All components shall consume theme tokens. No component shall hard-code a
colour in a way that prevents it from responding to the active theme.

---

# 5. Main Window Layout

Use a three-panel workflow:

```text
┌────────────────────────────────────────────────────────────────────────┐
│ Redactify     Version       Engine Online / Client-Side Only            │
│ Offline document redaction & sanitisation                               │
├────────────────────────────────────────────────────────────────────────┤
│ Open File │ Clear/Close │ Current File │ Output Format │ Status │Settings│
├───────────────┬────────────────────────────────────┬────────────────────┤
│ REDACTION     │ DOCUMENT PREVIEW                   │ REDACTION &        │
│ RULES         │                                    │ VERIFICATION       │
│               │ toolbar / page / zoom / search     │ mode               │
│ tabs          │ document                           │ replacement        │
│ rule search   │ match highlighting                 │ output             │
│ rule list     │                                    │ recovery           │
│ presets       │                                    │ verification       │
├───────────────┴────────────────────────────────────┴────────────────────┤
│ Analyse │ Apply Redactions │ Export │ Job Progress │ Cancel              │
├────────────────────────────────────────────────────────────────────────┤
│ Processing stays on device │ No internet │ Original unchanged │ Version │
└────────────────────────────────────────────────────────────────────────┘
```

The document preview is the primary workspace.

---

# 6. Header

Display:

- Redactify shield/logo;
- product name;
- application version;
- subtitle `Offline document redaction & sanitisation`;
- local engine state.

Use wording such as:

```text
● Engine Online (Client-Side)
No internet required
```

"Online" means the local engine is ready; it must not imply an internet connection.

## 6.1 Theme toggle

Display a compact theme toggle in the header, near the engine state and
Settings control.

The control shall clearly communicate its purpose, for example:

```text
[☀ / ☾] Theme
```

Use an accessible name such as:

```text
Switch between light and dark theme
```

Behaviour:

- If the effective theme is light, activation selects `dark`.
- If the effective theme is dark, activation selects `light`.
- If the preference is `system`, activation selects the opposite of the
  currently effective system theme.
- The interface updates immediately.
- The selected preference persists.

The toggle shall not prevent the user from returning to `system`. The Settings
dialog shall provide the explicit `Use system setting` option.

The toggle shall show the current effective theme through an icon, accessible
state and, where space permits, a text label. Do not rely on colour alone.

---

# 7. File Toolbar

Controls:

### Open File

- Native file picker.
- Supported extensions shown where practical.
- Rust validates actual file type/signature.
- Reject malformed/unsupported documents safely.

### Clear / Close

Clear the current document and sensitive UI state. Confirm if there is unsaved work or an active job.

### File information

Show filename, format, size and page/document count where available.

Example:

```text
Project_Proposal_2025.pdf
PDF • 12.4 MB • 18 pages
```

### Output format

Show detected output format. Do not imply unsupported format conversions are safe.

### Settings

Open application settings.

---

# 8. Left Panel — Redaction Rules

Title: `Redaction Rules`

Show dynamic counts:

```text
Active Rules 5 / 24
Detected Matches 12
```

Tabs:

- Custom Rules
- PII Presets
- Financial Presets
- Saved Presets

Provide rule search by name/category/match type.

Primary action:

```text
+ Add Rule
```

## Rule editor

Fields:

- Rule name
- Match type: Literal / Phrase / Regex / Preset
- Pattern/value
- Case sensitive
- Whole word
- Enabled
- Category
- Replacement
- Priority

## Rule rows

Each row contains:

- enabled toggle;
- icon;
- name;
- type/category;
- match count;
- edit;
- delete.

Do not expose original matched sensitive values in the rule list.

---

# 9. Presets

At minimum provide bundled PII and Financial presets.

Preset definitions must be:

- versioned;
- local;
- validated;
- represented using the same rule model as custom rules.

The architecture should permit additional categories such as Contact, Credential and Organisation.

---

# 10. Central Document Preview

Title: `Document Preview`

Toolbar:

```text
‹   1 / 18   ›    − 100% +    Fit to Width    Search document...    ⛶
```

Support:

- page navigation;
- zoom;
- fit-to-width;
- document search where supported;
- fullscreen preview;
- match highlighting;
- match navigation.

Detected matches must be distinguishable by category. OCR/low-confidence matches must be visually identifiable.

The user should be able to select/navigate to a match and understand which rule detected it without unnecessarily revealing sensitive values.

---

# 11. Match Summary

Display a compact summary next to the preview:

```text
Matches (12)

● PII          7
● Financial    3
● Custom       2

Page 1
Email          2 matches
Phone          1 match
Amount         1 match
Project Name   2 matches
```

Clicking an item navigates to the location where supported.

---

# 12. Right Panel — Redaction & Verification

## Redaction mode

Provide two explicit choices.

### Irreversible Sanitisation

```text
🛡 Irreversible Sanitisation
Permanently removes sensitive content.
No recovery file is created.
```

### Reversible + Encrypted Recovery

```text
🔒 Reversible + Encrypted Recovery
Creates an encrypted recovery file containing
information required to restore the original.
```

Irreversible mode requires explicit confirmation.

## Replacement tag

Default (TRD 1.4 sections 38.1 and 56):

```text
[RDT]
```

Allow configurable replacement tags while validating that structured formats remain valid.

## Output location

Provide native folder/file selection. Rust validates destination paths.

The destination must name a file type. The native save dialog does not append
one and always offers "All files", so a name that comes back with no type is
refused before anything is written and the user is told what to add. A name
whose type does not match the document is confirmed first — the saved bytes keep
the document's real format whatever the name says — and written only after that
confirmation. The same rule is enforced in Rust, so a destination that bypasses
the interface is still refused with `MISSING_FILE_TYPE`. This applies to every
save destination: the converted output, an exported copy, the restore target and
the recovery container.

## The Restore Original window

The warning belongs to the window that raised it. A typed destination with no
file type shows its warning **inside the Restore Original dialog**, beside the
field it concerns, and the `Restore Original` button stays greyed out until the
type is added — the user is never left to discover the problem from a refused
job, and never has to look somewhere else for the reason the button is dead.

The `Recovery file` field carries a hint naming the type it wants: the recovery
container is a `.rcpt` file, and the dialog says so rather than leaving the
user to guess what to upload. A recovery-file name with no type is warned about
and blocked the same way, so neither path can reach the backend in a shape the
backend must refuse.

---

# 13. Recovery Password UX

Only display for reversible mode.

```text
Recovery password
[••••••••••••••••••]

Confirm password
[••••••••••••••••••]
```

Include password visibility toggle and strength/policy feedback.

Warn that password loss can make recovery permanently inaccessible.

Passwords must never be persisted.

---

# 14. Verification UI

Verification is a security-sensitive stage and must be visible before export.

Example:

```text
Verification                         [Run Verification]

✓ Content scan                    VERIFIED
✓ Metadata scan                   VERIFIED
⚠ Annotations / comments         WARNING
✓ OCR scan                       VERIFIED
✓ Residual match scan            VERIFIED
✓ File integrity check           VERIFIED
```

Statuses:

- PENDING
- RUNNING
- VERIFIED
- WARNING
- FAILED
- NOT_INSPECTED
- NOT_APPLICABLE

Never show `VERIFIED` for content that was not actually inspected.

Verification operates on the saved output, not only on the in-memory preview.

Required checks include:

1. output exists;
2. output reopens using the appropriate parser;
3. output SHA-256 is calculated;
4. requested rules are reapplied where possible;
5. residual matches are reported;
6. relevant metadata is inspected;
7. unsupported structures are reported;
8. format integrity is checked;
9. OCR status is reported where applicable;
10. final verification status is generated.

Final states:

- `VERIFIED`
- `VERIFIED_WITH_WARNINGS`
- `FAILED`

Export should be blocked by default for `FAILED`.

---

# 15. Bottom Action Bar

Primary actions:

```text
[ Analyse Document ]
[ Apply Redactions ]
[ Export Sanitised File ▼ ]
```

Include progress and cancellation:

```text
Processing...
Job ID: 7f3a-92ce-4d1e
██████████████░░░░░░ 62%
Elapsed: 00:01:24
[Cancel]
```

Button states:

- no file: Analyse/Apply/Export disabled;
- loaded but not analysed: Analyse enabled;
- analysis complete: Apply enabled if matches exist;
- valid output + verification: Export enabled;
- failed verification: Export disabled by default.

---

# 16. Footer

Display:

```text
🔒 Processing stays on this device
⊘ No internet required
🛡 Original file remains unchanged
```

Do not claim formal ISM compliance in the UI.

---

# 17. Empty State

When no document is loaded:

```text
Drop a document here

or

[ Open File ]

Supported formats:
PDF • TXT • CSV • JSON • MD • DOCX • XLSX • PPTX • HTML
PNG • JPEG • TIFF

Your documents remain on this device.
Internet access is not required.
```

---

# 18. Application State Machine

Implement explicit application state rather than relying on scattered booleans.

```text
IDLE
 ↓
FILE_SELECTED
 ↓
LOADING
 ↓
LOADED
 ↓
ANALYSING
 ↓
MATCHES_READY
 ↓
REVIEWING
 ↓
REDACTING
 ↓
OUTPUT_CREATED
 ↓
VERIFYING
 ├─ FAILED → VERIFICATION_FAILED
 ├─ WARNING → VERIFIED_WITH_WARNINGS
 └─ VERIFIED → EXPORT_READY
```

Recovery:

```text
RECOVERY_SELECTED
→ VALIDATE_CONTAINER
→ DERIVE_KEY
→ AUTHENTICATE
→ DECRYPT
→ VALIDATE_PAYLOAD
→ VALIDATE_DOCUMENT_HASH
→ RESTORE
→ VERIFY_RESTORED_DOCUMENT
```

---

# 19. Frontend State

Use strongly typed state, for example:

```ts
type AppPhase =
  | 'idle' | 'loading' | 'loaded' | 'analysing'
  | 'reviewing' | 'redacting' | 'verifying'
  | 'verified' | 'warning' | 'failed';

type RedactionMode = 'irreversible' | 'reversible';

type VerificationStatus =
  | 'pending' | 'running' | 'verified' | 'warning'
  | 'failed' | 'not_inspected' | 'not_applicable';

type ThemePreference = 'light' | 'dark' | 'system';

type EffectiveTheme = 'light' | 'dark';

interface ThemeState {
  preference: ThemePreference;
  effectiveTheme: EffectiveTheme;
}

interface SettingsState {
  // Existing settings fields...
  theme: ThemePreference;
}
```
The theme preference is the user-selected setting. The effective theme is the
theme actually rendered:

- `light` preference renders `light`;
- `dark` preference renders `dark`;
- `system` preference renders the operating system's current preference.

The frontend shall monitor the `prefers-color-scheme: dark` media query while
`system` is selected and update the interface when the operating-system
preference changes.

Do not put entire original documents into global React state unless the preview implementation genuinely requires it. Prefer document handles/IDs, metadata, match locations, sanitised preview data, and status.

---

# 20. Typed IPC

Create frontend wrappers such as:

```ts
interface DocumentApi {
  open(path: string): Promise<DocumentInfo>;
  analyse(id: string, rules: RedactionRule[]): Promise<AnalysisResult>;
  preview(id: string, options: PreviewOptions): Promise<PreviewData>;
  clear(id: string): Promise<void>;
}

interface RedactionApi {
  apply(id: string, options: RedactionOptions): Promise<RedactionResult>;
}

interface VerificationApi {
  verify(path: string, rules: RedactionRule[]): Promise<VerificationReport>;
}

interface RecoveryApi {
  create(id: string, outputPath: string, password: string): Promise<RecoveryInfo>;
  restore(recoveryPath: string, redactedPath: string, outputPath: string, password: string): Promise<RecoveryResult>;
}
```

Exact command names may vary, but responsibilities must remain separated.

---

# 21. Tauri Security Boundary

Expose only minimum required commands.

Every command must:

1. validate input;
2. validate document handles/paths;
3. validate filesystem permissions;
4. validate rule schemas;
5. enforce resource limits;
6. execute the operation;
7. return structured results/errors.

Never expose arbitrary shell execution, arbitrary filesystem traversal, unrestricted path manipulation, or raw cryptographic-key operations to React.

Use Tauri capability/permission configuration with least privilege.

---

# 22. Rust Domain Models

Use the TRD domain model as the baseline:

```rust
pub struct RedactionRule {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub match_type: MatchType,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub enabled: bool,
    pub replacement: String,
    pub category: RuleCategory,
    pub priority: u32,
}
```

Locations should support text offsets, PDF coordinates, spreadsheet cells, Word paragraphs/runs, PowerPoint shapes/slides, and image bounding boxes.

---

# 23. Matching Engine

Support:

- literal;
- phrase;
- regex;
- case-sensitive/insensitive;
- whole-word;
- Unicode-aware matching;
- multiline matching;
- deterministic overlap resolution.

Overlap priority:

1. explicit rule priority;
2. longer match;
3. more specific match type;
4. earlier source position;
5. stable rule ID.

Regex input must be validated and constrained to prevent resource exhaustion/catastrophic behaviour.

Unicode normalisation must retain a mapping from normalised positions to original source positions.

---

# 24. Format Adapter Architecture

Use a format adapter interface similar to:

```rust
pub trait DocumentProcessor {
    fn detect(&self, input: &[u8]) -> Result<DocumentType>;
    fn extract(&self) -> Result<Vec<ContentSegment>>;
    fn apply_redactions(&self, matches: &[MatchResult]) -> Result<Vec<u8>>;
    fn verify(&self, rules: &[RedactionRule]) -> Result<VerificationReport>;
}
```

Supported architecture:

- PDF
- TXT
- CSV
- JSON
- Markdown
- DOCX
- XLSX
- PPTX
- HTML
- scanned PDF
- TIFF
- JPEG
- PNG

A format must not be advertised as fully supported until mandatory processing and verification tests pass.

---

# 25. Format-Specific Requirements

## PDF

Support text extraction, coordinates, multi-page documents, scanned-page detection, OCR, permanent content redaction, searchable-text removal, metadata, annotations/comments, forms, supported attachments/embedded content, and verification.

A black rectangle or visual overlay alone is never permanent redaction.

## TXT

Preserve UTF-8 and line endings where practical. Support case sensitivity and multiline phrases.

## CSV

Use a standards-compliant parser. Preserve delimiters, quoting, escaped values, row/column structure, and quoted newlines where practical.

## JSON

Parse/validate JSON, support nested objects/arrays, value-aware redaction, optional property-name matching, and preserve JSON validity.

## Markdown

Preserve valid Markdown structure while redacting content.

## DOCX

Inspect body, headers, footers, comments, footnotes, endnotes, properties, revisions/tracked content where supported, hidden content, relationships and embedded structures where applicable.

## XLSX

Inspect worksheets, hidden sheets, cells, shared/inline strings, comments, workbook metadata and relevant formula/cached values. Warn when formulas may be modified.

## PPTX

Inspect slide text, shapes, tables, hidden slides, speaker notes, comments, properties and supported embedded content.

## HTML

Use an HTML parser, not regex. Inspect visible text, title, metadata, comments, selected attributes and URLs. Apply supported sanitisation to scripts/hidden elements/comments/metadata where required.

## Images/OCR

OCR locally. Produce text, bounding boxes and confidence. Low-confidence detections must be surfaced for review. Image redaction must alter pixels and re-encode the result; overlays alone are insufficient.

---

# 26. Recovery Architecture

Reversible redaction produces:

```text
sanitized_document.ext
sanitized_document.rcpt
```

The recovery container must use:

- AES-256-GCM;
- Argon2id;
- unique cryptographically secure salt;
- unique nonce per encryption operation/key;
- authenticated encryption;
- versioned format;
- validated KDF parameters;
- authenticated header/AAD where required;
- SHA-256 identity/integrity checks.

The logical recovery payload must never be stored as plaintext JSON on disk.

For MVP, use encrypted-original recovery when byte-for-byte restoration is required. Do not pretend that a simple list of original matched strings is sufficient to restore complex PDF/Office structure.

Recovery validation sequence:

```text
validate container
→ derive key
→ authenticate/decrypt
→ validate payload schema
→ verify redacted document hash
→ verify document format
→ restore
→ verify restored document
```

Hash mismatch stops recovery by default.

---

# 27. Irreversible Mode

Irreversible mode must:

- permanently sanitise content;
- retain no recovery copy containing original sensitive content;
- create no `.rcpt` recovery file;
- clearly warn the user;
- require explicit confirmation.

Example confirmation:

```text
Permanently remove sensitive information?

This operation cannot be reversed because no recovery copy
of the original sensitive content will be retained.

[Cancel] [Continue]
```

---

# 28. Sensitive Data Handling

Never store original document content in:

- localStorage;
- ordinary settings JSON;
- logs;
- crash reports;
- telemetry;
- debug output;
- plaintext recovery files.

Never log passwords, encryption keys, decrypted recovery payloads, or original sensitive values.

Avoid unnecessary copies of sensitive data.

---

# 29. Configuration

Recommended:

```text
config/
├── settings.json
├── presets.json
└── custom_rules.json
```

Settings may contain default output directory, replacement tag, redaction mode, preview preferences, OCR preferences, theme and non-sensitive last-used options.

Do not store passwords or encryption keys.

All configuration schemas must be versioned.

---

# 30. Jobs / Long-Running Operations

Use a job abstraction for loading, analysis, OCR, redaction, verification and recovery.

```ts
interface JobProgress {
  jobId: string;
  phase: string;
  progress: number;
  elapsedMs: number;
  cancellable: boolean;
}
```

Jobs must not block the UI. Cancellation must be cooperative and leave files in a safe state.

---

# 31. Accessibility

Support:

- keyboard navigation;
- visible focus;
- accessible names/labels;
- readable status messages;
- suitable contrast;
- no colour-only status meaning;
- accessible dialogs and toggles.
- Both light and dark themes shall provide sufficient contrast for text,
  controls, icons, focus indicators and status messages.
- Focus indicators shall remain clearly visible in both themes.
- Error, warning and success states shall use text or icons in addition to
  colour.
- The theme toggle and theme selector shall have accessible names and visible
  selected states.
- Theme changes shall not remove or obscure keyboard focus.

Verification states must be communicated by text as well as colour.

---

# 32. Error UX

Use structured errors such as:

```text
FILE_NOT_FOUND
UNSUPPORTED_FORMAT
INVALID_DOCUMENT
DOCUMENT_TOO_LARGE
ANALYSIS_FAILED
REDACTION_FAILED
VERIFICATION_FAILED
RECOVERY_AUTHENTICATION_FAILED
RECOVERY_CORRUPTED
RECOVERY_VERSION_UNSUPPORTED
RECOVERY_HASH_MISMATCH
OCR_FAILED
UNSUPPORTED_CONTENT
PERMISSION_DENIED
OUTPUT_EXISTS
CANCELLED
```

Show human-readable messages. Never expose raw Rust stack traces or original sensitive values.

---

# 33. Settings

Provide sections for:

### General
- Theme: `Light`, `Dark`, or `Use system setting`;
- default output directory;
- replacement tag;
- default redaction mode.

### OCR
- OCR language;
- confidence/review preferences.

### Security
- password policy information;
- temporary-file information;
- optional diagnostic logging toggle.

### About
- version;
- component versions where appropriate;
- security/offline notice.

Do not add mandatory online update checking.

## 33.1 Theme settings

The Settings dialog shall provide a **Theme** control with three explicit
choices:

| Setting | Displayed label | Persisted value |
|---|---|---|
| Light | Light | `light` |
| Dark | Dark | `dark` |
| System | Use system setting | `system` |

`Use system setting` shall be the default.

The selected option shall be visibly selected immediately. Changing the setting
shall update the entire interface without restarting the application.

When `Use system setting` is selected, the application shall follow the
operating system's light/dark preference and shall update automatically if that
preference changes while Redactify is open.

If the operating system preference cannot be determined, Redactify shall use
the light theme.

The theme preference shall be stored in the existing versioned settings file as:

```json
{
  "theme": "system"
}
```

A missing or invalid value shall be treated as `system`. The application shall
not fail to start because of an invalid theme value.

The theme affects only the Redactify interface. It shall not affect document
parsing, matching, redaction, recovery, verification, output files or backend
commands.

## 33.2 Theme implementation

Implement theme state in a dedicated theme store or provider. The settings
store remains the persistence source; the theme provider applies the effective
theme to the document root.

Required behaviour:

- A single source of truth for the selected preference.
- Immediate application of theme changes.
- Persistence through the existing settings service and settings file.
- System-preference detection using `prefers-color-scheme`.
- Live response to operating-system preference changes while `system` is
  selected.
- Safe fallback to `light` when the system preference cannot be determined.
- No flash of the incorrect theme during startup where practical.
- No network access, external font loading or cloud theme service.

The theme implementation shall not invoke document, rule, redaction, recovery
or verification commands.

---

# 34. Testing Requirements

## Frontend

Test:

- initial/empty state;
- file selection;
- rule CRUD;
- preset loading;
- match counts;
- mode selection;
- recovery password validation;
- verification statuses;
- errors;
- progress/cancel;
- settings;
- keyboard accessibility.
- theme selector offers Light, Dark and Use system setting;
- default theme is system;
- selecting light or dark applies the theme immediately;
- theme preference persists and is restored after restart;
- missing or invalid theme values fall back to system;
- quick header toggle switches between light and dark;
- system theme follows the mocked operating-system preference;
- operating-system preference changes update the interface without restart;
- both themes render key panels, dialogs, controls and status states;
- changing theme does not invoke document-processing commands.

## Rust

Test:

- literal/phrase/regex;
- case and whole-word matching;
- Unicode/normalisation;
- overlap resolution;
- malformed regex;
- format detection/parsing;
- redaction;
- verification;
- AES-256-GCM;
- Argon2id;
- tampered recovery;
- wrong passwords;
- malformed containers;
- invalid KDF parameters;
- hash mismatch;
- path validation;
- atomic writes.

## E2E

At minimum implement:

1. Basic irreversible redaction.
2. Reversible redaction + encrypted recovery + restore.
3. Verification failure blocks export.
4. Offline operation with networking unavailable.

---

# 35. Format Test Fixtures

Fixtures should contain:

- multiple sensitive matches;
- overlapping matches;
- Unicode;
- metadata;
- comments/annotations where applicable;
- hidden content where applicable;
- embedded content where applicable;
- OCR content where applicable.

Test both detection and residual-content verification.

---

# 36. Destructive Operation Dialogs

### Irreversible redaction

```text
Permanently remove sensitive information?

This operation cannot be reversed.

[Cancel] [Continue]
```

### Close with unsaved work

```text
Unsaved redaction work

Closing will discard the current analysis and selections.

[Cancel] [Discard]
```

### Existing output

```text
A file already exists at this location.

Do you want to replace it?

[Cancel] [Replace]
```

---

# 37. Implementation Phases

## Phase 1 — Foundation

- React/Vite/TypeScript;
- Tauri/Rust;
- capability policy;
- typed IPC;
- design tokens;
- AppShell;
- empty state.

## Phase 2 — UI Shell

- header;
- file toolbar;
- rule panel;
- preview shell;
- redaction/verification panel;
- action bar;
- footer;
- settings.

Use mock data only during initial UI development.

## Phase 3 — Matching

- rule model;
- JSON persistence;
- literal/phrase/regex;
- Unicode normalisation;
- overlap resolution;
- presets;
- match IPC.

## Phase 4 — Core Formats

Implement TXT, CSV, JSON and Markdown plus tests.

## Phase 5 — Redaction + Verification

Implement irreversible redaction, replacement tags, atomic output, saved-output verification and warnings.

## Phase 6 — Recovery

Implement `.rcpt`, AES-256-GCM, Argon2id, AAD, SHA-256, encrypted-original recovery and restoration tests.

## Phase 7 — PDF

Implement text extraction, coordinate mapping, permanent redaction and PDF verification.

## Phase 8 — OCR/Images

Implement OCR, scanned PDFs, PNG, JPEG, TIFF, confidence and review.

## Phase 9 — Office/HTML

Implement DOCX, XLSX, PPTX and HTML with format-specific verification.

## Phase 10 — Security/Release

Threat-model review, fuzz testing, dependency audit, performance tests, Windows packaging and release validation.

---

# 38. Do Not Implement These Shortcuts

The agent must not:

- upload documents externally;
- use cloud OCR;
- draw black rectangles over PDF text and call that permanent redaction;
- store recovery JSON unencrypted;
- store passwords or encryption keys;
- put original sensitive values into logs;
- expose arbitrary filesystem access to React;
- expose shell execution to React;
- parse HTML using regex;
- claim verification succeeded when required content was not inspected;
- silently skip unsupported embedded content;
- overwrite source documents by default;
- implement cryptographic primitives manually;
- replace the actual workflow with a static visual mock.

---

# 39. UI Acceptance Criteria

- [ ] Main layout follows the supplied Redactify reference.
- [ ] Three-panel workflow is implemented.
- [ ] Preview is the primary workspace.
- [ ] Rules are managed on the left.
- [ ] Redaction/verification controls are on the right.
- [ ] Analyse / Apply / Export actions are visible.
- [ ] Processing progress and cancellation are visible.
- [ ] Local/offline state is visible.
- [ ] Redaction mode is explicit.
- [ ] Reversible mode clearly communicates encrypted recovery.
- [ ] Irreversible mode clearly communicates permanent loss of recovery.
- [ ] Verification is visible before export.
- [ ] Unsupported content produces warnings.
- [ ] Original file is unchanged by default.
- [ ] Destructive operations require confirmation.
- [ ] Long-running operations do not freeze the UI.
- [ ] The application supports light, dark and system themes.
- [ ] `Use system setting` is the default theme preference.
- [ ] The Settings dialog provides an explicit theme selector.
- [ ] A quick theme toggle is available in the header or toolbar.
- [ ] Theme changes apply immediately without restarting the application.
- [ ] The selected theme preference persists across restarts.
- [ ] `system` follows and live-updates with the operating-system preference.
- [ ] Missing or invalid theme settings fall back to `system`.
- [ ] Both themes preserve readable text, visible controls and focus states.
- [ ] Changing theme does not alter document processing or verification.

# 40. Backend Acceptance Criteria

- [ ] Sensitive processing is implemented in Rust.
- [ ] Frontend inputs are validated in Rust.
- [ ] Tauri permissions are least privilege.
- [ ] Format adapters are isolated.
- [ ] Matching is deterministic.
- [ ] Unicode mapping is preserved.
- [ ] Output writes are atomic.
- [ ] Recovery uses AES-256-GCM + Argon2id.
- [ ] Recovery containers are versioned and authenticated.
- [ ] Tampering is detected.
- [ ] Hash mismatch stops recovery by default.
- [ ] Verification uses saved output.
- [ ] Unsupported content is surfaced.
- [ ] Sensitive values never appear in logs.
- [ ] Normal operation requires no internet.

# 41. Definition of Done

The project is complete only when:

- [ ] React and Tauri builds succeed.
- [ ] Frontend tests pass.
- [ ] Rust tests pass.
- [ ] E2E tests pass for supported workflows.
- [ ] Core UI matches the approved visual direction.
- [ ] Offline operation works.
- [ ] MVP-supported formats pass mandatory tests.
- [ ] Redaction works.
- [ ] Verification works.
- [ ] Reversible recovery works and restores MVP-supported inputs as specified.
- [ ] Tamper detection works.
- [ ] Irreversible mode retains no recovery copy.
- [ ] Security-sensitive logs are clean.
- [ ] Tauri permissions are least privilege.
- [ ] Dependency/security checks are completed.
- [ ] Unsupported content is clearly reported.
- [ ] Source files remain unchanged by default.
- [ ] Final outputs are reopened and verified.
- [ ] Windows packaging succeeds.
- [ ] Light, dark and system themes are implemented and tested.
- [ ] Theme preference persists and restores correctly.
- [ ] Theme changes do not affect redaction, recovery or verification.

---

# 42. Coding Agent Final Directive

Treat the PRD as the product contract and the TRD as the technical/security contract. This document translates those requirements into the UI/UX and implementation structure.

When requirements are ambiguous, do not silently invent security-sensitive behaviour. Record the ambiguity in an ADR and select the safest behaviour consistent with the PRD/TRD.

Engineering priorities:

1. Correctness.
2. Document integrity.
3. Permanent redaction correctness.
4. Recovery correctness.
5. Security.
6. Verification.
7. Offline operation.
8. Usability.
9. Performance.
10. Visual polish.

Do not sacrifice the first seven priorities for UI convenience.
