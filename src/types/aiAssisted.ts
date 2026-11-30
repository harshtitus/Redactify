/**
 * AI-assisted reversible redaction types (TRD 1.3 sections 40-48).
 *
 * These mirror the Rust models in
 * `src-tauri/src/{placeholder,reconciliation,restoration}`. None of them
 * carries an original sensitive value: the backend keeps the mapping inside
 * the encrypted recovery payload, and the reports name placeholders and
 * counts only (TRD 1.3 sections 41.4, 45.9; PRD FR-025).
 */

/** A frontend-safe placeholder summary (TRD 1.3 section 41.4). */
export interface PlaceholderSummary {
  placeholder: string;
  category: string;
  occurrence_count: number;
}

/** The classification of one placeholder after reconciliation (TRD 1.3 §45.8). */
export type PlaceholderStatus =
  | "exact_match"
  | "missing"
  | "unknown"
  | "altered"
  | "duplicate_occurrence"
  | "ambiguous"
  | "unsupported_location";

/** The overall reconciliation outcome (TRD 1.3 section 45.10). */
export type ReconciliationStatus = "ready" | "ready_with_warnings" | "requires_user_review" | "blocked";

/** The analysis of one placeholder (TRD 1.3 section 45.9). */
export interface PlaceholderReconciliationResult {
  placeholder: string;
  status: PlaceholderStatus;
  expected_occurrences: number;
  actual_occurrences: number;
  locations: DocumentLocationLike[];
  /** Advisory candidates for an altered or ambiguous identifier (TRD 1.3 §45.6). */
  candidate_matches: string[];
  requires_user_review: boolean;
}

/** A location as the backend serialises it (TRD section 11). */
export type DocumentLocationLike = { kind: string } & Record<string, unknown>;

/** The complete reconciliation report (TRD 1.3 section 45.10). */
export interface ReconciliationReport {
  recovery_id: string;
  document_id: string;
  total_expected_placeholders: number;
  exact_matches: number;
  missing_placeholders: number;
  unknown_placeholders: number;
  altered_placeholders: number;
  duplicated_occurrences: number;
  ambiguous_placeholders: number;
  unsupported_locations: number;
  results: PlaceholderReconciliationResult[];
  status: ReconciliationStatus;
  warnings: string[];
}

/** A user's decision about one placeholder (TRD 1.3 section 46.4). */
export type ConflictDecision =
  | "confirm_association"
  | "reject_association"
  | "leave_unresolved"
  | "exclude_from_restoration";

/** One decision sent to the backend. It names placeholders, never values. */
export interface RestorationDecision {
  placeholder: string;
  candidate: string | null;
  decision: ConflictDecision;
}

/** The overall restoration outcome (TRD 1.3 section 46.5). */
export type RestorationStatus =
  | "complete"
  | "complete_with_warnings"
  | "partial"
  | "failed"
  | "cancelled";

/** How one decision was applied, as the report records it. */
export interface RestorationDecisionRecord {
  placeholder: string;
  decision: ConflictDecision;
  applied: boolean;
  restored_occurrences: number;
}

/** The restoration report (PRD FR-025). */
export interface RestorationReport {
  recovery_id: string;
  document_id: string;
  format: string;
  expected_placeholders: number;
  found_placeholders: number;
  missing_placeholders: number;
  unknown_placeholders: number;
  altered_placeholders: number;
  duplicated_occurrences: number;
  restored_entities: number;
  restored_occurrences: number;
  unresolved_entities: number;
  excluded_entities: number;
  /** Restorable tags left as tags because their category was not approved (TRD 1.4 §46.6, DEV-2). */
  unapproved_entities?: number;
  /** Left as tags because their category is never restored (D-95). */
  ineligible_entities?: number;
  /** Tags found more often than recorded (TRD 46.6 item 6). */
  extra_occurrences?: { placeholder: string; expected: number; actual: number }[];
  verification_passed: boolean;
  status: RestorationStatus;
  warnings: string[];
  decisions: RestorationDecisionRecord[];
  reconciliation: ReconciliationReport;
  /** Images and properties parts put back (D-74, D-75; P6). */
  parts?: import("./recovery").PartsOutcome;
}

