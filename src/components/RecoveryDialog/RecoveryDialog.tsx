/**
 * Recovery dialog (PRD section 7.4, section 9.7).
 *
 * Two modes: create a recovery file for a redacted document, or restore an
 * original from a redacted document and its container.
 *
 * The password lives in this component's local state for the duration of the
 * request and is then cleared. It is never written to a store, to local
 * storage, or to a log (PRD section 10.5, TRD section 13.3).
 */

import { useEffect, useState, type FormEvent } from "react";

import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import { DialogErrorNotice, toDialogError, type DialogError } from "../dialogs/DialogErrorNotice";
import { chooseSaveLocation, pickDocument } from "../../services/documentService";
import { reconcileDocument } from "../../services/aiAssistedService";
import { useModalBehaviour } from "../dialogs/useModalBehaviour";
import * as recoveryService from "../../services/recoveryService";
import { besideDocument, fileTypeOf, savePathProblem } from "../../services/savePath";
import { useDocumentStore } from "../../stores/documentStore";
import {
  MIN_RECOVERY_PASSWORD_LENGTH,
  RECOVERY_SUFFIX,
  describeParts,
  recoveryPasswordProblem,
} from "../../types/recovery";

/**
 * `upgrade` writes a format 4 copy of an existing container (TRD 1.4 section
 * 48.5.5, owner decision D-70): an explicit action, never in place.
 */
export type RecoveryMode = "create" | "restore" | "upgrade";

interface RecoveryDialogProps {
  mode: RecoveryMode;
  onClose: () => void;
  /**
   * Used only when a rehydration finds placeholders that need the user's
   * decision (altered or ambiguous, TRD 1.3 section 46.4): the AI-assisted
   * window opens with the paths and password filled in so they can decide.
   * Everything else is restored in this window by the one "Restore Document"
   * press (see `submit`).
   */
  onRehydrate?: (
    redactedPath: string,
    recoveryPath: string,
    restoredPath: string,
    password: string,
  ) => void;
}

