/**
 * Requirement: TRD 1.4 section 59.3 (DEF-6 option A, D-121): the capitalised
 * name-sequence rule is optional, off by default, and sent with the scan only
 * when the user turns it on.
 * Technique: state_transition_testing
 * Oracle: Independent - verifies the arguments sent to the backend
 * Synthetic data: none; the scan returns no candidates
 */

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { CandidateReview } from "./CandidateReview";
import * as candidateService from "../../services/candidateService";
import { useDocumentStore } from "../../stores/documentStore";

vi.mock("../../services/candidateService", () => ({ scanCandidates: vi.fn() }));

describe("CandidateReview name-sequence option (D-121)", () => {
  beforeEach(() => {
    useDocumentStore.setState({ sourcePath: "C:/synthetic/note.txt" } as never);
    vi.mocked(candidateService.scanCandidates).mockResolvedValue([] as never);
  });
  afterEach(() => vi.mocked(candidateService.scanCandidates).mockReset());

  test("off by default, and sent when ticked", async () => {
    render(<CandidateReview />);
    const option = screen.getByRole("checkbox", { name: /capitalised word sequences/ });
    expect(option).not.toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Scan document" }));
    await waitFor(() => expect(candidateService.scanCandidates).toHaveBeenCalledTimes(1));
    expect(vi.mocked(candidateService.scanCandidates).mock.calls[0]?.[0]).toMatchObject({
      name_sequences: false,
    });
    fireEvent.click(option);
    fireEvent.click(screen.getByRole("button", { name: "Scan document" }));
    await waitFor(() => expect(candidateService.scanCandidates).toHaveBeenCalledTimes(2));
    expect(vi.mocked(candidateService.scanCandidates).mock.calls[1]?.[0]).toMatchObject({
      name_sequences: true,
    });
  });
});
