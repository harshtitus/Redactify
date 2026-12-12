// src/components/AiAssistDialog/AiAssistDialog.outputName.test.tsx
/**
 * Requirement: FR-021 (the user names where the restored document is written)
 * Technique: equivalence_partitioning
 * Oracle: Independent - verifies DOM state and the backend call arguments
 * Synthetic data: synthetic paths under C:/synthetic/
 *
 * The restored document used to be written silently to `<returned>.restored`.
 */

import { fireEvent, render, screen } from "@testing-library/react";
import { AiAssistDialog } from "./AiAssistDialog";
import * as aiService from "../../services/aiAssistedService";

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

beforeEach(() => {
  // DEV-2: the review window builds its masked approval preview after reconciling.
  vi.mocked(aiService.previewRehydration).mockResolvedValue(PREVIEW as never);
});

describe("AiAssistDialog opened by pressing Restore Document again", () => {
  afterEach(() => {
    vi.mocked(aiService.reconcileDocument).mockReset();
    vi.mocked(aiService.aiAssistedRestore).mockReset();
  });

  const RESTORED = {
    output_path: TARGET,
    report: {
      status: "complete",
      verification_passed: true,
      restored_entities: 1,
      expected_placeholders: 1,
      restored_occurrences: 1,
      unresolved_entities: 0,
      warnings: [],
      decisions: [],
    },
  };

  // Expectation changed 2026-11-29 (D-85, TRD 1.4 §46.6, DEV-2). Old: opening
  // with rehydrateOnOpen restored with the same arguments as a manual restore.
  // New: it reconciles and previews only; nothing is restored until a category
  // is approved and Restore is pressed.
  test("reconciles and previews on open but restores nothing until a category is approved", async () => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValue({ report: REPORT } as never);
    vi.mocked(aiService.aiAssistedRestore).mockResolvedValue(RESTORED as never);
    render(
      <AiAssistDialog
        onClose={vi.fn()}
        initialReturnedPath={RETURNED}
        initialRecoveryPath={RECOVERY}
        initialRestoredPath={TARGET}
        initialPassword="testtesttest"
        rehydrateOnOpen
      />,
    );
    const restore = await screen.findByRole("button", { name: "Restore approved placeholders" });
    expect(aiService.reconcileDocument).toHaveBeenCalledTimes(1);
    expect(aiService.previewRehydration).toHaveBeenCalledTimes(1);
    expect(aiService.aiAssistedRestore).not.toHaveBeenCalled();
    expect(restore).toBeDisabled();

    fireEvent.click(screen.getByRole("checkbox", { name: /Restore TEXT/ }));
    expect(restore).toBeEnabled();
    fireEvent.click(restore);
    await screen.findByLabelText("Restoration report");
    expect(vi.mocked(aiService.aiAssistedRestore).mock.calls[0]?.[0].approval).toEqual({
      categories: ["TEXT"],
      high_risk_categories: [],
      marked_high_risk: [],
    });
    // The password is cleared once used.
    expect(screen.getByLabelText("Password")).toHaveValue("");
  });

  test("stops after reconciling when a placeholder needs a decision", async () => {
    const needsReview = {
      ...REPORT,
      ambiguous_placeholders: 1,
      results: [{ ...REPORT.results[0], status: "ambiguous", candidate_matches: ["a", "b"] }],
    };
    vi.mocked(aiService.reconcileDocument).mockResolvedValue({ report: needsReview } as never);
    render(
      <AiAssistDialog
        onClose={vi.fn()}
        initialReturnedPath={RETURNED}
        initialRecoveryPath={RECOVERY}
        initialRestoredPath={TARGET}
        initialPassword="testtesttest"
        rehydrateOnOpen
      />,
    );
    await screen.findByLabelText("Reconciliation report");
    expect(screen.getByLabelText("Decision for [RDT-TEXT-0001]")).toBeInTheDocument();
    expect(aiService.aiAssistedRestore).not.toHaveBeenCalled();
  });

  test("without rehydrateOnOpen nothing runs until the fields are complete and committed", () => {
    render(
      <AiAssistDialog
        onClose={vi.fn()}
        initialReturnedPath={RETURNED}
        initialRecoveryPath={RECOVERY}
      />,
    );
    // Typing alone does not run the check; leaving the field does.
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "testtesttes" } });
    expect(aiService.reconcileDocument).not.toHaveBeenCalled();
    fireEvent.blur(screen.getByLabelText("Recovery file"));
    expect(aiService.reconcileDocument).toHaveBeenCalledTimes(1);
  });
});
describe("AiAssistDialog restored document name", () => {
  test('the "Restore to" name from the Restore window is carried over', async () => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValueOnce({ report: REPORT } as never);
    render(
      <AiAssistDialog
        onClose={vi.fn()}
        initialReturnedPath={RETURNED}
        initialRecoveryPath={RECOVERY}
        initialRestoredPath={TARGET}
      />,
    );
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "correct-horse" } });
    fireEvent.blur(screen.getByLabelText("Password"));
    await screen.findByRole("button", { name: "Restore approved placeholders" });
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore TEXT/ }));
    expect(screen.getByLabelText("Save restored document as")).toHaveValue(TARGET);
    expect(screen.getByRole("button", { name: "Restore approved placeholders" })).toBeEnabled();
  });

  test("restore waits for a name, rejects an input path, and uses the chosen name", async () => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValueOnce({ report: REPORT } as never);
    vi.mocked(aiService.aiAssistedRestore).mockResolvedValueOnce({
      output_path: TARGET,
      report: {
        status: "complete",
        verification_passed: true,
        restored_entities: 1,
        expected_placeholders: 1,
        restored_occurrences: 1,
        unresolved_entities: 0,
        warnings: [],
        decisions: [],
      },
    } as never);

    render(
      <AiAssistDialog
        onClose={vi.fn()}
        initialReturnedPath={RETURNED}
        initialRecoveryPath={RECOVERY}
      />,
    );
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "correct-horse" } });
    fireEvent.blur(screen.getByLabelText("Password"));

    const restore = await screen.findByRole("button", { name: "Restore approved placeholders" });
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore TEXT/ }));
    expect(restore).toBeDisabled();

    const name = screen.getByLabelText("Save restored document as");
    fireEvent.change(name, { target: { value: RETURNED } });
    expect(restore).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent(/never\s+overwritten/i);

    fireEvent.change(name, { target: { value: TARGET } });
    expect(restore).toBeEnabled();
    fireEvent.click(restore);

    await screen.findByText(/Verification/);
    expect(vi.mocked(aiService.aiAssistedRestore).mock.calls[0]?.[0].output_path).toBe(TARGET);
  });
});
