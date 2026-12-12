/**
 * Requirement: TRD 1.4 section 40.4 (DEF-13 option A, D-126): a tag the
 * external tool used twice can be restored in one place and kept in another;
 * the kept occurrence is sent by its document-order index.
 * Technique: state_transition_testing
 * Oracle: Independent - verifies DOM state and the backend call arguments
 * Synthetic data: synthetic paths under C:/synthetic/, synthetic tag text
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

const TAG = "[RDT-NAME-0001]";
const REPORT = {
  status: "ready",
  exact_matches: 1,
  missing_placeholders: 0,
  unknown_placeholders: 0,
  altered_placeholders: 0,
  duplicated_occurrences: 0,
  ambiguous_placeholders: 0,
  warnings: [],
  results: [
    {
      placeholder: TAG,
      status: "exact_match",
      expected_occurrences: 2,
      actual_occurrences: 2,
      candidate_matches: [],
    },
  ],
};
const PREVIEW = {
  preview: {
    reconciliation: {},
    groups: [
      {
        category: "NAME",
        high_risk: false,
        placeholders: [
          {
            placeholder: TAG,
            status: "exact_match",
            expected_occurrences: 2,
            actual_occurrences: 2,
            masked_value: "A\u2022\u2022",
            value_length: 3,
            excerpts: [`Signed ${TAG};`, `the ${TAG} team`],
          },
        ],
      },
    ],
  },
};

describe("AiAssistDialog per-occurrence restore (D-126)", () => {
  beforeEach(() => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValue({ report: REPORT } as never);
    vi.mocked(aiService.previewRehydration).mockResolvedValue(PREVIEW as never);
  });

  test("unticking one occurrence sends it as kept", async () => {
    render(
      <AiAssistDialog
        onClose={vi.fn()}
        initialReturnedPath="C:/synthetic/a.txt"
        initialRecoveryPath="C:/synthetic/a.txt.rcpt"
        initialRestoredPath="C:/synthetic/r.txt"
        initialPassword="correct-horse"
        rehydrateOnOpen
      />,
    );
    const restore = await screen.findByRole("button", { name: "Restore approved placeholders" });
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore NAME/ }));
    const second = screen.getByRole("checkbox", { name: `Restore ${TAG} here (occurrence 2)` });
    expect(second).toBeChecked();
    fireEvent.click(second);
    vi.mocked(aiService.aiAssistedRestore).mockResolvedValueOnce({
      output_path: "C:/synthetic/r.txt",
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
    fireEvent.click(restore);
    await screen.findByLabelText("Restoration report");
    expect(
      vi.mocked(aiService.aiAssistedRestore).mock.calls[0]?.[0].approval.excluded_occurrences,
    ).toEqual([{ placeholder: TAG, index: 1 }]);
  });
});
