/**
 * AI-assisted reconciliation and restoration service
 * (PRD FR-021 to FR-025; TRD 1.3 sections 44-46).
 *
 * Like every service here, it only forwards to Rust: reconciliation and
 * restoration decisions are validated by the backend against the decrypted
 * mapping, and the reports that come back never contain an original value
 * (TRD 1.3 sections 41.4, 45.9, 46.4).
 */

import { open as openDialog } from "@tauri-apps/plugin-dialog";

import { call } from "./tauriClient";
import type {
  AiRestoreResponse,
  PreviewResponse,
  ReconcileResponse,
  RestorationApproval,
  RestorationDecision,
} from "../types/aiAssisted";

/**
 * Show the native file picker for a document an external AI tool returned.
 *
 * The picker is used rather than a typed path for the same reason the restore
 * dialog uses one: a typed relative name is resolved against the
 * application's working directory, and the backend then refuses it.
 */
export async function pickReturnedDocument(): Promise<string | null> {
  const selected = await openDialog({
    multiple: false,
    directory: false,
    title: "Select the document the external tool returned",
    filters: [{ name: "Documents", extensions: ["*"] }],
  });

  if (selected === null) return null;
  return Array.isArray(selected) ? (selected[0] ?? null) : selected;
}

/** Pick the `.rcpt` recovery file (same filter as strict restoration). */
export { pickRecoveryFile } from "./recoveryService";

/** Reconcile a returned document against its recovery container (PRD FR-022). */
export function reconcileDocument(
  returnedPath: string,
  recoveryPath: string,
  password: string,
): Promise<ReconcileResponse> {
  return call<ReconcileResponse>("reconcile_document", {
    request: {
      returned_path: returnedPath,
      recovery_path: recoveryPath,
      password,
    },
  });
}

/**
 * The masked approval preview for a returned document (TRD 1.4 §46.6, DEV-2).
 * Values arrive masked (first character and length only); nothing is written.
 */
export function previewRehydration(
  returnedPath: string,
  recoveryPath: string,
  password: string,
): Promise<PreviewResponse> {
  return call<PreviewResponse>("preview_rehydration", {
    request: {
      returned_path: returnedPath,
      recovery_path: recoveryPath,
      password,
    },
  });
}

/**
 * Restore approved placeholders into the returned document (PRD FR-023).
 *
 * The decisions name placeholders only: the backend resolves them against the
 * authenticated mapping, so the frontend never handles an original value.
 * `jobId` names the cancellation token, so the Cancel control reaches a
 * running restoration (TRD 1.3 ?46.4) - the same contract every other job uses.
 */
export function aiAssistedRestore(request: {
  returned_path: string;
  recovery_path: string;
  password: string;
  output_path: string;
  decisions: RestorationDecision[];
  /** Category approvals (TRD 1.4 §46.6). Required: without one nothing is restored. */
  approval: RestorationApproval;
}): Promise<AiRestoreResponse> {
  return call<AiRestoreResponse>("ai_assisted_restore", {
    request,
    jobId: newJobId(),
  });
}

/** A fresh job id, in the shape the backend's job registry expects. */
function newJobId(): string {
  const uuid = globalThis.crypto?.randomUUID;
  if (typeof uuid === "function") return uuid.call(globalThis.crypto);
  return `job-${Date.now()}-${Math.random().toString(36).slice(2)}`;
}