/** Response of `reconcile_document` (PRD FR-022). */
export interface ReconcileResponse {
  report: ReconciliationReport;
}

/** Response of `ai_assisted_restore` (PRD FR-023, FR-025). */
export interface AiRestoreResponse {
  report: RestorationReport;
  output_path: string;
}

/** Placeholder configuration sent with an AI-assisted redaction (TRD 1.3 §40.2). */
export interface PlaceholderConfig {
  prefix: string;
  separator: string;
  sequence_width: number;
  categories: Record<string, string>;
}

/** The default configuration, matching the Rust `PlaceholderConfig::default`. */
export const DEFAULT_PLACEHOLDER_CONFIG: PlaceholderConfig = {
  prefix: "RDT",
  separator: "-",
  sequence_width: 4,
  categories: {
    person: "PERSON",
    organisation: "ORG",
    address: "ADDRESS",
    contact: "EMAIL",
    financial: "CURRENCY",
    credential: "BANK",
    pii: "ENTITY",
    custom: "ENTITY",
    default: "ENTITY",
  },
};

/** A human-readable label for a reconciliation status (UI, TRD 1.3 §45.10). */
export function reconciliationStatusLabel(status: ReconciliationStatus): string {
  switch (status) {
    case "ready":
      return "Ready to restore";
    case "ready_with_warnings":
      return "Ready, with warnings";
    case "requires_user_review":
      return "Review required";
    case "blocked":
      return "Blocked - cannot be associated";
  }
}

/** A human-readable label for a placeholder status. */
export function placeholderStatusLabel(status: PlaceholderStatus): string {
  switch (status) {
    case "exact_match":
      return "Exact match";
    case "missing":
      return "Missing";
    case "unknown":
      return "Unknown";
    case "altered":
      return "Altered";
    case "duplicate_occurrence":
      return "Additional occurrences";
    case "ambiguous":
      return "Ambiguous";
    case "unsupported_location":
      return "Unsupported location";
  }
}

/** A human-readable label for a restoration status (TRD 1.3 section 46.5). */
export function restorationStatusLabel(status: RestorationStatus): string {
  switch (status) {
    case "complete":
      return "Restored";
    case "complete_with_warnings":
      return "Restored, with warnings";
    case "partial":
      return "Partially restored";
    case "failed":
      return "Verification failed";
    case "cancelled":
      return "Cancelled";
  }
}

/**
 * The user's category approvals for one rehydration (TRD 1.4 §46.6, DEV-2).
 * Names categories only. An empty approval restores nothing.
 */
export interface RestorationApproval {
  categories: string[];
  /** High-risk categories given their separate approval; each must also be in `categories`. */
  high_risk_categories: string[];
  /** Categories the user marked high-risk in this review. */
  marked_high_risk: string[];
  /** Placeholders unticked inside an approved category (token-group approval, D-95). Sent only when non-empty. */
  excluded_placeholders?: string[];
  /** Single occurrences kept as tags, by document-order index (D-126). Sent only when non-empty. */
  excluded_occurrences?: { placeholder: string; index: number }[];
}

export const EMPTY_APPROVAL: RestorationApproval = {
  categories: [],
  high_risk_categories: [],
  marked_high_risk: [],
};

/** One proposed substitution. The value is masked: first character plus length only (D-85). */
export interface PreviewItem {
  placeholder: string;
  status: PlaceholderStatus;
  expected_occurrences: number;
  actual_occurrences: number;
  masked_value: string;
  value_length: number;
  /** Returned-document text around the tag (bounded). */
  excerpts: string[];
}

export interface PreviewGroup {
  category: string;
  high_risk: boolean;
  /** False for a category never restored, such as credentials (D-95). Absent means eligible. */
  eligible?: boolean;
  placeholders: PreviewItem[];
}

export interface RehydrationPreview {
  groups: PreviewGroup[];
  reconciliation: ReconciliationReport;
}

export interface PreviewResponse {
  preview: RehydrationPreview;
}
