/**
 * Candidate detection types (brief Task 5, `src-tauri/src/engine/candidates.rs`).
 *
 * A detector preset returns *candidates*: values it believes are worth hiding,
 * together with the evidence for that belief. Nothing is redacted until the user
 * ticks the candidates they agree with.
 *
 * TRD 17 and 54.6 (DEV-1, D-86): a `Candidate` carries no value. The backend
 * keeps the value and issues a sealed `rule_id`; a ticked candidate becomes a
 * rule with that id and an empty pattern, which the backend fills in. The
 * reviewer sees the length and context excerpts with every value masked.
 */

import type { RuleCategory } from "./common";

export type CandidateKind =
  | "email"
  | "phone"
  | "url"
  | "person"
  | "organisation"
  | "acronym"
  | "code_name"
  | "identifier"
  | "term"
  | "address";

export interface Candidate {
  index: number;
  /** Sealed id for the rule this candidate becomes. Not derived from text. */
  rule_id: string;
  kind: CandidateKind;
  score: number;
  count: number;
  reasons: string[];
  suggested_label: string;
  /** Length of the value in characters. */
  value_length: number;
  /** How many other surface forms (case, plural, hyphen) were found. */
  variant_count: number;
  /** Up to three context excerpts, every candidate value replaced by \u2022. */
  excerpts: string[];
  /**
   * A scan-local key shared by two candidates that are two views of one
   * finding, such as an acronym and the long form it was defined from.
   *
   * Optional because a payload from an older backend does not carry it. The
   * value is a counter (`g0`, `g1`, ...) and never text: a key derived from the
   * value would print the value it exists to link.
   */
  group?: string | null;
}

export interface CandidateOptions {
  min_score: number;
  kinds: CandidateKind[];
  max_results: number;
  /** Words before a candidate searched for a keyword (D-119); backend default 4. */
  keyword_window?: number;
  /** Keywords added to the built-in list (D-119). */
  extra_keywords?: string[];
  /** Propose capitalised word sequences as names (D-121); off by default. */
  name_sequences?: boolean;
}

/** Human-readable name for a kind, used on the row chip and the filter chips. */
export const KIND_LABELS: Record<CandidateKind, string> = {
  email: "Email",
  phone: "Phone",
  url: "URL",
  person: "Person",
  organisation: "Organisation",
  acronym: "Acronym",
  code_name: "Code name",
  identifier: "Identifier",
  term: "Term",
  address: "Address",
};

/**
 * Every kind the backend can report, in the order the filter chips are shown.
 *
 * The list is spelled out rather than derived from `KIND_LABELS`, so that
 * `Record<CandidateKind, string>` still fails to compile if a kind is added to
 * the union and this file is not updated with it.
 */
export const ALL_CANDIDATE_KINDS: readonly CandidateKind[] = [
  "email",
  "phone",
  "url",
  "person",
  "organisation",
  "acronym",
  "code_name",
  "identifier",
  "term",
  "address",
];

/** What a scan asks for unless the caller says otherwise. */
export const DEFAULT_CANDIDATE_OPTIONS: CandidateOptions = {
  min_score: 0.5,
  kinds: [...ALL_CANDIDATE_KINDS],
  max_results: 200,
};

/**
 * The rule category a candidate of this kind belongs in.
 *
 * A ticked candidate becomes an ordinary rule, so it has to land in the same
 * categories the presets use. Anything without a better home is `custom`, which
 * is what the rule list filters on.
 */
export function categoryForKind(kind: CandidateKind): RuleCategory {
  switch (kind) {
    case "person":
    case "address":
      return "pii";
    case "email":
    case "phone":
    case "url":
      return "contact";
    case "organisation":
      return "organisation";
    default:
      return "custom";
  }
}

/** The masked stand-in for a value of this many characters (capped for layout). */
export function maskedValue(length: number): string {
  return "\u2022".repeat(Math.min(Math.max(length, 1), 24));
}

/** The name a candidate rule is shown under, since its pattern stays hidden. */
export function candidateRuleName(candidate: Candidate): string {
  return `${KIND_LABELS[candidate.kind]} candidate ${candidate.index + 1} (${candidate.value_length} characters)`;
}
