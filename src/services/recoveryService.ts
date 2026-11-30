/** Recovery service: creating a container and restoring (PRD section 7). */

import { open as openDialog } from "@tauri-apps/plugin-dialog";

import { call } from "./tauriClient";
import type { RestoreRequest, RestoreResponse } from "../types/recovery";

/**
 * Show the native file picker for a `.rcpt` recovery container.
 *
 * Restoring needs three paths (UI spec `RecoveryApi.restore`), and asking a
 * user to type one is how the reported `PATH_NOT_PERMITTED` happened: a typed
 * relative name is resolved against the application's working directory, not
 * the folder the file is in. The picker returns an absolute path.
 */
export async function pickRecoveryFile(): Promise<string | null> {
  const selected = await openDialog({
    multiple: false,
    directory: false,
    title: "Select the recovery file",
    filters: [
      // `.rcpt` is what the backend writes. `.redactify` is still offered for
      // containers saved under the old default name by earlier builds.
      { name: "Redactify recovery file (.rcpt)", extensions: ["rcpt", "redactify"] },
      { name: "All files", extensions: ["*"] },
    ],
  });

  if (selected === null) return null;
  return Array.isArray(selected) ? (selected[0] ?? null) : selected;
}

/**
 * Create a recovery container for an already-redacted document.
 *
 * The password is passed straight to Rust and is never stored in frontend
 * state, never written to local storage and never logged (TRD section 13.3).
 */
export function createRecoveryFile(
  redactedPath: string,
  recoveryPath: string,
  password: string,
): Promise<string> {
  return call<string>("create_recovery_file", {
    redactedPath,
    recoveryPath,
    password,
  });
}

/**
 * Write a format 4 copy of a recovery container (TRD 1.4 section 48.5.5).
 *
 * Never in place: `outputPath` must be a new file, and the original is kept.
 * Refused with `COMMAND_NOT_PERMITTED` while the format 4 writer is disabled
 * (RFV-07); check {@link isRecoveryV4WriterEnabled} first.
 */
export function upgradeRecoveryFile(
  recoveryPath: string,
  outputPath: string,
  password: string,
): Promise<string> {
  return call<string>("upgrade_recovery_file", { recoveryPath, outputPath, password });
}

/**
 * Whether this build writes recovery format 4 (RFV-07, owner decision D-69).
 * Read-only; false until the independent cryptographic review is recorded.
 */
export function isRecoveryV4WriterEnabled(): Promise<boolean> {
  return call<boolean>("recovery_v4_writer_enabled");
}

/** Result of {@link checkRestoreMatch}. */
export interface RestoreMatch {
  /** The document is the one the recovery file was made for: exact restore. */
  matches: boolean;
  /** The recovery file allows an edited document to be rehydrated. */
  rehydration_capable: boolean;
}

/**
 * Check, before restoring, whether the redacted document was edited after the
 * recovery file was made. Read-only: nothing is written. Needs the password,
 * because the document's fingerprint is stored encrypted in the container.
 */
export function checkRestoreMatch(
  redactedPath: string,
  recoveryPath: string,
  password: string,
): Promise<RestoreMatch> {
  return call<RestoreMatch>("check_restore_match", { redactedPath, recoveryPath, password });
}

/** Restore the original document from a redacted document and its container. */
export function restoreDocument(request: RestoreRequest): Promise<RestoreResponse> {
  return call<RestoreResponse>("restore_document", { request });
}
