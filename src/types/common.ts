import { version as packageVersion } from "../../package.json";

/**
 * Shared primitive types.
 *
 * These mirror the Rust enums in `src-tauri/src/models.rs`. The `serde`
 * attribute on each Rust enum is `rename_all = "lowercase"`, so the string
 * values here are the wire format and must not be changed independently.
 */

/** How a rule matches (TRD section 13). */
export type MatchType = "literal" | "phrase" | "regex" | "preset";

/** What a rule is for (TRD section 14). */
export type RuleCategory =
  | "custom"
  | "pii"
  | "financial"
  | "contact"
  | "credential"
  | "organisation"
  | "legal"
  | "project";

/** How each match is replaced (TRD section 35.1). */
export type ReplacementMode =
  | { kind: "blank"; fill: string }
  | { kind: "fixed"; value: string }
  | { kind: "labelled"; prefix?: string };

/**
 * Reversible or irreversible redaction (TRD 1.4 section 38.2).
 *
 * A reversible job always writes a rehydration-capable container when the
 * replacement mode allows it (labelled). Fixed and blank reversible jobs
 * restore strictly only and the interface states this.
 */
export type RedactionMode = "reversible" | "irreversible";

/**
 * Application status shown in the header (PRD section 9.2).
 *
 * The PRD is explicit that the indicator must reflect actual backend state and
 * must not say "Engine Online" when the engine is unavailable, so
 * `unavailable` is a distinct state rather than a flavour of `error`.
 */
export type ApplicationStatus =
  "idle" | "ready" | "processing" | "completed" | "error" | "unavailable";

/** A structured error from the backend (TRD section 56). */
export interface AppError {
  code: string;
  message: string;
  /** TRD 1.4 section 68 identifier, when the backend sent one (D-124). */
  diagnostic?: string;
}

/** Replacement tag presets offered in the toolbar (PRD section 8.3). */
export const REPLACEMENT_TAGS = [
  "[RDT]",
  "[REDACTED]",
  "[PII]",
  "[FINANCIAL]",
  "[EMAIL]",
  "[PHONE]",
] as const;

export type ReplacementTag = (typeof REPLACEMENT_TAGS)[number] | string;

/**
 * Application version, taken from package.json at build time rather than
 * written here by hand: the constant said 0.1.0 while the build was 1.0.0.
 * package.json, Cargo.toml and tauri.conf.json must agree; a test checks that.
 */
export const APP_VERSION: string = packageVersion;
