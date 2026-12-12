/**
 * Bottom action bar (UI spec section 15).
 *
 * The primary actions, the irreversible-mode warning beside the destructive
 * action it applies to, and the progress block while a job is running.
 *
 * The progress bar is indeterminate until the backend reports segment counts
 * (D-123); it never shows a percentage the backend did not send.
 */

import { percentDone, useJobProgress } from "../../services/jobService";
import { useApplicationStore } from "../../stores/applicationStore";
import { useSettingsStore } from "../../stores/settingsStore";

import type { VerificationGate } from "../../types/redaction";

/**
 * How each verdict is shown beside the actions it gates (UI spec section 14).
 *
 * The classes reuse the existing badge palette: green for VERIFIED, amber for
 * VERIFIED_WITH_WARNINGS, red for FAILED.
 */
const VERDICT_BADGES = {
  verified: { label: "VERIFIED", className: "badge badge--verified" },
  verified_with_warnings: {
    label: "VERIFIED_WITH_WARNINGS",
    className: "badge badge--warning",
  },
  failed: { label: "FAILED", className: "badge badge--failed" },
} as const;

interface ActionBarProps {
  onAnalyse: () => void;
  onConvert: () => void;
  onExport: () => void;
  onSaveRecovery: () => void;
  onVerify: () => void;
  /** Callback to set the recovery dialog mode (restore/create/upgrade). */
  setDialog: (mode: "restore" | "create" | "upgrade" | null) => void;
  /**
   * Whether this build writes recovery format 4, so the upgrade action can
   * succeed (RFV-07). Defaults to false: the button stays disabled.
   */
  canUpgradeRecovery?: boolean;
  /** Enables the Analyse Document button. */
  canAnalyse: boolean;
  /** Enables the Convert File button. */
  canConvert: boolean;
  /**
   * Why Convert is unavailable, when the reason is something the user can fix.
   *
   * A disabled button with no explanation is the failure this replaces: the
   * reversible path used to send no password, fail, and report only that
   * encryption had failed.
   */
  convertBlockedReason?: string | null;
  hasOutput: boolean;
  /**
   * The aggregate verification verdict for the current output (UI spec
   * section 14). Export stays blocked while it is FAILED or NOT RUN;
   * VERIFIED_WITH_WARNINGS does not block, the warnings are what the user
   * should read first. Defaults to NOT RUN so a caller that omits it fails
   * closed, not open.
   */
  verificationGate?: VerificationGate;
  busy: boolean;
  onCancel: () => void;
  jobId: string | null;
  elapsedSeconds: number;
}

/**
 * Why Export is unavailable, or `null` when it is available.
 *
 * Export is gated on the verification verdict (UI spec section 15), which is
 * invisible if the control just greys out. A disabled button that does not say
 * why leaves the user guessing whether something is broken (Nielsen heuristic 1,
 * visibility of system status).
 */
export function exportBlockedReason(
  hasOutput: boolean,
  busy: boolean,
  gate: VerificationGate,
): string | null {
  if (busy) return "Export is unavailable while a job is running.";
  if (!hasOutput) return "Export is available after you convert a document.";
  if (gate === "failed") {
    return "Verification failed, so Export is blocked. Review the verification report.";
  }
  if (gate === "not_run") return "Run Verify Redaction before exporting.";
  return null;
}

/** Why Verify Redaction is unavailable, or `null` when it is available. */
export function verifyBlockedReason(hasOutput: boolean, busy: boolean): string | null {
  if (busy) return "Verification is unavailable while a job is running.";
  if (!hasOutput) return "Verify Redaction is available after you convert a document.";
  return null;
}

function formatElapsed(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return `${String(minutes).padStart(2, "0")}:${String(rest).padStart(2, "0")}`;
}

