// src/components/RecoveryDialog/RecoveryDialog.upgrade.test.tsx
/**
 * Requirement: TRD 1.4 section 48.5.5 (migration writes a new container and keeps the original)
 * Technique: equivalence_partitioning, boundary_value_analysis
 * Oracle: Independent - verifies DOM state and the backend call arguments
 * Synthetic data: synthetic paths under C:/synthetic/
 */

import { fireEvent, render, screen } from "@testing-library/react";
import { RecoveryDialog } from "./RecoveryDialog";
import * as recoveryService from "../../services/recoveryService";

vi.mock("../../services/recoveryService", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../services/recoveryService")>();
  return { ...actual, upgradeRecoveryFile: vi.fn() };
});

const SOURCE = "C:/synthetic/job.docx.rcpt";
const TARGET = "C:/synthetic/job.docx.v4.rcpt";

function fill(source: string, target: string): void {
  fireEvent.change(screen.getByLabelText("Recovery file to upgrade"), {
    target: { value: source },
  });
  fireEvent.change(screen.getByLabelText("Save the upgraded file as"), {
    target: { value: target },
  });
  fireEvent.change(screen.getByLabelText(/^password$/i), {
    target: { value: "correct-horse-battery" },
  });
}

describe("RecoveryDialog upgrade mode", () => {
  afterEach(() => vi.mocked(recoveryService.upgradeRecoveryFile).mockReset());

  test("writes a new file from the chosen source and says the original was kept", async () => {
    vi.mocked(recoveryService.upgradeRecoveryFile).mockResolvedValueOnce(TARGET);
    render(<RecoveryDialog mode="upgrade" onClose={vi.fn()} />);

    expect(screen.getByRole("button", { name: "Upgrade Recovery File" })).toBeDisabled();
    fill(SOURCE, TARGET);
    fireEvent.click(screen.getByRole("button", { name: "Upgrade Recovery File" }));

    await screen.findByText(/the original was kept/i);
    expect(recoveryService.upgradeRecoveryFile).toHaveBeenCalledWith(
      SOURCE,
      TARGET,
      "correct-horse-battery",
    );
    // The password is cleared once used.
    expect(screen.getByLabelText(/^password$/i)).toHaveValue("");
  });

  test("the destination may not be the source: the original is always kept", () => {
    render(<RecoveryDialog mode="upgrade" onClose={vi.fn()} />);
    fill(SOURCE, SOURCE);
    expect(screen.getByRole("button", { name: "Upgrade Recovery File" })).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent(/original recovery file is always kept/i);
    expect(recoveryService.upgradeRecoveryFile).not.toHaveBeenCalled();
  });
});
