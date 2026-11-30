/**
 * Verification panel (TRD section 58, UI spec section 14).
 *
 * Verification is a security-sensitive stage, so it is visible before export
 * and reports on the saved output rather than on the in-memory preview.
 *
 * A check is shown as VERIFIED only when the backend actually reported on it.
 * Anything the backend does not report reads NOT INSPECTED, because claiming a
 * check passed when it never ran is exactly the failure this panel exists to
 * prevent (TRD section 57).
 */

import { verificationGate, type VerificationReport } from "../../types/redaction";

type CheckStatus = "verified" | "warning" | "failed" | "not_inspected" | "pending";

interface Check {
  label: string;
  detail?: string;
  status: CheckStatus;
}

const STATUS_LABELS: Record<CheckStatus, string> = {
  verified: "VERIFIED",
  warning: "WARNING",
  failed: "FAILED",
  not_inspected: "NOT INSPECTED",
  pending: "PENDING",
};

const STATUS_MARKS: Record<CheckStatus, string> = {
  verified: "✓",
  warning: "⚠",
  failed: "✕",
  not_inspected: "○",
  pending: "○",
};

interface VerificationPanelProps {
  report: VerificationReport | null;
  onRun: () => void;
  /** True while any operation is running. */
  busy: boolean;
  /** True when a redacted output exists and can be re-opened. */
  canRun: boolean;
}

export function VerificationPanel({
  report,
  onRun,
  busy,
  canRun,
}: VerificationPanelProps): JSX.Element {
  const checks = buildChecks(report);

  return (
    <div>
      <div className="verify-title">
        <span className="t">
          <span aria-hidden="true">☑</span> Verification
          <span
            className="info-dot"
            aria-hidden="true"
            title="Verification re-opens the saved output and re-runs the rules."
          >
            i
          </span>
        </span>
        <button type="button" onClick={onRun} disabled={!canRun || busy}>
          Run Verification
        </button>
      </div>

      <ul className="verify-list">
        {checks.map((check) => (
          <li className="verify-item" key={check.label}>
            <span className={`badge badge--${check.status.replace("_", "-")}`}>
              {STATUS_LABELS[check.status]}
            </span>
            <span className="lbl">
              <span aria-hidden="true">{STATUS_MARKS[check.status]} </span>
              {check.label}
              {check.detail !== undefined && <span className="muted"> ({check.detail})</span>}
            </span>
          </li>
        ))}
      </ul>

      {report !== null && report.warnings.length > 0 && (
        <div className="notice notice--warning" role="status">
          <strong>Warnings</strong>
          <ul>
            {/*
              `warning` is a coded object, not a string. Rendering it directly
              throws "Objects are not valid as a React child", which unmounts
              the whole tree and leaves the window blank, so only its message
              (the sentence for the user) is rendered.
            */}
            {report.warnings.map((warning, index) => (
              <li key={`${warning.code}-${index}`}>{warning.message}</li>
            ))}
          </ul>
        </div>
      )}

      {report !== null && !report.passed && report.remaining_matches > 0 && (
        <p className="notice notice--error" role="alert">
          The output is not marked as sanitised. Do not distribute it until the remaining matches
          have been investigated.
        </p>
      )}

      {/*
        Uninspected content is NOT the same failure as a remaining match, and
        the two must not look alike. Nothing was found here; part of the file
        was never read. Rendering it with the failure's `alert` role and red
        styling made four harmless logo images read as a redaction failure the
        user was told to go and investigate. It stays a warning: the output is
        still not marked as fully sanitised (TRD section 57).
      */}
      {report !== null && !report.passed && report.remaining_matches === 0 && (
        <p className="notice notice--warning" role="status">
          No matched value remains, but {uninspectedParts(report)} part(s) of the file could not be
          inspected (see Warnings), so the output is not marked as fully sanitised.
        </p>
      )}

      <p className="verify-note">
        <span aria-hidden="true">⚠</span> Verification scope depends on the file format. Some
        formats may have limitations, such as embedded objects or macros.
      </p>
    </div>
  );
}

/**
 * How many parts of the output were never inspected.
 *
 * `count` is how many times the condition occurred (TRD section 58), so the
 * number of parts is the SUM of the counts, not the number of warning entries.
 * Counting entries told a document with four uninspected images that "1 part(s)"
 * could not be inspected, directly contradicting the warning printed beside it,
 * which named all four.
 */
function uninspectedParts(report: VerificationReport): number {
  return report.warnings
    .filter((warning) => warning.code === "UNSUPPORTED_OBJECT")
    .reduce((total, warning) => total + warning.count, 0);
}

function buildChecks(report: VerificationReport | null): Check[] {
  if (report === null) {
    return [
      { label: "Content scan", detail: "redacted text", status: "pending" },
      { label: "Metadata scan", status: "pending" },
      { label: "Annotations & comments", status: "not_inspected" },
      { label: "OCR scan", detail: "images and scanned pages", status: "not_inspected" },
      { label: "Residual match scan", status: "pending" },
      { label: "File integrity check", status: "pending" },
    ];
  }

  // The same verdict the Export gate uses (ActionBar), so this list cannot
  // read FAILED while the action bar offers Export for the same file. The raw
  // `passed` flag is not a verdict: the backend clears it for any document
  // holding media, because no OCR engine is bundled.
  const gate = verificationGate(report);
  const unscanned = uninspectedParts(report);

  return [
    {
      label: "Content scan",
      detail: "redacted text",
      status: report.output_reopened ? "verified" : "not_inspected",
    },
    {
      label: "Metadata scan",
      status: report.metadata_checked ? "verified" : "not_inspected",
    },
    {
      label: "Annotations & comments",
      status: report.annotations_checked ? "verified" : "not_inspected",
    },
    // The OCR row reports what the backend actually did (TRD section 58).
    // `ocr_checked` is true only when the bundled engine was available AND
    // every image member was read, so this row no longer claims NOT INSPECTED
    // for a document whose pictures really were scanned.
    {
      label: "OCR scan",
      detail: unscanned > 0 ? `${unscanned} part(s) not scanned` : "images and scanned pages",
      status: report.ocr_checked ? "verified" : unscanned > 0 ? "warning" : "not_inspected",
    },
    {
      label: "Residual match scan",
      detail: `${report.remaining_matches} remaining`,
      status: report.remaining_matches === 0 ? "verified" : "failed",
    },
    {
      label: "File integrity check",
      status: gate === "failed" ? "failed" : !report.output_reopened ? "not_inspected" : "verified",
    },
  ];
}
