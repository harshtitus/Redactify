/** Redaction types, mirroring `src-tauri/src/commands/redaction.rs`. */

import type { RedactionMode } from "./common";
import type { PlaceholderSummary, PlaceholderConfig } from "./aiAssisted";

export type { PlaceholderSummary };

/** Where a match was found (TRD section 11). */
export type DocumentLocation =
  | { kind: "text_offset"; start: number; end: number }
  | { kind: "pdf"; page: number; bounds: BoundingBox }
  | { kind: "spreadsheet"; sheet: string; cell: string }
  | { kind: "word"; paragraph: number; run: number }
  | { kind: "power_point"; slide: number; shape: number }
  | { kind: "image"; page: number | null; bounds: BoundingBox };

export interface BoundingBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

/**
 * A match reported to the frontend (TRD section 16).
 *
 * The original matched value is deliberately absent: the preview renders
 * highlights from `location`, so document content never reaches frontend state
 * (PRD section 9.5, TRD section 13.3).
 */
export interface MatchResult {
  match_id: string;
  rule_id: string;
  location: DocumentLocation;
  replacement: string;
  confidence: number | null;
  /** TRD 17.1 (DEF-4, D-115); absent where not computed. */
  preset_id?: string;
  category?: string;
  rule_version?: number;
  confidence_band?: "high" | "medium" | "low";
  confidence_kind?: "rule" | "validator";
}

/** Supporting evidence for one match (TRD 17.1). Never carries a value. */
export interface MatchEvidence {
  match_id: string;
  rule_id: string;
  pattern_kind: string;
  pattern: string | null;
  validator: string | null;
  validator_passed: boolean | null;
  context_excerpt: string;
  ocr_confidence: number | null;
}

/** Outcome of a scan (PRD FR-009). */
export interface ScanResult {
  job_id: string;
  matches: MatchResult[];
  warnings: string[];
}

/**
 * One coded verification warning (TRD section 58).
 *
 * The backend sends an object, not a string: a machine-readable code, how many
 * times the condition occurred, and a sentence for the user. Rendering the
 * object as a React child throws and blanks the window, so the shape is part of
 * the contract.
 */
export interface VerificationWarning {
  code: string;
  count: number;
  message: string;
}

/** Verification outcome (TRD section 58). */
export interface VerificationReport {
  passed: boolean;
  checked_rules: number;
  remaining_matches: number;
  /** Whether the metadata was inspected and re-scanned (TRD section 57). */
  metadata_checked: boolean;
  /** Whether the decoded container bytes were inspected (TRD section 57). */
  raw_content_checked: boolean;
  /**
   * Whether every image in the document was read by the bundled OCR engine
   * (TRD section 58).
   *
   * The OCR row of the panel reports on this instead of assuming the scan
   * never ran: a document whose pictures really were read used to be shown as
   * NOT INSPECTED, which is what made every package holding an image look
   * half-checked.
   */
  ocr_checked: boolean;
  /**
   * Whether the output file existed and was re-opened with its parser for
   * verification (TRD section 58).
   */
  output_reopened?: boolean;
  /**
   * Whether annotations and comments were inspected (TRD section 27).
   */
  annotations_checked?: boolean;
  /**
   * SHA-256 hash of the saved output, for the integrity row (UI section 14).
   * Null when the hash could not be computed.
   */
  output_sha256?: string | null;
  warnings: VerificationWarning[];
}

/**
 * The aggregate verdict of a verification report (UI spec section 14).
 *
 * The report's own `passed` field is binary: it cannot say "verified, with
 * warnings the user should read first". The spec names three final states —
 * VERIFIED, VERIFIED_WITH_WARNINGS, FAILED — and the frontend needs one
 * answer to "may this file be exported?", so NOT_RUN (no report for this
 * output yet) completes the set.
 */
export type VerificationGate = "not_run" | "failed" | "verified_with_warnings" | "verified";

