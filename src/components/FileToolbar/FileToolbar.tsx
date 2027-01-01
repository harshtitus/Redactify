/**
 * File toolbar (PRD section 9.3, UI spec section 7).
 *
 * Open File, the current file chip, Clear File, the detected output format, a
 * status pill and the settings entry point.
 *
 * The replacement tag control is not here: the specification places it in the
 * redaction panel beside the mode it belongs to, where the choice is made.
 *
 * Clear File asks before it discards (UI spec section 36.2). A scan's matches
 * and a produced output cannot be brought back once the document is closed,
 * and a job that is still running must not be interrupted behind the user's
 * back, so the gate lives here, where the toolbar can still clear in one
 * click when there is nothing to lose.
 */

import { useState } from "react";

import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { useApplicationStore } from "../../stores/applicationStore";
import { useDocumentStore } from "../../stores/documentStore";
import { useRuleStore } from "../../stores/ruleStore";
import { chooseWorkFolder } from "../../services/documentService";
import { formatFileSize } from "../../types/document";

interface FileToolbarProps {
  /** Opens the settings dialog. */
  onOpenSettings: () => void;
  /** Opens the Draw Boxes view (D-143). Omitted: the button is not shown. */
  onDrawBoxes?: () => void;
  /** How many boxes are held for the open document. */
  regionCount?: number;
}

/** A short badge for the file chip, e.g. `PDF`. */
function formatBadge(fileType: string | null): string {
  if (fileType === null || fileType === "") return "FILE";
  return fileType.slice(0, 4).toUpperCase();
}

export function FileToolbar({
  onOpenSettings,
  onDrawBoxes,
  regionCount = 0,
}: FileToolbarProps): JSX.Element {
  const status = useApplicationStore((state) => state.status);
  const fileName = useDocumentStore((state) => state.fileName);
  const fileType = useDocumentStore((state) => state.fileType);
  const fileSize = useDocumentStore((state) => state.fileSize);
  const pageCount = useDocumentStore((state) => state.pageCount);
  const pick = useDocumentStore((state) => state.pick);
  const clear = useDocumentStore((state) => state.clear);
  const outputPath = useDocumentStore((state) => state.outputPath);

  const clearMatches = useRuleStore((state) => state.clearMatches);
  const matches = useRuleStore((state) => state.matches);

  const [confirmingClear, setConfirmingClear] = useState(false);

  // Work that clearing would destroy: the matches of the last analysis, and
  // the output that analysis produced. Neither survives the document being
  // closed, so both count as unsaved work (UI spec section 36.2).
  const hasUnsavedWork = matches.length > 0 || outputPath !== null;

  // A running job is not "unsaved work", but wiping the document out from
  // under it would leave the user with a conversion whose result they can no
  // longer see, so it triggers the same question (UI spec section 36.2).
  const jobRunning = status === "processing";

  const doClear = async (): Promise<void> => {
    await clear();
    clearMatches();
    setConfirmingClear(false);
  };

  // Only ask when there is something to lose. A confirmation with nothing at
  // stake is a click users learn to bypass, and the spec gates the discard,
  // not the button (UI spec section 36.2).
  const handleClear = (): void => {
    if (hasUnsavedWork || jobRunning) {
      setConfirmingClear(true);
      return;
    }
    void doClear();
  };

  const meta = [
    fileType === null ? null : fileType.toUpperCase(),
    fileSize > 0 ? formatFileSize(fileSize) : null,
    pageCount > 0 ? `${pageCount} ${pageCount === 1 ? "page" : "pages"}` : null,
  ]
    .filter((part): part is string => part !== null)
    .join(" • ");

  const ready = status === "ready" || status === "completed";

  return (
    <div className="toolbar panel">
      <button type="button" className="primary" onClick={() => void pick()}>
        <span aria-hidden="true">📁</span> Open File
      </button>

      <div className="file-chip">
        <span className="file-icon" aria-hidden="true">
          {formatBadge(fileType)}
        </span>
        <div>
          <div className="file-name" title={fileName ?? undefined}>
            {fileName ?? "No document open"}
          </div>
          <div className="small muted">{meta === "" ? "No file selected" : meta}</div>
        </div>
      </div>

      {/* D-179: files are opened and saved only inside this folder. */}
      <button type="button" onClick={() => void chooseWorkFolder().catch(() => undefined)}>
        <span aria-hidden="true">🗀</span> Change Folder
      </button>

      <button type="button" onClick={handleClear} disabled={fileName === null}>
        <span aria-hidden="true">✕</span> Clear File
      </button>

      {onDrawBoxes !== undefined && (fileType === "pdf" || fileType === "image") && (
        <button type="button" onClick={onDrawBoxes} disabled={status === "processing"}>
          <span aria-hidden="true">▭</span> Draw Boxes{regionCount > 0 ? ` (${regionCount})` : ""}
        </button>
      )}

      <span className="spacer" />

      <span className="toolbar__field">
        <label className="small muted" htmlFor="output-format">
          Output Format
        </label>
        {/* The output format is determined by the input document; no conversion is offered.
            The control shows the detected format for reference and is disabled until a file is loaded. */}
        <select id="output-format" value={fileType ?? ""} disabled={fileType === null}>
          <option value={fileType ?? ""}>{fileType === null ? "—" : fileType.toUpperCase()}</option>
        </select>
      </span>

      <span className={`status-ready${ready ? "" : " status-pill--error"}`}>
        <span className="dot" aria-hidden="true" />
        {ready ? "Ready" : "Attention"}
      </span>

      <button type="button" onClick={onOpenSettings}>
        <span aria-hidden="true">⚙</span> Settings
      </button>

      {confirmingClear && (
        <ConfirmDialog
          title="Unsaved redaction work"
          body="Closing will discard the current analysis and selections."
          confirmLabel="Discard"
          tone="danger"
          data-testid="confirm-clear"
          onConfirm={() => void doClear()}
          onCancel={() => setConfirmingClear(false)}
        />
      )}
    </div>
  );
}
