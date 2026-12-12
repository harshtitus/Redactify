// src/components/RecoveryDialog/RecoveryDialog.rehydrate.test.tsx
/**
 * Requirement: TRD 1.4 section 44.2.1 (choosing the restoration path), TRD 1.3
 * section 46.4 (altered/ambiguous placeholders need a decision); owner change
 * 2026-11-29: one press of "Restore Document" restores an AI-edited document
 * with the same outcome as an unedited one, and errors are shown in the
 * Restore window, not the main window.
 * Technique: state_transition_testing, equivalence_partitioning
 * Oracle: Independent - verifies DOM state, the backend calls and the store
 * Synthetic data: synthetic paths under C:/synthetic/
 */

import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RecoveryDialog } from "./RecoveryDialog";
import * as recoveryService from "../../services/recoveryService";
import * as aiService from "../../services/aiAssistedService";
import { useApplicationStore } from "../../stores/applicationStore";
import { useDocumentStore } from "../../stores/documentStore";

vi.mock("../../services/recoveryService", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../services/recoveryService")>();
  return { ...actual, restoreDocument: vi.fn(), checkRestoreMatch: vi.fn() };
});
vi.mock("../../services/aiAssistedService", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../services/aiAssistedService")>();
  return { ...actual, reconcileDocument: vi.fn(), aiAssistedRestore: vi.fn() };
});

const REDACTED = "C:/synthetic/returned.docx";
const CONTAINER = "C:/synthetic/job.rcpt";
const TARGET = "C:/synthetic/restored.docx";
const PASSWORD = "correct-horse-battery";

function report(status: string) {
  return {
    report: {
      status: "ready",
      exact_matches: status === "exact_match" ? 1 : 0,
      missing_placeholders: 0,
      unknown_placeholders: 0,
      altered_placeholders: status === "altered" ? 1 : 0,
      duplicated_occurrences: 0,
      ambiguous_placeholders: status === "ambiguous" ? 1 : 0,
      warnings: [],
      results: [
        {
          placeholder: "[RDT-TEXT-0001]",
          status,
          expected_occurrences: 1,
          actual_occurrences: 1,
          candidate_matches: [],
        },
      ],
    },
  };
}

// Expectation changed 2026-11-29 (D-85, DEV-2). Old: '...will rehydrate it instead:
// every placeholder found intact is restored...'. New: the press opens the review,
// and nothing is restored until the user approves it.
const EDITED_TEXT =
  "This document has changed since the recovery file was made, so it cannot be restored " +
  "exactly. Restore Document will open the rehydration review: you choose which categories " +
  "to restore, high-risk ones need a second approval, and you decide any placeholder that " +
  "was altered or is ambiguous. Nothing is restored until you approve it.";

function fillFiles(withPassword: boolean): void {
  fireEvent.change(screen.getByLabelText("Redacted document"), { target: { value: REDACTED } });
  fireEvent.change(screen.getByLabelText("Recovery file"), { target: { value: CONTAINER } });
  fireEvent.change(screen.getByLabelText("Restore to"), { target: { value: TARGET } });
  if (withPassword) {
    fireEvent.change(screen.getByLabelText(/^password$/i), { target: { value: PASSWORD } });
  }
}

function fillAndPress(): void {
  fireEvent.change(screen.getByLabelText("Redacted document"), { target: { value: REDACTED } });
  fireEvent.change(screen.getByLabelText("Recovery file"), { target: { value: CONTAINER } });
  fireEvent.change(screen.getByLabelText("Restore to"), { target: { value: TARGET } });
  fireEvent.change(screen.getByLabelText(/^password$/i), { target: { value: PASSWORD } });
  fireEvent.click(screen.getByRole("button", { name: "Restore Document" }));
}

function failure(code: string, message = "synthetic failure"): Error {
  return Object.assign(new Error(message), { code });
}