export function ActionBar({
  onAnalyse,
  onConvert,
  onExport,
  onSaveRecovery,
  onVerify,
  onCancel,
  setDialog,
  canAnalyse,
  canConvert,
  convertBlockedReason = null,
  hasOutput,
  canUpgradeRecovery = false,
  verificationGate = "not_run",
  busy,
  jobId,
  elapsedSeconds,
}: ActionBarProps): JSX.Element {
  const status = useApplicationStore((state) => state.status);
  const progress = useJobProgress(jobId);
  const percent = percentDone(progress);
  const mode = useSettingsStore((state) => state.mode);
  const replacementMode = useSettingsStore((state) => state.replacementMode);

  // Irreversible redaction keeps no way back, and the requirements are explicit
  // that the interface must say so rather than leaving the user to infer it
  // (TRD section 37). The warning sits next to the action it applies to, and is
  // announced to assistive technology rather than only shown visually.
  const irreversible = mode === "irreversible";

  // Labelled mode still cannot be reversed, but the labels are new information
  // a reader can see, so the warning says what they do and do not reveal. A
  // user who assumed `[RDT-SSN-0001]` was reversible would be wrong.
  //
  // The wording does not claim every tag names a kind: a rule with no label
  // writes the plain tag, so "the labels show what kind of value was removed"
  // overstated what a reader learns.
  const labelled = replacementMode.kind === "labelled";
  const warningText =
    irreversible && labelled
      ? "This operation cannot be reversed. A label names the kind of value a rule matched, but the value itself is not recoverable."
      : "This operation cannot be reversed.";

  const exportReason = exportBlockedReason(hasOutput, busy, verificationGate);
  const verifyReason = verifyBlockedReason(hasOutput, busy || status === "processing");
  // The reason is always on the button (hover and assistive technology). It is
  // also written out beside the bar once there is an output, which is when a
  // user is waiting on Export and nothing else explains why it is greyed out.
  const showExportHint = exportReason !== null && hasOutput && !busy;

  return (
    <div className="action-bar panel">
      <button type="button" onClick={onAnalyse} disabled={!canAnalyse || busy}>
        <span aria-hidden="true">🔍</span> Analyse Document
      </button>

      <button type="button" className="primary" onClick={onConvert} disabled={!canConvert}>
        <span aria-hidden="true">🛡</span> Convert File
      </button>

      <button
        type="button"
        onClick={onExport}
        disabled={
          !hasOutput || busy || verificationGate === "failed" || verificationGate === "not_run"
        }
        title={exportReason ?? "Save a copy of the verified, redacted output."}
        aria-describedby={showExportHint ? "export-blocked-hint" : undefined}
      >
        <span aria-hidden="true">⬇</span> Export
      </button>

      {verificationGate !== "not_run" && (
        <span
          className={VERDICT_BADGES[verificationGate].className}
          role="status"
          data-testid="verification-status"
        >
          {VERDICT_BADGES[verificationGate].label}
        </span>
      )}

      <button type="button" onClick={onSaveRecovery} disabled={!hasOutput || busy}>
        Save Recovery File
      </button>

      <button
        type="button"
        onClick={() => setDialog("restore")}
        disabled={busy}
        title="Restore the document from its recovery container or reconcile an AI-assisted document (FR-021 to FR-025)."
      >
        Document Restoration
      </button>

      {/*
        TRD 1.4 section 48.5.5 (D-70): upgrading a recovery file is an explicit
        action. Disabled, with the reason, while this build does not write
        format 4 (RFV-07), rather than offering a button that always fails.
      */}
      <button
        type="button"
        onClick={() => setDialog("upgrade")}
        disabled={busy || !canUpgradeRecovery}
        title={
          canUpgradeRecovery
            ? "Write a new format 4 copy of a recovery file. The original is kept."
            : "Not available yet: the hardened recovery format 4 is enabled after its independent security review."
        }
      >
        Upgrade Recovery File
      </button>

      <button
        type="button"
        onClick={onVerify}
        disabled={!hasOutput || busy || status === "processing"}
        title={verifyReason ?? "Re-open the output and confirm no matched value remains."}
      >
        Verify Redaction
      </button>

      {showExportHint && (
        <span
          className="action-hint"
          id="export-blocked-hint"
          data-testid="export-blocked"
          role="note"
        >
          {exportReason}
        </span>
      )}

      {convertBlockedReason !== null && convertBlockedReason !== undefined && (
        <span className="footer__warning" data-testid="convert-blocked" role="note">
          {convertBlockedReason}
        </span>
      )}

      {irreversible && (
        <span className="footer__warning" data-testid="irreversible-warning" role="note">
          {warningText}
        </span>
      )}

      {busy && (
        <div className="progress-wrap" role="status" aria-live="polite">
          <div className="spinner" aria-hidden="true" />
          <div className="progress-text">
            <div className="l1">Processing…</div>
            {jobId !== null && <div className="l2">Job ID: {jobId}</div>}
            {percent !== null && progress !== null && (
              <div className="l2" data-testid="job-progress">
                {percent}% ({progress.done} of {progress.total} parts)
              </div>
            )}
            <div
              className="progress-bar-track"
              role="progressbar"
              aria-label="Job progress"
              {...(percent === null
                ? { "aria-valuetext": "In progress" }
                : { "aria-valuenow": percent, "aria-valuemin": 0, "aria-valuemax": 100 })}
            >
              <div
                className={
                  percent === null
                    ? "progress-bar-fill progress-bar-fill--indeterminate"
                    : "progress-bar-fill"
                }
                style={percent === null ? undefined : { width: `${percent}%` }}
              />
            </div>
          </div>
          <span className="small muted">Elapsed: {formatElapsed(elapsedSeconds)}</span>
          <button
            type="button"
            className="danger"
            onClick={onCancel}
            disabled={jobId === null}
            title={jobId === null ? "No cancellable job is running." : "Request cancellation."}
          >
            <span aria-hidden="true">✕</span> Cancel
          </button>
        </div>
      )}
    </div>
  );
}
