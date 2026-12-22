/** Rule types, mirroring `src-tauri/src/models.rs`. */

import type { MatchType, RuleCategory } from "./common";

/** A redaction rule (PRD FR-005, TRD section 12). */
export interface RedactionRule {
  id: string;
  name: string;
  pattern: string;
  match_type: MatchType;
  case_sensitive: boolean;
  whole_word: boolean;
  enabled: boolean;
  replacement: string | null;
  category: RuleCategory;
  priority: number;
  confidence: number | null;
  /**
   * A short generic noun naming the kind of value this rule matches, used when
   * the replacement mode is `labelled` (TRD section 12.1).
   *
   * `null` means "no label", which falls back to the default tag.
   */
  label: string | null;
}

/** The longest label the backend accepts (TRD section 12.1). */
export const MAX_LABEL_LEN = 32;

/**
 * Whether a label can be written into a tag.
 *
 * A label is embedded in `[RDT-<label>-0001]`, so a `]` would end the tag
 * early and anything outside letters, digits and hyphens makes it ambiguous.
 * An empty or whitespace-only label is valid and means "no label".
 */
export function isValidLabel(label: string): boolean {
  const trimmed = label.trim();
  if (trimmed === "") {
    return true;
  }
  if (trimmed.length > MAX_LABEL_LEN) {
    return false;
  }
  return /^[A-Za-z0-9-]+$/.test(trimmed);
}

/**
 * Whether a label would disclose the value it is meant to hide.
 *
 * A label is written into the document, so a label that reproduces the pattern
 * being redacted prints the secret in full. A rule for the word `total` with
 * the label `TOTAL` produces `[RDT-TOTAL-0001]`, which still reads as
 * `total` to anyone looking at the page -- the redaction appears not to have
 * worked, and the value is genuinely disclosed.
 *
 * The comparison ignores case and separators, because `Total` and `T-O-T-A-L`
 * disclose just as much as `total`.
 *
 * This is not the same check as {@link isValidLabel}: a label can be perfectly
 * well-formed and still be unsafe.
 */
export function labelDisclosesPattern(label: string, pattern: string): boolean {
  const normalise = (value: string): string => value.toLowerCase().replace(/[^a-z0-9]/g, "");

  const normalisedLabel = normalise(label);
  const normalisedPattern = normalise(pattern);

  // An empty label discloses nothing. A pattern that normalises to nothing
  // (for example `\d+`) cannot be compared, so it is not treated as a leak.
  if (normalisedLabel === "" || normalisedPattern === "") {
    return false;
  }

  return (
    normalisedLabel === normalisedPattern ||
    normalisedLabel.includes(normalisedPattern) ||
    normalisedPattern.includes(normalisedLabel)
  );
}

/** Result of validating a rule (PRD FR-008). */
export interface RuleValidation {
  valid: boolean;
  error: string | null;
}

/** One rule inside a built-in preset. */
export interface PresetRule {
  id: string;
  name: string;
  pattern: string;
  category: RuleCategory;
  /** The generic noun written into a labelled tag (TRD section 49.1). */
  label: string;
  /** Set on a user's own-words rule (D-144); absent means `preset`. */
  match_type?: MatchType;
  /** Set on a saved preset's rule; absent means the built-in default. */
  case_sensitive?: boolean;
  /** Set on a saved preset's rule; absent means `false`. */
  whole_word?: boolean;
}

/** A built-in preset (PRD FR-011..FR-013, TRD section 47). */
export interface Preset {
  id: string;
  name: string;
  description: string;
  /** Built-in presets cannot be edited (PRD FR-015). */
  protected: boolean;
  rules: PresetRule[];
  /** How many of the user's own words are merged in (D-144). */
  extra_words?: number;
  /** Why the user's words file was skipped, or null (D-144). */
  extra_words_problem?: string | null;
}

export interface PresetCollection {
  schema_version: number;
  presets: Preset[];
  /** The folder the user keeps their words files in (D-144). */
  presets_folder?: string | null;
}

/** A rule as the editor holds it, before it is sent to the backend. */
export function createRuleDraft(
  pattern: string,
  caseSensitive: boolean,
  label: string | null = null,
): RedactionRule {
  return {
    // The backend rejects a duplicate id, so the id is derived from the pattern
    // plus a caller-supplied suffix.
    id: "",
    name: pattern,
    pattern,
    match_type: "literal",
    case_sensitive: caseSensitive,
    whole_word: false,
    enabled: true,
    replacement: null,
    category: "custom",
    priority: 0,
    confidence: null,
    label,
  };
}

/** The quick-add preset buttons offered in the rules panel (PRD section 9.4). */
export const QUICK_PRESETS: ReadonlyArray<{ id: string; label: string }> = [
  { id: "pii", label: "PII" },
  { id: "financial", label: "Financial" },
  { id: "credential", label: "Credentials" },
  // TRD 1.4 section 59.2.2 (D-M, D-102).
  { id: "legal", label: "Legal" },
  // TRD 1.4 section 59.5 (DEF-1, D-118).
  { id: "project", label: "Project" },
];