describe("RecoveryDialog: one press restores edited and unedited documents alike", () => {
  beforeEach(() => {
    useApplicationStore.setState({ error: null });
    useDocumentStore.setState({ outputPath: null });
    // By default the pre-restore check finds the document unedited.
    vi.mocked(recoveryService.checkRestoreMatch).mockResolvedValue({
      matches: true,
      rehydration_capable: true,
    });
  });
  afterEach(() => {
    vi.mocked(recoveryService.restoreDocument).mockReset();
    vi.mocked(recoveryService.checkRestoreMatch).mockReset();
    vi.mocked(aiService.reconcileDocument).mockReset();
    vi.mocked(aiService.aiAssistedRestore).mockReset();
  });

  test("an unedited document is restored exactly; no rehydration is attempted", async () => {
    vi.mocked(recoveryService.restoreDocument).mockResolvedValueOnce({
      restored_count: 2,
      output_path: TARGET,
    });
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillAndPress();

    await screen.findByText(`Restored 2 value(s) to ${TARGET}`);
    expect(recoveryService.restoreDocument).toHaveBeenCalledWith({
      redacted_path: REDACTED,
      recovery_path: CONTAINER,
      password: PASSWORD,
      output_path: TARGET,
    });
    expect(aiService.reconcileDocument).not.toHaveBeenCalled();
    // Restored exactly: no rehydration notice.
    expect(screen.queryByTestId("edited-warning")).not.toBeInTheDocument();
  });

  // Expectation changed 2026-11-29 (D-85, TRD 1.4 §46.6, DEV-2). Old: one press
  // rehydrated an edited document directly, calling aiAssistedRestore with no
  // decisions. New: the press opens the review window, where the user approves
  // categories; nothing is restored from this dialog.
  test("an AI-edited document opens the review window; nothing is restored by the press alone", async () => {
    vi.mocked(recoveryService.restoreDocument).mockRejectedValueOnce(
      failure("RECOVERY_HASH_MISMATCH"),
    );
    vi.mocked(aiService.reconcileDocument).mockResolvedValueOnce(report("exact_match") as never);
    const onRehydrate = vi.fn();
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={onRehydrate} />);
    fillAndPress();

    await waitFor(() => expect(onRehydrate).toHaveBeenCalledTimes(1));
    expect(onRehydrate).toHaveBeenCalledWith(REDACTED, CONTAINER, TARGET, PASSWORD);
    expect(aiService.reconcileDocument).toHaveBeenCalledWith(REDACTED, CONTAINER, PASSWORD);
    expect(aiService.aiAssistedRestore).not.toHaveBeenCalled();
    expect(screen.queryByTestId("recovery-error")).not.toBeInTheDocument();
    expect(useApplicationStore.getState().error).toBeNull();
    expect(screen.getByLabelText(/^password$/i)).toHaveValue("");
  });

  test.each(["altered", "ambiguous"])(
    "an %s placeholder is not guessed: the AI-assisted window opens for the decision",
    async (status) => {
      vi.mocked(recoveryService.restoreDocument).mockRejectedValueOnce(
        failure("RECOVERY_HASH_MISMATCH"),
      );
      vi.mocked(aiService.reconcileDocument).mockResolvedValueOnce(report(status) as never);
      const onRehydrate = vi.fn();
      render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={onRehydrate} />);
      fillAndPress();

      await waitFor(() => expect(onRehydrate).toHaveBeenCalledTimes(1));
      expect(onRehydrate).toHaveBeenCalledWith(REDACTED, CONTAINER, TARGET, PASSWORD);
      expect(aiService.aiAssistedRestore).not.toHaveBeenCalled();
    },
  );

  test("a container not made for rehydration shows the original refusal in the window", async () => {
    vi.mocked(recoveryService.restoreDocument).mockRejectedValueOnce(
      failure("RECOVERY_HASH_MISMATCH", "Recovery stopped: document hash mismatch."),
    );
    vi.mocked(aiService.reconcileDocument).mockRejectedValueOnce(failure("RECOVERY_MODE_MISMATCH"));
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillAndPress();

    const shown = await screen.findByTestId("recovery-error");
    expect(shown).toHaveTextContent("RECOVERY_HASH_MISMATCH");
    expect(aiService.aiAssistedRestore).not.toHaveBeenCalled();
    expect(useApplicationStore.getState().error).toBeNull();
    // Nothing was rehydrated, so no notice.
    expect(screen.queryByTestId("edited-warning")).not.toBeInTheDocument();
  });

  // Removed 2026-11-29 (D-85, DEV-2): 'a rehydration whose check fails is reported
  // as an error, not a success'. This dialog no longer restores; the same check
  // now lives in AiAssistDialog.approval.test.tsx ('a restore whose check fails
  // is reported as a failure').

  test("any other failure is shown in the Restore window, not the main window", async () => {
    vi.mocked(recoveryService.restoreDocument).mockRejectedValueOnce(
      failure("AUTHENTICATION_FAILED", "The password is wrong."),
    );
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillAndPress();

    const shown = await screen.findByTestId("recovery-error");
    expect(within(screen.getByRole("dialog")).getByTestId("recovery-error")).toBe(shown);
    expect(shown).toHaveTextContent("AUTHENTICATION_FAILED");
    expect(shown).toHaveTextContent("The password is wrong.");
    expect(useApplicationStore.getState().error).toBeNull();
    expect(aiService.reconcileDocument).not.toHaveBeenCalled();
    expect(screen.queryByTestId("edited-warning")).not.toBeInTheDocument();
  });

  test("the button is named Restore Document and no separate rehydrate button exists", () => {
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    expect(screen.getByRole("button", { name: "Restore Document" })).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /rehydrate|restore original/i }),
    ).not.toBeInTheDocument();
  });
});

