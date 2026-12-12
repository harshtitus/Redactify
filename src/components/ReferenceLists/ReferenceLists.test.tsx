// src/components/ReferenceLists/ReferenceLists.test.tsx
/**
 * Requirement: TRD 1.4 sections 10.1 and 59.6 (DEF-3, D-115): a reference list
 * is imported from a file with a label; the panel shows only its name, label
 * and count, and can remove it.
 * Technique: state_transition_testing
 * Oracle: Independent - verifies DOM text and service arguments
 * Synthetic data: synthetic paths and counts only; no value exists here
 */

import { fireEvent, render, screen } from "@testing-library/react";
import { ReferenceLists } from "./ReferenceLists";
import * as service from "../../services/referenceService";

vi.mock("../../services/referenceService", () => ({
  pickReferenceFile: vi.fn(),
  importReferenceList: vi.fn(),
  clearReferenceList: vi.fn(),
  listReferenceLists: vi.fn(),
}));

describe("ReferenceLists (DEF-3)", () => {
  beforeEach(() => {
    vi.mocked(service.listReferenceLists).mockResolvedValue([]);
    vi.mocked(service.pickReferenceFile).mockResolvedValue("C:/synthetic/staff.txt");
    vi.mocked(service.importReferenceList).mockResolvedValue({
      name: "staff",
      label: "NAME",
      count: 12,
    });
    vi.mocked(service.clearReferenceList).mockResolvedValue([]);
  });

  test("importing shows the name, count and label, and removing clears it", async () => {
    render(<ReferenceLists />);
    fireEvent.click(screen.getByRole("button", { name: "Import list…" }));
    expect(await screen.findByText(/staff: 12 values as NAME/)).toBeInTheDocument();
    expect(service.importReferenceList).toHaveBeenCalledWith("C:/synthetic/staff.txt", "NAME");
    fireEvent.click(screen.getByRole("button", { name: "Remove staff" }));
    await vi.waitFor(() => expect(screen.queryByText(/staff: 12 values/)).toBeNull());
  });

  test("a refused import is shown in the panel", async () => {
    vi.mocked(service.importReferenceList).mockRejectedValueOnce(
      new Error("The label would print a value from the list."),
    );
    render(<ReferenceLists />);
    fireEvent.click(screen.getByRole("button", { name: "Import list…" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/label would print a value/);
  });
});