/**
 * Collapse a report into its aggregate verdict.
 *
 * Residual matches fail verification whatever `passed` claims: a file that
 * still holds a matched value must never be presented as exportable, and a
 * `passed: true` report with `remaining_matches > 0` would otherwise be taken
 * at its word.
 *
 * `passed: false` is NOT the same thing as a failure. The backend clears
 * `passed` whenever any part of the file went unread, and for a package
 * carrying media that is the normal outcome: no OCR engine is bundled, so an
 * image is never scanned. Nothing was found in that case, and the parts are
 * named in `warnings`, so it is a warning the user must read rather than a
 * failure -- treating it as FAILED disabled Export for a correctly redacted
 * DOCX. Only a verification that could not run at all (metadata or container
 * bytes that could not be enumerated) leaves a text value unaccounted for, and
 * only that fails. TRD section 57 forbids an unqualified claim of complete
 * sanitisation; it does not require export to be blocked, and UI spec section
 * 14 blocks export for FAILED alone.
 */
export function verificationGate(report: VerificationReport | null): VerificationGate {
  if (report === null) {
    return "not_run";
  }
  if (report.remaining_matches > 0) {
    return "failed";
  }
  // The scan itself did not complete, so a value could be sitting in content
  // nothing looked at. The backend reports this family with GENERAL.
  const scanIncomplete =
    !report.metadata_checked ||
    !report.raw_content_checked ||
    report.warnings.some((warning) => warning.code === "GENERAL");
  if (scanIncomplete) {
    return "failed";
  }
  // Content that cannot be scanned at all (an image with no OCR engine) is a
  // documented limitation of the format, reported part by part in Warnings.
  if (report.warnings.some((warning) => warning.code === "UNSUPPORTED_OBJECT")) {
    return "verified_with_warnings";
  }
  if (!report.passed) {
    return "failed";
  }
  if (report.warnings.length > 0) {
    return "verified_with_warnings";
  }
  return "verified";
}

/**
 * Per-format choices that change what a search covers.
 *
 * These mirror `FormatOptions` in `src-tauri/src/formats/mod.rs`. The defaults
 * are conservative: code, URLs and property names are left alone unless the
 * user asks for them, because including them changes the meaning of the
 * document for a reader (TRD sections 25 and 26).
 */
export interface FormatOptions {
  markdown_code: boolean;
  markdown_urls: boolean;
  markdown_front_matter: boolean;
  json_keys: boolean;
  html_sanitize_scripts: boolean;
  html_sanitize_comments: boolean;
  ocr_language: string;
}

/**
 * The `FormatOptions` fields a checkbox can drive.
 *
 * `ocr_language` is a string, so it is excluded: binding a switch to it would
 * write `true` into a language name. The OCR switch is not a format option at
 * all — it is the settings' single `ocr_enabled` (TRD section 46).
 */
export type BooleanFormatOption = {
  [K in keyof FormatOptions]: FormatOptions[K] extends boolean ? K : never;
}[keyof FormatOptions];

export const DEFAULT_FORMAT_OPTIONS: FormatOptions = {
  markdown_code: false,
  markdown_urls: false,
  markdown_front_matter: false,
  json_keys: false,
  html_sanitize_scripts: false,
  html_sanitize_comments: false,
  ocr_language: "eng",
};

/**
 * How each match is replaced (TRD section 35.1).
 *
 * Every variant serialises to a single `{"kind": ...}` map, so this matches
 * the Rust `ReplacementMode` enum exactly. `fixed` and `blank` carry a payload
 * field rather than being newtype variants, because serde cannot internally tag
 * a newtype variant wrapping a primitive.
 */
export type ReplacementMode =
  | { kind: "blank"; fill: string }
  | { kind: "fixed"; value: string }
  | { kind: "labelled"; prefix?: string };

/** The fixed tag written when a rule has no usable label. */
/** TRD 1.4 sections 38.1 and 56: the default fixed tag. */
export const DEFAULT_REPLACEMENT_TAG = "[RDT]";