describe("RecoveryDialog: an edited document is flagged before Restore Document is pressed", () => {
  afterEach(() => {
    vi.mocked(recoveryService.checkRestoreMatch).mockReset();
    vi.mocked(recoveryService.restoreDocument).mockReset();
  });

  test("both files and the password given: the warning appears beneath the button, nothing restored", async () => {
    vi.mocked(recoveryService.checkRestoreMatch).mockResolvedValue({
      matches: false,
      rehydration_capable: true,
    });
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillFiles(true);

    const warning = await screen.findByTestId("edited-warning");
    expect(warning).toHaveTextContent(EDITED_TEXT);
    const button = screen.getByRole("button", { name: "Restore Document" });
    expect(button.compareDocumentPosition(warning) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(recoveryService.checkRestoreMatch).toHaveBeenCalledWith(REDACTED, CONTAINER, PASSWORD);
    expect(recoveryService.restoreDocument).not.toHaveBeenCalled();
  });

  test("an unedited document shows no warning", async () => {
    vi.mocked(recoveryService.checkRestoreMatch).mockResolvedValue({
      matches: true,
      rehydration_capable: true,
    });
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillFiles(true);
    await waitFor(() => expect(recoveryService.checkRestoreMatch).toHaveBeenCalled());
    expect(screen.queryByTestId("edited-warning")).not.toBeInTheDocument();
  });

  test("without the password the recovery file cannot be read, so no check runs yet", async () => {
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillFiles(false);
    await new Promise((resolve) => setTimeout(resolve, 700));
    expect(recoveryService.checkRestoreMatch).not.toHaveBeenCalled();
  });

  test("a recovery file not made for rehydration says the document cannot be restored", async () => {
    vi.mocked(recoveryService.checkRestoreMatch).mockResolvedValue({
      matches: false,
      rehydration_capable: false,
    });
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillFiles(true);
    expect(await screen.findByTestId("edited-warning")).toHaveTextContent(
      "The recovery file was not made for AI-assisted restoration, so it cannot be rehydrated either.",
    );
  });

  test("a password still being typed shows no error", async () => {
    vi.mocked(recoveryService.checkRestoreMatch).mockRejectedValue(
      Object.assign(new Error("wrong"), { code: "AUTHENTICATION_FAILED" }),
    );
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillFiles(true);
    await waitFor(() => expect(recoveryService.checkRestoreMatch).toHaveBeenCalled());
    expect(screen.queryByTestId("recovery-error")).not.toBeInTheDocument();
    expect(screen.queryByTestId("edited-warning")).not.toBeInTheDocument();
  });

  test("choosing another recovery file withdraws the warning", async () => {
    vi.mocked(recoveryService.checkRestoreMatch)
      .mockResolvedValueOnce({ matches: false, rehydration_capable: true })
      .mockResolvedValue({ matches: true, rehydration_capable: true });
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} onRehydrate={vi.fn()} />);
    fillFiles(true);
    await screen.findByTestId("edited-warning");

    fireEvent.change(screen.getByLabelText("Recovery file"), {
      target: { value: "C:/synthetic/other.rcpt" },
    });
    expect(screen.queryByTestId("edited-warning")).not.toBeInTheDocument();
  });
});
