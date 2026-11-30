/**
 * An error shown inside the dialog that caused it, beneath its buttons.
 *
 * The Restore and AI-assisted restore windows used to send their errors to the
 * main window's banner, behind the dialog the user was looking at.
 */

/** An error as a dialog shows it. */
export interface DialogError {
  code: string;
  message: string;
}

/** Normalise whatever a failed call threw (an IpcError, an Error, anything). */
export function toDialogError(error: unknown): DialogError {
  const { code, message } = (error ?? {}) as { code?: unknown; message?: unknown };
  return {
    code: typeof code === "string" && code !== "" ? code : "ERROR",
    message: typeof message === "string" ? message : String(error),
  };
}

export function DialogErrorNotice({
  error,
  testId = "dialog-error",
}: {
  error: DialogError | null;
  testId?: string;
}): JSX.Element | null {
  if (error === null) return null;
  return (
    <div className="notice notice--error" role="alert" data-testid={testId}>
      <strong>{error.code}</strong> — {error.message}
    </div>
  );
}
