// src/components/AiAssistDialog/AiAssistDialog.errors.test.tsx
/**
 * Requirement: FR-022, FR-023; owner change 2026-11-28: errors are shown in
 * the AI-assisted restore window, beneath the button that caused them, not in
 * the main window.
 * Technique: equivalence_partitioning, state_transition_testing
 * Oracle: Independent - verifies DOM placement and the application store
 * Synthetic data: synthetic paths under C:/synthetic/
 */

import { fireEvent, render, screen, within } from "@testing-library/react";
import { AiAssistDialog } from "./AiAssistDialog";
import * as aiService from "../../services/aiAssistedService";
import { useApplicationStore } from "../../stores/applicationStore";

vi.mock("../../services/aiAssistedService", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../services/aiAssistedService")>();
  return {
    ...actual,
    reconcileDocument: vi.fn(),
    previewRehydration: vi.fn(),
    aiAssistedRestore: vi.fn(),
  };
});

const RETURNED = "C:/synthetic/job-ai.docx";
const RECOVERY = "C:/synthetic/job.docx.rcpt";
const TARGET = "C:/synthetic/job-restored.docx";

const REPORT = {
  status: "complete",
  exact_matches: 1,
  missing_placeholders: 0,
  unknown_placeholders: 0,
  altered_placeholders: 0,
  duplicated_occurrences: 0,
  ambiguous_placeholders: 0,
  warnings: [],
  results: [
    {
      placeholder: "[RDT-TEXT-0001]",
      status: "exact_match",
      expected_occurrences: 1,
      actual_occurrences: 1,
      candidate_matches: [],
    },
  ],
};

const PREVIEW = {
  preview: {
    reconciliation: {},
    groups: [
      {
        category: "TEXT",
        high_risk: false,
        placeholders: [
          {
            placeholder: "[RDT-TEXT-0001]",
            status: "exact_match",
            expected_occurrences: 1,
            actual_occurrences: 1,
            masked_value: "S\u2022\u2022\u2022\u2022",
            value_length: 5,
            excerpts: ["see [RDT-TEXT-0001] here"],
          },
        ],
      },
    ],
  },
};

function failure(code: string, message: string): Error {
  return Object.assign(new Error(message), { code });
}

function renderAndReconcile(): void {
  render(
    <AiAssistDialog
      onClose={vi.fn()}
      initialReturnedPath={RETURNED}
      initialRecoveryPath={RECOVERY}
      initialRestoredPath={TARGET}
    />,
  );
  fireEvent.change(screen.getByLabelText("Password"), { target: { value: "correct-horse" } });
  // No Reconcile button: leaving the completed field runs the check.
  fireEvent.blur(screen.getByLabelText("Password"));
}

/** True when `later` comes after `earlier` in document order. */
function follows(earlier: Element, later: Element): boolean {
  return Boolean(earlier.compareDocumentPosition(later) & Node.DOCUMENT_POSITION_FOLLOWING);
}

describe("AiAssistDialog errors are shown in its own window", () => {
  beforeEach(() => {
    useApplicationStore.setState({ error: null });
    // DEV-2: the review window builds its masked approval preview after reconciling.
    vi.mocked(aiService.previewRehydration).mockResolvedValue(PREVIEW as never);
  });
  afterEach(() => {
    vi.mocked(aiService.reconcileDocument).mockReset();
    vi.mocked(aiService.aiAssistedRestore).mockReset();
  });

  test("a reconcile error appears beneath the fields, not in the main window", async () => {
    vi.mocked(aiService.reconcileDocument).mockRejectedValueOnce(
      failure("AUTHENTICATION_FAILED", "The password is wrong."),
    );
    renderAndReconcile();

    const shown = await screen.findByTestId("reconcile-error");
    expect(within(screen.getByRole("dialog")).getByTestId("reconcile-error")).toBe(shown);
    expect(shown).toHaveTextContent("AUTHENTICATION_FAILED");
    expect(shown).toHaveTextContent("The password is wrong.");
    expect(follows(screen.getByLabelText("Password"), shown)).toBe(true);
    expect(useApplicationStore.getState().error).toBeNull();
  });

  test("a restore error appears beneath the Restore button, not in the main window", async () => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValueOnce({ report: REPORT } as never);
    vi.mocked(aiService.aiAssistedRestore).mockRejectedValueOnce(
      failure("OUTPUT_EXISTS", "The destination already exists."),
    );
    renderAndReconcile();

    const restore = await screen.findByRole("button", { name: "Restore approved placeholders" });
    // DEV-2: nothing is restored without a category approval.
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore TEXT/ }));
    fireEvent.click(restore);

    const shown = await screen.findByTestId("restore-error");
    expect(shown).toHaveTextContent("OUTPUT_EXISTS");
    expect(shown).toHaveTextContent("The destination already exists.");
    expect(follows(restore, shown)).toBe(true);
    expect(screen.queryByTestId("reconcile-error")).not.toBeInTheDocument();
    expect(useApplicationStore.getState().error).toBeNull();
  });

  test("reconciling again clears the earlier error", async () => {
    vi.mocked(aiService.reconcileDocument)
      .mockRejectedValueOnce(failure("AUTHENTICATION_FAILED", "The password is wrong."))
      .mockResolvedValueOnce({ report: REPORT } as never);
    renderAndReconcile();
    await screen.findByTestId("reconcile-error");

    // Enter re-runs the check even when nothing changed.
    fireEvent.submit(screen.getByLabelText("Password").closest("form")!);
    await screen.findByRole("button", { name: "Restore approved placeholders" });
    expect(screen.queryByTestId("reconcile-error")).not.toBeInTheDocument();
  });
});
