/**
 * Confirmation dialog for destructive operations (UI spec section 36).
 *
 * One shared primitive for every "are you sure" gate — an irreversible
 * conversion, discarding unsaved work — so every gate gets the same
 * behaviour:
 *
 * - Escape and a backdrop click cancel;
 * - focus starts on the safe action, so Enter alone never confirms;
 * - focus returns to the element that had it when the dialog opened.
 *
 * The dialog itself is only the question. The caller decides what counts as
 * destructive and what happens on Continue.
 */

import { useEffect, useId, useRef } from "react";

interface ConfirmDialogProps {
  /** The question, e.g. "Permanently remove sensitive information?" */
  title: string;
  /** The consequence, in full sentences the user can act on. */
  body: string;
  /** The label of the action that proceeds, e.g. "Continue" or "Discard". */
  confirmLabel: string;
  /** The label of the safe action. */
  cancelLabel?: string;
  /**
   * Visual weight of the confirming action. "danger" for actions that
   * destroy data, "primary" for everything else.
   */
  tone?: "primary" | "danger";
  onConfirm: () => void;
  onCancel: () => void;
  /** Test hook for the dialog root. */
  "data-testid"?: string;
}

export function ConfirmDialog({
  title,
  body,
  confirmLabel,
  cancelLabel = "Cancel",
  tone = "primary",
  onConfirm,
  onCancel,
  "data-testid": dataTestId,
}: ConfirmDialogProps): JSX.Element {
  const titleId = useId();
  const cancelRef = useRef<HTMLButtonElement | null>(null);
  const restoreFocus = useRef<Element | null>(null);

  // Focus starts on the safe action, so a reflexive Enter press cancels
  // rather than confirming a destructive step.
  useEffect(() => {
    restoreFocus.current = document.activeElement;
    cancelRef.current?.focus();
    return () => {
      // Hand focus back, or a keyboard user is dropped at the top of the
      // document after every confirmation.
      (restoreFocus.current as HTMLElement | null)?.focus?.();
    };
  }, []);

  // Escape cancels. The listener lives on the document because the dialog is
  // modal: whatever has focus, Escape must mean "do not proceed".
  useEffect(() => {
    const onKey = (event: KeyboardEvent): void => {
      if (event.key === "Escape") onCancel();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onCancel]);

  return (
    <div className="dialog-backdrop" role="presentation" onClick={onCancel}>
      <div
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-testid={dataTestId}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="dialog__header" id={titleId}>
          {title}
        </div>
        <div className="dialog__body">
          <p>{body}</p>
        </div>
        <div className="dialog__footer">
          <button type="button" ref={cancelRef} onClick={onCancel}>
            {cancelLabel}
          </button>
          <button
            type="button"
            className={tone === "danger" ? "danger" : "primary"}
            onClick={onConfirm}
          >
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
