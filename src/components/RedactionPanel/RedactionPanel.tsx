/**
 * Redaction and verification panel (UI spec section 12).
 *
 * The right-hand column: the redaction mode, the replacement tag and mode, the
 * output location, the recovery block and the verification checklist.
 *
 * The recovery password is collected here, because that is where the mode that
 * needs it is chosen (UI spec section 13). The value is held by `App` in React
 * state and cleared as soon as a job finishes: it is never persisted, never
 * logged, and never written to a store, which is what PRD section 13.3 requires.
 *
 * The action that consumes it is `Convert File` in the action bar, so there is
 * exactly one of it on screen.
 */

import { useState } from "react";

import * as documentService from "../../services/documentService";
import { useDocumentStore } from "../../stores/documentStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { ReplacementModeSelector } from "../ReplacementModeSelector/ReplacementModeSelector";
import { VerificationPanel } from "../VerificationPanel/VerificationPanel";
import { MIN_RECOVERY_PASSWORD_LENGTH, passwordStrength } from "../../types/recovery";
import type { VerificationReport } from "../../types/redaction";
import type { PlaceholderSummary } from "../../types/aiAssisted";

interface RedactionPanelProps {
  report: VerificationReport | null;
  onRunVerification: () => void;
  busy: boolean;
  /**
   * The placeholders an AI-assisted job generated, as frontend-safe summaries
   * (TRD 1.3 section 41.4). Empty outside the AI-assisted mode.
   */
  placeholders?: PlaceholderSummary[];
  /** True when a redacted output exists. */
  hasOutput: boolean;
  /** The recovery password, held in memory by the shell. */
  password: string;
  confirmPassword: string;
  /** Why the password cannot be used yet, or `null` when it can. */
  passwordProblem: string | null;
  /**
   * The password was used by a job and cleared. An empty field is then expected,
   * so the hint explains it instead of reporting a problem.
   */
  passwordSpent?: boolean;
  onPasswordChange: (value: string) => void;
  onConfirmPasswordChange: (value: string) => void;
}

/** Formats rated for rehydration (TRD 1.4 section 37.5, D-E, D-66). */
const RATED_FORMATS: readonly string[] = [
  "docx",
  "txt",
  "md",
  "markdown",
  "csv",
  "tsv",
  "json",
  "html",
  "htm",
  "pptx",
  "xlsx",
  "xlsm",
  "pdf",
];

