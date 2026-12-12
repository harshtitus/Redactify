// src/components/AiAssistDialog/AiAssistDialog.approval.test.tsx
/**
 * Requirement: TRD 1.4 §46.6 items 1-3 and 5 (DEV-2); owner decision D-85:
 * nothing is approved by default, the fixed high-risk table needs a second
 * approval, the user may mark a category high-risk, and values are shown
 * masked (first character and length only).
 * Technique: state_transition_testing, equivalence_partitioning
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

const RETURNED = "C:/synthetic/job-ai.docx";
const RECOVERY = "C:/synthetic/job.docx.rcpt";
const TARGET = "C:/synthetic/job-restored.docx";

const result = (placeholder: string) => ({
  placeholder,
  status: "exact_match",
  expected_occurrences: 1,
  actual_occurrences: 1,
  candidate_matches: [],
});

const REPORT = {
  status: "ready",
  exact_matches: 2,
  missing_placeholders: 0,
  unknown_placeholders: 0,
  altered_placeholders: 0,
  duplicated_occurrences: 0,
  ambiguous_placeholders: 0,
  warnings: [],
  results: [result("[RDT-EMAIL-0001]"), result("[RDT-AU-TFN-0002]")],
};

const item = (placeholder: string, masked: string, length: number) => ({
  placeholder,
  status: "exact_match",
  expected_occurrences: 1,
  actual_occurrences: 1,
  masked_value: masked,
  value_length: length,
  excerpts: [`write to ${placeholder} today`],
});

const PREVIEW = {
  preview: {
    reconciliation: {},
    groups: [
      {
        category: "EMAIL",
        high_risk: false,
        placeholders: [item("[RDT-EMAIL-0001]", "j\u2022\u2022\u2022\u2022", 5)],
      },
      {
        category: "AU-TFN",
        high_risk: true,
        placeholders: [
          item("[RDT-AU-TFN-0002]", "1\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022", 9),
        ],
      },
    ],
  },
};

const RESTORED = (verification_passed: boolean) => ({
  output_path: TARGET,
  report: {
    status: verification_passed ? "complete" : "failed",
    verification_passed,
    restored_entities: 1,
    expected_placeholders: 2,
    restored_occurrences: 1,
    unresolved_entities: 1,
    unapproved_entities: 1,
    warnings: [],
    decisions: [],
  },
});

async function openReconciled(): Promise<HTMLElement> {
  render(
    <AiAssistDialog
      onClose={vi.fn()}
      initialReturnedPath={RETURNED}
      initialRecoveryPath={RECOVERY}
      initialRestoredPath={TARGET}
      initialPassword="correct-horse"
      rehydrateOnOpen
    />,
  );
  return screen.findByRole("button", { name: "Restore approved placeholders" });
}

describe("AiAssistDialog approval and disclosure policy (DEV-2)", () => {
  beforeEach(() => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValue({ report: REPORT } as never);
    vi.mocked(aiService.previewRehydration).mockResolvedValue(PREVIEW as never);
  });
  afterEach(() => {
    vi.mocked(aiService.reconcileDocument).mockReset();
    vi.mocked(aiService.previewRehydration).mockReset();
    vi.mocked(aiService.aiAssistedRestore).mockReset();
  });

  test("nothing is pre-approved, so Restore starts disabled", async () => {
    const restore = await openReconciled();
    for (const box of screen.getAllByRole("checkbox", { name: /^Restore / })) {
      expect(box).not.toBeChecked();
    }
    expect(restore).toBeDisabled();
    expect(aiService.aiAssistedRestore).not.toHaveBeenCalled();
  });

  test("values are shown masked: first character and length only", async () => {
    await openReconciled();
    expect(
      screen.getByText("1\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022"),
    ).toBeInTheDocument();
    expect(screen.getByText(/9 characters/)).toBeInTheDocument();
    expect(screen.getByText(/write to \[RDT-AU-TFN-0002\] today/)).toBeInTheDocument();
  });

  test("a high-risk category needs its second approval before it is sent", async () => {
    const restore = await openReconciled();
    const highRisk = screen.getByRole("checkbox", { name: /I also approve/ });
    expect(highRisk).toBeDisabled();

    fireEvent.click(screen.getByRole("checkbox", { name: /Restore AU-TFN/ }));
    expect(restore).toBeDisabled();
    expect(highRisk).toBeEnabled();

    fireEvent.click(highRisk);
    expect(restore).toBeEnabled();

    vi.mocked(aiService.aiAssistedRestore).mockResolvedValueOnce(RESTORED(true) as never);
    fireEvent.click(restore);
    await screen.findByLabelText("Restoration report");
    expect(vi.mocked(aiService.aiAssistedRestore).mock.calls[0]?.[0].approval).toEqual({
      categories: ["AU-TFN"],
      high_risk_categories: ["AU-TFN"],
      marked_high_risk: [],
    });
  });

  test("a category the user marks high-risk also needs the second approval", async () => {
    const restore = await openReconciled();
    const email = screen.getByTestId("group-EMAIL");
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore EMAIL/ }));
    expect(restore).toBeEnabled();

    fireEvent.click(screen.getByRole("checkbox", { name: /Mark as high-risk/ }));
    expect(restore).toBeDisabled();
    expect(email).toHaveTextContent(/high-risk/);

    const second = screen.getAllByRole("checkbox", { name: /I also approve/ })[0];
    fireEvent.click(second!);
    expect(restore).toBeEnabled();

    vi.mocked(aiService.aiAssistedRestore).mockResolvedValueOnce(RESTORED(true) as never);
    fireEvent.click(restore);
    await screen.findByLabelText("Restoration report");
    expect(vi.mocked(aiService.aiAssistedRestore).mock.calls[0]?.[0].approval).toEqual({
      categories: ["EMAIL"],
      high_risk_categories: ["EMAIL"],
      marked_high_risk: ["EMAIL"],
    });
  });

  test("a restore whose check fails is reported as a failure, not a success", async () => {
    const restore = await openReconciled();
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore EMAIL/ }));
    vi.mocked(aiService.aiAssistedRestore).mockResolvedValueOnce(RESTORED(false) as never);
    fireEvent.click(restore);
    const report = await screen.findByLabelText("Restoration report");
    expect(report).toHaveTextContent(/Verification\s+failed/);
    expect(report).toHaveTextContent(/1 not approved/);
  });

  test("Restore all approves every category but not the high-risk second approval (D-89)", async () => {
    const restore = await openReconciled();
    fireEvent.click(screen.getByRole("button", { name: "Restore all" }));
    expect(screen.getByRole("checkbox", { name: /Restore EMAIL/ })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: /Restore AU-TFN/ })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: /I also approve/ })).not.toBeChecked();
    expect(restore).toBeEnabled();

    vi.mocked(aiService.aiAssistedRestore).mockResolvedValueOnce(RESTORED(true) as never);
    fireEvent.click(restore);
    await screen.findByLabelText("Restoration report");
    expect(vi.mocked(aiService.aiAssistedRestore).mock.calls[0]?.[0].approval).toEqual({
      categories: ["EMAIL", "AU-TFN"],
      high_risk_categories: [],
      marked_high_risk: [],
    });
  });

  test("Mark all as high-risk marks every normal category", async () => {
    const restore = await openReconciled();
    fireEvent.click(screen.getByRole("button", { name: "Mark all as high-risk" }));
    expect(screen.getByRole("checkbox", { name: /Mark as high-risk/ })).toBeChecked();
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore EMAIL/ }));
    expect(restore).toBeDisabled();
    expect(screen.getAllByRole("checkbox", { name: /I also approve/ })).toHaveLength(2);
  });

  test("pressing Restore all again unticks every approval (D-89)", async () => {
    const restore = await openReconciled();
    const all = screen.getByRole("button", { name: "Restore all" });
    fireEvent.click(all);
    expect(all).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(all);
    expect(all).toHaveAttribute("aria-pressed", "false");
    for (const box of screen.getAllByRole("checkbox", { name: /^Restore |I also approve/ })) {
      expect(box).not.toBeChecked();
    }
    expect(restore).toBeDisabled();
  });

  test("pressing Mark all as high-risk again unmarks every category (D-89)", async () => {
    await openReconciled();
    const all = screen.getByRole("button", { name: "Mark all as high-risk" });
    fireEvent.click(all);
    expect(all).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(all);
    expect(all).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByRole("checkbox", { name: /Mark as high-risk/ })).not.toBeChecked();
    expect(screen.getAllByRole("checkbox", { name: /I also approve/ })).toHaveLength(1);
  });

  test("unticking one box releases the pressed state", async () => {
    await openReconciled();
    const all = screen.getByRole("button", { name: "Restore all" });
    fireEvent.click(all);
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore EMAIL/ }));
    expect(all).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByRole("checkbox", { name: /Restore AU-TFN/ })).toBeChecked();
  });

  test("Approve all high-risk categories appears only when more than one category is marked", async () => {
    await openReconciled();
    const name = "Approve all high-risk categories";
    expect(screen.queryByRole("button", { name })).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: /Mark as high-risk/ }));
    expect(screen.queryByRole("button", { name }), "one mark is not enough").toBeNull();
  });
});

describe("AiAssistDialog footer", () => {
  beforeEach(() => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValue({ report: REPORT } as never);
    vi.mocked(aiService.previewRehydration).mockResolvedValue(PREVIEW as never);
  });
  afterEach(() => {
    vi.mocked(aiService.reconcileDocument).mockReset();
    vi.mocked(aiService.previewRehydration).mockReset();
  });

  test("Close sits directly beside Restore approved placeholders, and only once there", async () => {
    const restore = await openReconciled();
    const closes = screen.getAllByRole("button", { name: "Close" });
    expect(closes).toHaveLength(1);
    expect(closes[0]!.nextElementSibling).toBe(restore);
  });
});

describe("Approve all high-risk categories (D-89)", () => {
  const THREE = {
    preview: {
      reconciliation: {},
      groups: [
        {
          category: "EMAIL",
          high_risk: false,
          placeholders: [item("[RDT-EMAIL-0001]", "\u2022\u2022\u2022\u2022\u2022", 5)],
        },
        {
          category: "PHONE",
          high_risk: false,
          placeholders: [item("[RDT-PHONE-0003]", "\u2022\u2022\u2022\u2022", 4)],
        },
        {
          category: "AU-TFN",
          high_risk: true,
          placeholders: [item("[RDT-AU-TFN-0002]", "\u2022\u2022\u2022", 3)],
        },
      ],
    },
  };
  beforeEach(() => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValue({ report: REPORT } as never);
    vi.mocked(aiService.previewRehydration).mockResolvedValue(THREE as never);
  });
  afterEach(() => {
    vi.mocked(aiService.reconcileDocument).mockReset();
    vi.mocked(aiService.previewRehydration).mockReset();
    vi.mocked(aiService.aiAssistedRestore).mockReset();
  });

  test("it gives every high-risk approval, and pressed again withdraws the second approvals", async () => {
    await openReconciled();
    fireEvent.click(screen.getByRole("button", { name: "Mark all as high-risk" }));
    const button = screen.getByRole("button", { name: "Approve all high-risk categories" });
    fireEvent.click(button);
    expect(button).toHaveAttribute("aria-pressed", "true");
    for (const category of ["EMAIL", "PHONE", "AU-TFN"]) {
      expect(
        screen.getByRole("checkbox", { name: new RegExp(`Restore ${category}`) }),
      ).toBeChecked();
    }
    const seconds = screen.getAllByRole("checkbox", { name: /I also approve/ });
    expect(seconds).toHaveLength(3);
    for (const box of seconds) expect(box).toBeChecked();

    fireEvent.click(button);
    expect(button).toHaveAttribute("aria-pressed", "false");
    for (const box of screen.getAllByRole("checkbox", { name: /I also approve/ }))
      expect(box).not.toBeChecked();
  });
});

describe("Token-group approval, eligibility and extra entries (D-95)", () => {
  const WITH_SECRET = {
    preview: {
      reconciliation: {},
      groups: [
        {
          category: "EMAIL",
          high_risk: false,
          eligible: true,
          placeholders: [
            item("[RDT-EMAIL-0001]", "j\u2022\u2022\u2022\u2022", 5),
            item("[RDT-EMAIL-0003]", "o\u2022\u2022\u2022", 4),
          ],
        },
        {
          category: "PASSWORD",
          high_risk: true,
          eligible: false,
          placeholders: [item("[RDT-PASSWORD-0002]", "\u2022\u2022\u2022", 3)],
        },
      ],
    },
  };
  beforeEach(() => {
    vi.mocked(aiService.reconcileDocument).mockResolvedValue({ report: REPORT } as never);
    vi.mocked(aiService.previewRehydration).mockResolvedValue(WITH_SECRET as never);
  });
  afterEach(() => {
    vi.mocked(aiService.reconcileDocument).mockReset();
    vi.mocked(aiService.previewRehydration).mockReset();
    vi.mocked(aiService.aiAssistedRestore).mockReset();
  });

  test("a credential category offers no approval and Restore all skips it", async () => {
    await openReconciled();
    const secret = screen.getByTestId("group-PASSWORD");
    expect(secret).toHaveTextContent(/not restorable/);
    expect(screen.queryByRole("checkbox", { name: /Restore PASSWORD/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Restore all" }));
    expect(screen.getByRole("button", { name: "Restore all" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  test("unticking one placeholder sends it as excluded", async () => {
    const restore = await openReconciled();
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore EMAIL/ }));
    const second = screen.getByRole("checkbox", { name: "Include [RDT-EMAIL-0003]" });
    expect(second).toBeChecked();
    fireEvent.click(second);
    expect(restore).toBeEnabled();
    vi.mocked(aiService.aiAssistedRestore).mockResolvedValueOnce(RESTORED(true) as never);
    fireEvent.click(restore);
    await screen.findByLabelText("Restoration report");
    expect(vi.mocked(aiService.aiAssistedRestore).mock.calls[0]?.[0].approval).toEqual({
      categories: ["EMAIL"],
      high_risk_categories: [],
      marked_high_risk: [],
      excluded_placeholders: ["[RDT-EMAIL-0003]"],
    });
  });

  test("unticking every placeholder of the only approved category disables Restore", async () => {
    const restore = await openReconciled();
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore EMAIL/ }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Include [RDT-EMAIL-0001]" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Include [RDT-EMAIL-0003]" }));
    expect(restore).toBeDisabled();
  });

  test("the report lists extra occurrences and not-restorable entities", async () => {
    const restore = await openReconciled();
    fireEvent.click(screen.getByRole("checkbox", { name: /Restore EMAIL/ }));
    const restored = RESTORED(true);
    Object.assign(restored.report, {
      ineligible_entities: 1,
      extra_occurrences: [{ placeholder: "[RDT-EMAIL-0001]", expected: 1, actual: 3 }],
    });
    vi.mocked(aiService.aiAssistedRestore).mockResolvedValueOnce(restored as never);
    fireEvent.click(restore);
    const report = await screen.findByLabelText("Restoration report");
    expect(report).toHaveTextContent(/1 not restorable/);
    expect(screen.getByLabelText("Extra occurrences")).toHaveTextContent(
      "[RDT-EMAIL-0001] (3 found, 1 recorded)",
    );
  });
});
