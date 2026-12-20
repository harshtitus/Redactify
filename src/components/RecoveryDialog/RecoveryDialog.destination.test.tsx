// Requirement: TRD §61.3 (output destinations), §46 (restoration engine).
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { chooseSaveLocation } from "../../services/documentService";
import { RecoveryDialog } from "./RecoveryDialog";

vi.mock("../../services/documentService", () => ({
  chooseSaveLocation: vi.fn(async () => ({ kind: "cancelled" })),
  pickDocument: vi.fn(),
}));

describe("restore destination", () => {
  it.each([
    ["C:\\work\\case\\report.pdf", "C:\\work\\case\\restored.pdf"],
    ["/home/u/case/report.docx", "/home/u/case/restored.docx"],
    ["", "restored.pdf"],
  ])("Browse for %j opens at %j", async (redacted, expected) => {
    vi.mocked(chooseSaveLocation).mockClear();
    render(<RecoveryDialog mode="restore" onClose={() => {}} />);
    fireEvent.change(screen.getByLabelText("Redacted document"), { target: { value: redacted } });
    fireEvent.click(
      screen.getByRole("button", { name: "Choose where to write the restored document" }),
    );
    await waitFor(() => expect(chooseSaveLocation).toHaveBeenCalled());
    expect(vi.mocked(chooseSaveLocation).mock.calls[0]?.[0]).toBe(expected);
  });
});