/**
 * The mode a new session starts in.
 *
 * Fixed, because it is the least surprising: a reader sees a stable
 * `[RDT]` regardless of what was removed (TRD section 35.1).
 */
export const DEFAULT_REPLACEMENT_MODE: ReplacementMode = {
  kind: "fixed",
  value: DEFAULT_REPLACEMENT_TAG,
};

/**
 * The bare mode name a settings file holds (TRD section 46).
 *
 * The settings file stores a name rather than the full mode object, because it
 * has nowhere to put a per-job tag or a fill character.
 */
export type ReplacementModeName = "fixed" | "labelled" | "blank";

/** The settings name for a mode. */
export function replacementModeName(mode: ReplacementMode): ReplacementModeName {
  return mode.kind;
}

/**
 * Build a mode from a settings name.
 *
 * `fixed` takes the job's configured tag and `blank` uses a space, because the
 * settings file names the mode but does not carry those values.
 */
export function replacementModeFromName(
  name: ReplacementModeName,
  tag: string,
  prefix: string = DEFAULT_LABEL_PREFIX,
): ReplacementMode {
  switch (name) {
    case "labelled":
      // The prefix travels inside the mode, so a labelled job carries the
      // prefix the user typed rather than the backend always using its default.
      return { kind: "labelled", prefix };
    case "blank":
      return { kind: "blank", fill: " " };
    default:
      return { kind: "fixed", value: tag };
  }
}

/** A redaction request (TRD section 9). */
export interface RedactionRequest {
  document_id: string;
  mode: RedactionMode;
  replacement_tag: string;
  output_path: string;
  password: string | null;
  format_options: FormatOptions;
  /**
   * The single OCR switch (TRD §46). Comes from the settings; a missing
   * value must mean on, matching `Settings.ocr_enabled`.
   */
  ocr_enabled: boolean;
  /**
   * How each match is replaced. Optional, and omitted unless the user chose a
   * mode: when it is absent the backend applies the format-aware default, so a
   * PDF keeps its layout-preserving blank (TRD section 51c). The labelled
   * prefix travels inside the mode rather than in a field of its own.
   */
  replacement_mode?: ReplacementMode;
  /**
   * The placeholder identifier format for an AI-assisted job
   * (TRD 1.3 section 40.2). Sent only in the AI-assisted mode; the backend
   * validates it and falls back to its default when it is absent.
   */
  placeholder_config?: PlaceholderConfig;
  /** Residual-risk warnings (TRD 1.4 section 59.7); missing means on. */
  residual_warnings_enabled?: boolean;
  /** Times a surviving name-like value must appear before it is flagged. */
  residual_name_threshold?: number;
}

/** The prefix a labelled tag starts with unless the user sets another. */
export const DEFAULT_LABEL_PREFIX = "RDT";

/** Empty, or at most 32 ASCII letters, digits and hyphens (TRD section 35.2). */
export function isValidLabelPrefix(prefix: string): boolean {
  return /^[A-Za-z0-9-]{0,32}$/.test(prefix);
}

/** The tag a labelled match is written as, for a given prefix. */
export function exampleLabelledTag(prefix: string, label: string, number: string): string {
  return prefix === "" ? `[${label}-${number}]` : `[${prefix}-${label}-${number}]`;
}

/** A redaction response (TRD section 9). */
export interface RedactionResponse {
  job_id: string;
  match_count: number;
  warning_count: number;
  status: string;
  verification: VerificationReport | null;
  /**
   * The placeholders an AI-assisted job generated, as frontend-safe summaries
   * (TRD 1.3 section 41.4). Empty outside the AI-assisted mode.
   */
  placeholders?: PlaceholderSummary[];
}

/** Page number of a match, where the format has pages. */
export function pageOf(match: MatchResult): number | null {
  const location = match.location;
  switch (location.kind) {
    case "pdf":
      return location.page;
    case "word":
      return null;
    case "power_point":
      return location.slide;
    case "image":
      return location.page;
    default:
      return null;
  }
}
