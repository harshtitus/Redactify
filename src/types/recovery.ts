/** Recovery and settings types, mirroring the Rust command structs. */

import type { RedactionMode } from "./common";
import { DEFAULT_FORMAT_OPTIONS, type FormatOptions, type ReplacementModeName } from "./redaction";

/** A restore request (PRD section 7.4). */
export interface RestoreRequest {
  redacted_path: string;
  recovery_path: string;
  password: string;
  output_path: string;
}

/**
 * Images and document-properties parts a restore put back, and any it could
 * not (owner decisions D-74, D-75; P6). Absent from an older backend.
 */
export interface PartsOutcome {
  images_restored: number;
  properties_restored: number;
  images_not_restored: number;
  properties_not_restored: number;
}

export interface RestoreResponse {
  restored_count: number;
  output_path: string;
  parts?: PartsOutcome;
}

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/**
 * What a restore did beyond the text values, for the restore message (P6).
 * Empty when there was nothing else to restore.
 */
export function describeParts(parts: PartsOutcome | undefined): string {
  if (parts === undefined) return "";
  const restored: string[] = [];
  if (parts.images_restored > 0) restored.push(plural(parts.images_restored, "image", "images"));
  if (parts.properties_restored > 0) {
    restored.push(
      plural(parts.properties_restored, "document-properties part", "document-properties parts"),
    );
  }
  const missed: string[] = [];
  if (parts.images_not_restored > 0)
    missed.push(plural(parts.images_not_restored, "image", "images"));
  if (parts.properties_not_restored > 0) {
    missed.push(
      plural(
        parts.properties_not_restored,
        "document-properties part",
        "document-properties parts",
      ),
    );
  }
  let text = restored.length > 0 ? ` Also restored: ${restored.join(" and ")}.` : "";
  if (missed.length > 0) {
    text += ` Not restored: ${missed.join(" and ")}, changed after redaction.`;
  }
  return text;
}

/** Recovery container (PRD section 7.4). */
export interface RecoveryContainer {
  version: number;
  mode: RecoveryMode;
  documentHash: string;
  salt: Uint8Array;
  nonce: Uint8Array;
  ciphertext: Uint8Array;
  tag: Uint8Array;
  kdfParams: { iterations: number; algorithm: string };
  mappings: Array<{ index: number; value: string; reason: string }>;
  createdAt: number;
}

/** Recovery mode (TRD 1.4 section 38.2). */
export type RecoveryMode = "reversible" | "irreversible";

/** A restore request (PRD section 7.4). */
export interface RestoreRequest {
  redacted_path: string;
  recovery_path: string;
  password: string;
  output_path: string;
}

export interface RestoreResponse {
  restored_count: number;
  output_path: string;
  parts?: PartsOutcome;
}

/** Application settings (TRD section 46).
 *
 * There is no password or key field, by design: settings are stored unencrypted
 * and must never hold a secret (PRD section 10.2).
 */
export interface Settings {
  schema_version: number;
  default_redaction_tag: string;
  default_mode: RedactionMode;
  ocr_enabled: boolean;
  ocr_language: string;
  theme: string;
  default_output_directory: string | null;
  /**
   * The replacement mode a new session starts in (TRD section 46).
   *
   * A bare mode name, not the full mode object: the settings file has nowhere
   * to put a per-job tag or a fill character. Optional so a settings file
   * written before this field existed still loads; a missing value falls back
   * to the fixed default.
   */
  default_replacement_mode?: ReplacementModeName;
  /**
   * Whether a new rule starts case-sensitive (TRD section 7).
   *
   * Persisted so the editor's default survives a restart rather than being a
   * preference that lasts only as long as the window.
   */
  case_sensitive_default?: boolean;
  /** Show match evidence on request (TRD 17.1, DEF-4, D-115). */
  show_match_evidence?: boolean;
  /**
   * What a search covers for each format (TRD sections 25 and 26).
   *
   * These reach the engine with every job, so a value that is not persisted is
   * silently reset to its default on the next launch.
   */
  format_options?: FormatOptions;
  /** What a labelled tag starts with (TRD 1.4 section 40.2); default `RDT`. */
  label_prefix?: string;
  /**
   * Whether a job reports residual-risk warnings (TRD 1.4 section 59.7).
   * Missing means on, matching the backend default.
   */
  residual_warnings_enabled?: boolean;
  /** How many times a surviving name-like value is flagged (section 59.7). */
  residual_name_threshold?: number;
}

export interface ApplicationSettings {
  settings: Settings;
  config_directory: string | null;
}

export const DEFAULT_SETTINGS: Settings = {
  schema_version: 1,
  default_redaction_tag: "[RDT]",
  default_mode: "irreversible",
  ocr_enabled: true,
  ocr_language: "eng",
  theme: "system",
  default_output_directory: null,
  default_replacement_mode: "labelled",
  case_sensitive_default: false,
  show_match_evidence: false,
  format_options: DEFAULT_FORMAT_OPTIONS,
  label_prefix: "RDT",
  residual_warnings_enabled: true,
  residual_name_threshold: 2,
};

/** Suffix the backend appends to a redacted document for its container. */
/** The recovery container extension the backend writes (`<output>.rcpt`). */
export const RECOVERY_SUFFIX = ".rcpt";

/**
 * The shortest password that will be accepted for a NEW recovery container.
 *
 * A recovery container is the only thing standing between a redacted document
 * and its original values, and it is attacked offline, so its password is the
 * one place a length floor is worth the friction. It applies when a container
 * is created; opening an existing container accepts any password, because a
 * container made before this policy existed must still be restorable.
 */
export const MIN_RECOVERY_PASSWORD_LENGTH = 12;

/**
 * Why a recovery password cannot be used, or `null` when it can.
 *
 * The message is written for the user rather than for a log: it names the
 * constraint that failed, so the field can say what to change instead of only
 * that something is wrong.
 */
export function recoveryPasswordProblem(password: string, confirm: string): string | null {
  if (password === "") {
    return "Enter a recovery password. Without it the original cannot be restored.";
  }
  if (password.length < MIN_RECOVERY_PASSWORD_LENGTH) {
    return `Use at least ${MIN_RECOVERY_PASSWORD_LENGTH} characters. The recovery file is the only way back to the original.`;
  }
  if (confirm === "") {
    return "Confirm the recovery password.";
  }
  if (password !== confirm) {
    return "The two passwords do not match.";
  }
  return null;
}

/**
 * A rough strength reading, for feedback only.
 *
 * This is deliberately not a gate: a passphrase of four ordinary words is
 * strong and would score badly on any character-class rule, so the reading
 * rewards length first and never blocks a submission the length floor allows.
 */
export type PasswordStrength = "too-short" | "fair" | "good" | "strong";

export function passwordStrength(password: string): PasswordStrength {
  if (password.length < MIN_RECOVERY_PASSWORD_LENGTH) return "too-short";
  const classes = [/[a-z]/, /[A-Z]/, /\d/, /[^A-Za-z0-9]/].filter((pattern) =>
    pattern.test(password),
  ).length;
  if (password.length >= 20) return "strong";
  if (password.length >= 16 || classes >= 3) return "good";
  return "fair";
}