export function RecoveryDialog({ mode, onClose, onRehydrate }: RecoveryDialogProps): JSX.Element {
  const modal = useModalBehaviour(onClose);
  const outputPath = useDocumentStore((state) => state.outputPath);
  // Errors from this dialog are shown inside it, beneath its buttons, where
  // the user is looking -- not in the main window's banner behind it.
  const [dialogError, setDialogError] = useState<DialogError | null>(null);

  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [containerPath, setContainerPath] = useState(
    outputPath === null ? "" : `${outputPath}${RECOVERY_SUFFIX}`,
  );
  const [restoreRedacted, setRestoreRedacted] = useState(outputPath ?? "");
  const [restoreContainer, setRestoreContainer] = useState("");
  const [restoreTarget, setRestoreTarget] = useState("");
  const [upgradeTarget, setUpgradeTarget] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  // Whether the named document is still the one the recovery file was made
  // for. Checked as soon as both files and the password are given, so the user
  // is told the document was edited BEFORE pressing Restore Document. The
  // fingerprint is encrypted in the container, so the password is needed.
  const [match, setMatch] = useState<recoveryService.RestoreMatch | null>(null);

  // Another document or recovery file: the earlier answer no longer applies.
  useEffect(() => {
    setMatch(null);
  }, [restoreRedacted, restoreContainer]);

  useEffect(() => {
    if (mode !== "restore") return;
    // An empty field (the password is cleared after a restore) keeps the
    // answer already shown rather than withdrawing it.
    if (restoreRedacted === "" || restoreContainer === "" || password === "") return;
    let current = true;
    // A short pause, so the check (a key derivation) does not run per keystroke.
    const timer = setTimeout(() => {
      recoveryService
        .checkRestoreMatch(restoreRedacted, restoreContainer, password)
        .then((answer) => {
          if (current) setMatch(answer);
        })
        .catch(() => {
          // A password still being typed fails to unlock the file; that is not
          // an error to show. Restore Document reports any real failure.
        });
    }, 500);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [mode, restoreRedacted, restoreContainer, password]);

  /**
   * A destination the user typed whose file type is not what the field wants,
   * held until they confirm it (see `services/savePath.ts`).
   */
  const [pendingSave, setPendingSave] = useState<{
    target: "restore" | "container" | "upgrade";
    path: string;
    message: string;
  } | null>(null);

  // Creating a container applies the length floor; opening one does not, or a
  // container written before the policy existed could never be restored.
  const createProblem = mode === "create" ? recoveryPasswordProblem(password, confirm) : null;

  // Restoration needs all three paths the UI spec names
  // (`restore(recoveryPath, redactedPath, outputPath, password)`). The redacted
  // document used to be taken silently from whatever was open, so a user who
  // had the original on screen asked to restore the original into itself -- and
  // the integrity check then refused it. Every path is now named explicitly.
  const pathsChosen = restoreRedacted !== "" && restoreContainer !== "" && restoreTarget !== "";

  // A typed name with no file type is caught here rather than at the backend, so
  // the warning lands in this window and the button stays greyed out until the
  // user adds a type. A mismatch is deliberately not blocked: the bytes keep the
  // document's real format whatever the name says.
  const redactedType = fileTypeOf(restoreRedacted);
  const targetProblem =
    restoreTarget.trim() === "" ? null : savePathProblem(restoreTarget, redactedType);
  const containerProblem =
    restoreContainer.trim() === "" ? null : savePathProblem(restoreContainer, "rcpt");
  const targetMissingType = targetProblem?.kind === "missing-type";
  const containerMissingType = containerProblem?.kind === "missing-type";

  // An upgrade needs the source container, a NEW destination and the password.
  // The destination may not be the source: the original is always kept.
  const upgradeReady =
    password !== "" &&
    restoreContainer !== "" &&
    upgradeTarget.trim() !== "" &&
    upgradeTarget !== restoreContainer;

  const canSubmit =
    mode === "create"
      ? createProblem === null
      : mode === "upgrade"
        ? upgradeReady
        : password !== "" && pathsChosen && !targetMissingType && !containerMissingType;

  const browseRedacted = async (): Promise<void> => {
    const chosen = await pickDocument();
    if (chosen !== null) setRestoreRedacted(chosen);
  };

  const browseContainer = async (): Promise<void> => {
    const chosen = await recoveryService.pickRecoveryFile();
    if (chosen !== null) setRestoreContainer(chosen);
  };

  const browseTarget = async (): Promise<void> => {
    // The restored document is rebuilt in the redacted document's own format,
    // so that is the type the destination should carry. The old hardcoded
    // "pdf" offered a `.pdf` filter for a DOCX restore.
    const expected = fileTypeOf(restoreRedacted);
    const choice = await chooseSaveLocation(
      besideDocument(restoreRedacted, expected === "" ? "restored.pdf" : `restored.${expected}`),
      expected,
    );

    if (choice.kind === "cancelled") return;
    if (choice.kind === "missing-type") {
      // Accepted into the field so the warning shows in this window and the
      // button greys out; nothing is written until the user adds a type.
      setRestoreTarget(choice.path);
      return;
    }
    if (choice.kind === "type-mismatch") {
      setPendingSave({ target: "restore", path: choice.path, message: choice.message });
      return;
    }
    setRestoreTarget(choice.path);
  };

  const browseContainerDestination = async (): Promise<void> => {
    const choice = await chooseSaveLocation(
      containerPath === "" ? `recovery${RECOVERY_SUFFIX}` : containerPath,
      "rcpt",
    );

    if (choice.kind === "cancelled") return;
    if (choice.kind === "missing-type") {
      setDialogError({ code: "MISSING_FILE_TYPE", message: choice.message });
      return;
    }
    if (choice.kind === "type-mismatch") {
      setPendingSave({ target: "container", path: choice.path, message: choice.message });
      return;
    }
    setContainerPath(choice.path);
  };

  const browseUpgradeTarget = async (): Promise<void> => {
    const choice = await chooseSaveLocation(`upgraded${RECOVERY_SUFFIX}`, "rcpt");
    if (choice.kind === "cancelled") return;
    if (choice.kind === "missing-type") {
      setUpgradeTarget(choice.path);
      return;
    }
    if (choice.kind === "type-mismatch") {
      setPendingSave({ target: "upgrade", path: choice.path, message: choice.message });
      return;
    }
    setUpgradeTarget(choice.path);
  };

  /**
   * The "Save anyway" action on a file-type mismatch.
   *
   * The user has been told that the name is not the kind of file the field
   * wants and has chosen to keep it.
   */
  const acceptMismatchedPath = (): void => {
    const pending = pendingSave;
    setPendingSave(null);
    if (pending === null) return;

    if (pending.target === "restore") {
      setRestoreTarget(pending.path);
      return;
    }
    if (pending.target === "upgrade") {
      setUpgradeTarget(pending.path);
      return;
    }
    setContainerPath(pending.path);
  };

  const submit = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    if (!canSubmit) return;

    setBusy(true);
    setResult(null);
    setDialogError(null);

    try {
      if (mode === "create") {
        if (outputPath === null) return;
        const written = await recoveryService.createRecoveryFile(
          outputPath,
          containerPath,
          password,
        );
        setResult(`Recovery file written to ${written}`);
      } else if (mode === "upgrade") {
        const written = await recoveryService.upgradeRecoveryFile(
          restoreContainer,
          upgradeTarget,
          password,
        );
        setResult(`Upgraded recovery file written to ${written}. The original was kept.`);
        // The password has been used; drop it rather than leave it in memory.
        setPassword("");
      } else {
        await restoreOrRehydrate();
      }
    } catch (error) {
      setDialogError(toDialogError(error));
    } finally {
      setBusy(false);
    }
  };

  /**
   * One press of "Restore Document", whatever happened to the document.
   *
   * The exact restore runs first. A document edited after redaction (by an
   * external AI tool, say) is refused by it with RECOVERY_HASH_MISMATCH, and is
   * then handed to the rehydration review window (TRD 1.4 sections 44.2.1 and
   * 46.6, DEV-2): the user approves categories against a masked preview, and
   * nothing is restored until they do.
   *
   * Altered or ambiguous placeholders need the user's decision (TRD 1.3 section
   * 46.4), so that case opens the AI-assisted window for review instead of
   * guessing. A container that was not made for rehydration cannot be used
   * this way, and the original refusal is what the user sees.
   */
  async function restoreOrRehydrate(): Promise<void> {
    try {
      const response = await recoveryService.restoreDocument({
        redacted_path: restoreRedacted,
        recovery_path: restoreContainer,
        password,
        output_path: restoreTarget,
      });
      const extra = describeParts(response.parts);
      // Unchanged wording when there is nothing beyond the text values.
      setResult(
        `Restored ${response.restored_count} value(s) to ${response.output_path}` +
          (extra === "" ? "" : `.${extra}`),
      );
      setPassword("");
      return;
    } catch (error) {
      if ((error as { code?: string }).code !== "RECOVERY_HASH_MISMATCH") throw error;
      const refusal = error;

      let reconciled;
      try {
        reconciled = (await reconcileDocument(restoreRedacted, restoreContainer, password)).report;
      } catch (rehydrateError) {
        // Not a rehydration container: the exact refusal is the honest answer.
        if ((rehydrateError as { code?: string }).code === "RECOVERY_MODE_MISMATCH") {
          throw refusal;
        }
        throw rehydrateError;
      }

      // TRD 1.4 section 46.6 (DEV-2, D-85): a rehydration always goes through
      // the review window, where the user approves categories (and, for a
      // high-risk category, gives the separate approval) against a masked
      // preview. Nothing is restored from this button alone.
      void reconciled;
      if (onRehydrate === undefined) throw refusal;
      onRehydrate(restoreRedacted, restoreContainer, restoreTarget, password);
      setPassword("");
    }
  }

  const title =
    mode === "create"
      ? "Save Recovery File"
      : mode === "upgrade"
        ? "Upgrade Recovery File"
        : "Restore Document";

  return (
    <>
      {/* A sibling of this dialog, not a child: a click on the confirmation's own
        backdrop would otherwise bubble to this dialog's backdrop and close the
        whole recovery dialog. */}
      {pendingSave !== null && (
        <ConfirmDialog
          title="Save with a different file type?"
          body={pendingSave.message}
          confirmLabel="Save anyway"
          data-testid="confirm-file-type"
          onConfirm={acceptMismatchedPath}
          onCancel={() => setPendingSave(null)}
        />
      )}

      <div className="dialog-backdrop" role="presentation" onClick={onClose}>
        <div
          className="dialog"
          role="dialog"
          aria-modal="true"
          aria-labelledby="recovery-title"
          ref={modal.ref}
          tabIndex={-1}
          onKeyDown={modal.onKeyDown}
          onClick={(event) => event.stopPropagation()}
        >
          <div className="dialog__header" id="recovery-title">
            {title}
          </div>

          <form className="dialog__body" onSubmit={(event) => void submit(event)}>
            {mode === "upgrade" ? (
              <>
                <p>
                  Writes a new copy of a recovery file in the hardened format 4. The original file
                  is kept unchanged, and the new file is checked by reading it back before it is
                  saved.
                </p>

                <div className="field">
                  <label htmlFor="upgrade-source">Recovery file to upgrade</label>
                  <div className="output-row">
                    <input
                      id="upgrade-source"
                      type="text"
                      value={restoreContainer}
                      onChange={(event) => setRestoreContainer(event.target.value)}
                      required
                    />
                    <button
                      type="button"
                      aria-label="Choose the recovery file to upgrade"
                      onClick={() => void browseContainer()}
                    >
                      Browse
                    </button>
                  </div>
                </div>

                <div className="field">
                  <label htmlFor="upgrade-target">Save the upgraded file as</label>
                  <div className="output-row">
                    <input
                      id="upgrade-target"
                      type="text"
                      value={upgradeTarget}
                      onChange={(event) => setUpgradeTarget(event.target.value)}
                      required
                    />
                    <button
                      type="button"
                      aria-label="Choose where to save the upgraded recovery file"
                      onClick={() => void browseUpgradeTarget()}
                    >
                      Browse
                    </button>
                  </div>
                  {upgradeTarget !== "" && upgradeTarget === restoreContainer && (
                    <span className="field__hint field__hint--problem" role="alert">
                      Choose a different file: the original recovery file is always kept.
                    </span>
                  )}
                </div>
              </>
            ) : mode === "create" ? (
              <>
                <p>
                  The recovery file holds the original values in encrypted form, so the redacted
                  document can be restored later. Keep it separate from the redacted document. This
                  saves a copy of the recovery file the job wrote: enter the password you used for
                  the job (TRD 53, D-91).
                </p>

                <div className="field">
                  <label htmlFor="recovery-container">Recovery file</label>
                  <div className="output-row">
                    <input
                      id="recovery-container"
                      type="text"
                      value={containerPath}
                      onChange={(event) => setContainerPath(event.target.value)}
                      required
                    />
                    <button
                      type="button"
                      aria-label="Choose where to save the recovery file"
                      onClick={() => void browseContainerDestination()}
                    >
                      Browse
                    </button>
                  </div>
                </div>
              </>
            ) : (
              <>
                <p>
                  Name the redacted document, its recovery file and a destination. Restoration is
                  refused if the redacted document has changed since the recovery file was created.
                </p>

                <div className="field">
                  <label htmlFor="restore-redacted">Redacted document</label>
                  <div className="output-row">
                    <input
                      id="restore-redacted"
                      type="text"
                      value={restoreRedacted}
                      onChange={(event) => setRestoreRedacted(event.target.value)}
                      required
                    />
                    <button
                      type="button"
                      aria-label="Choose the redacted document"
                      onClick={() => void browseRedacted()}
                    >
                      Browse
                    </button>
                  </div>
                  <span className="field__hint">
                    The document the recovery file was created for, not the original.
                  </span>
                </div>

                <div className="field">
                  <label htmlFor="restore-container">Recovery file</label>
                  <div className="output-row">
                    <input
                      id="restore-container"
                      type="text"
                      value={restoreContainer}
                      onChange={(event) => setRestoreContainer(event.target.value)}
                      required
                    />
                    <button
                      type="button"
                      aria-label="Choose the recovery file"
                      onClick={() => void browseContainer()}
                    >
                      Browse
                    </button>
                  </div>
                  <span className="field__hint">
                    Add a .rcpt file — the recovery container created for this document.
                  </span>
                  {containerMissingType && (
                    <span className="field__hint field__hint--problem" role="alert">
                      {containerProblem.message}
                    </span>
                  )}
                </div>

                <div className="field">
                  <label htmlFor="restore-target">Restore to</label>
                  <div className="output-row">
                    <input
                      id="restore-target"
                      type="text"
                      value={restoreTarget}
                      onChange={(event) => setRestoreTarget(event.target.value)}
                      required
                    />
                    <button
                      type="button"
                      aria-label="Choose where to write the restored document"
                      onClick={() => void browseTarget()}
                    >
                      Browse
                    </button>
                  </div>
                  <span className="field__hint">
                    Browse opens in the redacted document's folder. A file name typed without a
                    folder is saved there too.
                  </span>
                  {mode === "restore" && targetMissingType && (
                    <span className="field__hint field__hint--problem" role="alert">
                      {targetProblem.message}
                    </span>
                  )}
                </div>
              </>
            )}

            <div className="field">
              <label htmlFor="recovery-dialog-password">Password</label>
              <input
                id="recovery-dialog-password"
                type="password"
                value={password}
                autoComplete="new-password"
                onChange={(event) => setPassword(event.target.value)}
                required
              />
              <span className="field__hint">
                There is no password recovery. If this password is lost, the recovery file cannot be
                decrypted.
                {mode === "create" && ` Use at least ${MIN_RECOVERY_PASSWORD_LENGTH} characters.`}
              </span>
            </div>

            {mode === "create" && (
              <div className="field">
                <label htmlFor="recovery-confirm">Confirm password</label>
                <input
                  id="recovery-confirm"
                  type="password"
                  value={confirm}
                  autoComplete="new-password"
                  aria-invalid={createProblem !== null && confirm !== ""}
                  onChange={(event) => setConfirm(event.target.value)}
                  required
                />
                {confirm !== "" && createProblem !== null && (
                  <span className="field__hint" role="alert">
                    {createProblem}
                  </span>
                )}
              </div>
            )}

            {result !== null && (
              <div className="notice notice--success" role="status">
                {result}
              </div>
            )}

            <div className="dialog__footer">
              <button type="button" onClick={onClose}>
                Close
              </button>
              <button type="submit" className="primary" disabled={busy || !canSubmit}>
                {busy ? "Working…" : title}
              </button>
            </div>

            {mode === "restore" && match !== null && !match.matches && (
              <div className="notice notice--warning" role="status" data-testid="edited-warning">
                {match.rehydration_capable ? (
                  <p>
                    This document has changed since the recovery file was made, so it cannot be
                    restored exactly. Restore Document will open the rehydration review: you choose
                    which categories to restore, high-risk ones need a second approval, and you
                    decide any placeholder that was altered or is ambiguous. Nothing is restored
                    until you approve it.
                  </p>
                ) : (
                  <p>
                    This document has changed since the recovery file was made, so it cannot be
                    restored. The recovery file was not made for AI-assisted restoration, so it
                    cannot be rehydrated either.
                  </p>
                )}
              </div>
            )}

            <DialogErrorNotice error={dialogError} testId="recovery-error" />
          </form>
        </div>
      </div>
    </>
  );
}