export function RedactionPanel({
  report,
  onRunVerification,
  busy,
  placeholders = [],
  hasOutput,
  password,
  confirmPassword,
  passwordProblem,
  passwordSpent = false,
  onPasswordChange,
  onConfirmPasswordChange,
}: RedactionPanelProps): JSX.Element {
  const mode = useSettingsStore((state) => state.mode);
  const setMode = useSettingsStore((state) => state.setMode);
  const replacementTag = useSettingsStore((state) => state.replacementTag);
  const setReplacementTag = useSettingsStore((state) => state.setReplacementTag);
  const replacementMode = useSettingsStore((state) => state.replacementMode);
  const outputDirectory = useSettingsStore((state) => state.outputDirectory);
  const setOutputDirectory = useSettingsStore((state) => state.setOutputDirectory);

  const outputPath = useDocumentStore((state) => state.outputPath);
  const fileType = useDocumentStore((state) => state.fileType);

  const [showPassword, setShowPassword] = useState(false);

  // A reversible job writes an encrypted recovery container.
  // When the replacement mode is `labelled`, the container supports rehydration
  // (restoring approved values into an AI-modified document). Fixed and blank
  // reversible jobs restore strictly only (exact hash match required).
  const reversible = mode !== "irreversible";
  // A problem to correct: not when the field is empty only because a job used the password.
  const showProblem = reversible && passwordProblem !== null && !passwordSpent;
  // D-66 (DEV-23, D-104): rehydration also needs a rated format. The backend
  // decides at redaction (D-103); the panel says so before the job runs.
  const formatRated =
    fileType === null || fileType === "" || RATED_FORMATS.includes(fileType.toLowerCase());
  const labelledReversible = reversible && replacementMode.kind === "labelled";
  const rehydrationCapable = labelledReversible && formatRated;
  // D-141: a standalone image cannot be restored; the backend refuses the job.
  const isImage = fileType === "image";

  // The tag field only means anything in `fixed` mode: a labelled tag is built
  // from the rule's label and the prefix, and a blank replacement is a run of
  // spaces. Leaving it editable made it look as though it applied.
  const tagIsUsed = replacementMode.kind === "fixed";

  // A fixed or labelled tag has a different length to the value it replaces, so
  // a PDF line's geometry changes (TRD section 27.1). The panel must say so
  // before the job runs, not only in the report afterwards.
  const changesLayout =
    (fileType ?? "").toLowerCase() === "pdf" && replacementMode.kind !== "blank";

  const browse = async (): Promise<void> => {
    const chosen = await documentService.pickOutputDirectory();
    if (chosen !== null) setOutputDirectory(chosen);
  };

  return (
    <>
      <h2 className="col-title" id="redaction-heading">
        <span aria-hidden="true">🛡</span> Redaction &amp; Verification
      </h2>

      <div>
        <div className="field-label">
          Redaction Mode
          <span
            className="info-dot"
            aria-hidden="true"
            title="Irreversible removes the values for good; reversible writes an encrypted recovery file."
          >
            i
          </span>
        </div>

        <div className="mode-cards">
          <button
            type="button"
            className={`mode-card${!reversible ? " mode-card--selected" : ""}`}
            aria-pressed={mode === "irreversible"}
            onClick={() => setMode("irreversible")}
          >
            <span className="mt">
              <span aria-hidden="true">🛡</span> Irreversible Sanitisation
            </span>
            <span className="md">
              Permanently removes sensitive content. No recovery file is created.
            </span>
          </button>

          <button
            type="button"
            className={`mode-card${mode === "reversible" ? " mode-card--selected" : ""}`}
            aria-pressed={mode === "reversible"}
            onClick={() => setMode("reversible")}
          >
            <span className="mt">
              <span aria-hidden="true">🔒</span> Reversible + Encrypted Recovery
            </span>
            <span className="md">
              Creates an encrypted recovery file containing the information required to restore the
              original.{" "}
              {rehydrationCapable
                ? "Labelled tags enable AI rehydration."
                : "Fixed/blank tags: exact restore only."}
            </span>
          </button>
        </div>
      </div>

      {reversible && isImage && (
        <div className="notice notice--warning" role="alert">
          Reversible redaction is not available for images: an image cannot be restored. Choose{" "}
          <strong>Irreversible Sanitisation</strong> to convert it.
        </div>
      )}

      {rehydrationCapable && (
        <div className="notice" role="note">
          <strong>Rehydration workflow.</strong> After converting, give the sanitised document to
          your external AI tool yourself. Redactify never sends documents anywhere, and you are
          responsible for that service&apos;s data handling terms. When the tool returns the
          document, use <em>Restore</em> in the action bar to reconcile its placeholders and restore
          the values you approve. A recovery file with the placeholder mapping is written beside the
          sanitised document.
        </div>
      )}

      {reversible && !isImage && !labelledReversible && (
        <div className="notice notice--warning" role="status">
          Rehydration requires <strong>labelled</strong> replacement mode. With fixed or blank tags,
          only exact restore (hash match) is available.
        </div>
      )}

      {labelledReversible && !isImage && !formatRated && (
        <div className="notice notice--warning" role="status">
          This document&apos;s format ({fileType?.toUpperCase()}) is not rated for rehydration, so
          AI rehydration is unavailable: only exact restore (hash match) works. Rehydration is rated
          for DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX and XLSX.
        </div>
      )}

      {placeholders.length > 0 && (
        <section aria-label="Placeholders generated">
          <div className="field-label">Placeholders generated</div>
          <ul className="placeholder-list">
            {placeholders.map((summary) => (
              <li key={summary.placeholder}>
                <code>{summary.placeholder}</code> ? {summary.category}, {summary.occurrence_count}{" "}
                occurrence(s)
              </li>
            ))}
          </ul>
        </section>
      )}

      <div>
        <label className="field-label" htmlFor="replacement-tag-input">
          Replacement Tag
          <span
            className="info-dot"
            aria-hidden="true"
            title="Written in place of each detected value."
          >
            i
          </span>
        </label>
        <input
          id="replacement-tag-input"
          className="field-input"
          type="text"
          value={replacementTag}
          autoComplete="off"
          spellCheck={false}
          disabled={!tagIsUsed}
          onChange={(event) => setReplacementTag(event.target.value)}
        />
        <div className="hint">
          {replacementMode.kind === "fixed"
            ? "Text written in place of detected sensitive information."
            : replacementMode.kind === "labelled"
              ? "Not used in labelled mode: each tag is built from the rule's label and the tag prefix."
              : "Not used in blank mode: each matched character becomes a space."}
        </div>
      </div>

      <ReplacementModeSelector />

      {changesLayout && (
        <p className="notice notice--warning" role="status">
          This PDF is rewritten in place, so a line that had a value replaced will change its
          spacing or font size. The verification report lists every line affected. If the line
          filled the full text width, the gap left at its end can still hint at how long the value
          was.
        </p>
      )}

      <div>
        <div className="field-label">
          Output Location
          <span
            className="info-dot"
            aria-hidden="true"
            title="A default folder for redacted output. Each job still asks for a destination."
          >
            i
          </span>
        </div>
        <div className="output-row">
          <input
            className="field-input"
            type="text"
            readOnly
            value={outputDirectory ?? outputPath ?? "Chosen with the save dialog"}
            aria-label="Output location"
          />
          <button type="button" onClick={() => void browse()}>
            Browse
          </button>
        </div>
        <div className="hint">
          Nothing is written without a destination you name. The source file is never modified.
        </div>
      </div>

      <div className="recovery-block">
        <div className="recovery-title">
          ▾ Recovery &amp; Password <span className="muted">(Reversible Mode Only)</span>
        </div>

        {/* Enabled only in reversible mode: an irreversible job writes no
            container, so a password would have nothing to protect. */}
        <label className="visually-hidden" htmlFor="recovery-password">
          Recovery password
        </label>
        <input
          id="recovery-password"
          className="field-input"
          type={showPassword ? "text" : "password"}
          value={password}
          placeholder="Recovery password"
          autoComplete="new-password"
          disabled={!reversible}
          aria-invalid={showProblem}
          aria-describedby="recovery-password-hint"
          onChange={(event) => onPasswordChange(event.target.value)}
        />

        <label className="visually-hidden" htmlFor="recovery-confirm">
          Confirm recovery password
        </label>
        <input
          id="recovery-confirm"
          className="field-input"
          type={showPassword ? "text" : "password"}
          value={confirmPassword}
          placeholder="Confirm password"
          autoComplete="new-password"
          disabled={!reversible}
          aria-invalid={showProblem}
          aria-describedby="recovery-password-hint"
          onChange={(event) => onConfirmPasswordChange(event.target.value)}
        />

        <label className="recovery-toggle" htmlFor="recovery-show">
          <input
            id="recovery-show"
            type="checkbox"
            className="switch"
            checked={showPassword}
            disabled={!reversible}
            onChange={(event) => setShowPassword(event.target.checked)}
          />
          Show password
        </label>

        <div
          id="recovery-password-hint"
          className={`hint${showProblem ? " hint--problem" : ""}`}
          role={showProblem ? "alert" : undefined}
        >
          {!reversible
            ? "Select Reversible + Encrypted Recovery to enter a password."
            : passwordProblem !== null && passwordSpent
              ? "The recovery password was cleared after the job. Enter a password again to convert another time."
              : passwordProblem !== null
                ? passwordProblem
                : `At least ${MIN_RECOVERY_PASSWORD_LENGTH} characters. Strength: ${passwordStrength(password)}.`}
        </div>

        <div className="hint">
          Losing this password makes recovery permanently impossible: it is never stored, never sent
          anywhere, and cannot be reset.
        </div>

        <div className="hint">
          A container is written beside the redacted document. Use{" "}
          <strong>Save Recovery File</strong> in the action bar to write another copy somewhere
          else, with its own password.
        </div>
      </div>

      <VerificationPanel report={report} onRun={onRunVerification} busy={busy} canRun={hasOutput} />
    </>
  );
}
