/** Redaction service: scanning, applying, cancelling and saving (PRD section 8). */

import { call } from "./tauriClient";
import type {
  RedactionRequest,
  RedactionResponse,
  ScanResult,
  VerificationReport,
} from "../types/redaction";

/**
 * Scan a document and report matches without writing anything.
 *
 * This is the preview path. It is also the only way the UI learns that a rule
 * matched, because the backend does not send the matched values.
 */
export function scanDocument(path: string, jobId: string): Promise<ScanResult> {
  return call<ScanResult>("scan_document", { path, jobId });
}

/** Apply the active rules and write the redacted document. */
export function applyRedactions(
  request: RedactionRequest,
  jobId: string,
): Promise<RedactionResponse> {
  return call<RedactionResponse>("apply_redactions", { request, jobId });
}

/** Request cancellation of an in-flight job (TRD section 21). */
export function cancelJob(jobId: string): Promise<boolean> {
  return call<boolean>("cancel_job", { jobId });
}

/** Copy a redacted document to a user-chosen location. */
export function saveRedactedDocument(source: string, destination: string): Promise<string> {
  return call<string>("save_redacted_document", { source, destination });
}

/** Re-open an exported document and re-run the active rules (TRD section 57). */
export function verifyRedaction(path: string, jobId: string): Promise<VerificationReport> {
  return call<VerificationReport>("verify_redaction", { path, jobId });
}

/** Evidence for one match of the last scan (TRD 17.1, DEF-4, D-115). */
export function getMatchEvidence(
  matchId: string,
): Promise<import("../types/redaction").MatchEvidence> {
  return call("get_match_evidence", { matchId });
}
