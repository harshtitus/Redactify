// src/components/CandidateReview/CandidateReview.masking.test.tsx
/**
 * Requirement: TRD 1.4 sections 17 and 54.6 (DEV-1); owner decision D-86: no
 * candidate value reaches the frontend. A row shows the length and masked
 * excerpts, and a ticked candidate is added as a rule with the sealed id and
 * an empty pattern, which the backend fills in.
 * Technique: requirements_based_testing, state_transition_testing
 * Oracle: Independent - verifies DOM text and the backend call arguments
 * Synthetic data: synthetic kinds and masked excerpts only; no value exists here
 */

import { fireEvent, render, screen } from "@testing-library/react";
import { CandidateReview } from "./CandidateReview";
import * as candidateService from "../../services/candidateService";
import * as ruleService from "../../services/ruleService";
import { useDocumentStore } from "../../stores/documentStore";
import { useRuleStore } from "../../stores/ruleStore";

vi.mock("../../services/candidateService", () => ({ scanCandidates: vi.fn() }));
// ruleService is mocked globally in src/tests/setup.ts.

const MASKED = "\u2022".repeat(20);

const CANDIDATE = {
  index: 0,
  rule_id: "candidate-4-0",
  kind: "email",
  score: 0.95,
  count: 1,
  reasons: ["validator-pass"],
  suggested_label: "EMAIL",
  value_length: 20,
  variant_count: 0,
  excerpts: [`Write to ${MASKED} today.`],
  group: null,
};

describe("CandidateReview masking (DEV-1)", () => {
  beforeEach(() => {
    useDocumentStore.setState({ sourcePath: "C:/synthetic/note.txt" } as never);
    useRuleStore.setState({ activeRules: [] } as never);
    vi.mocked(candidateService.scanCandidates).mockResolvedValue([CANDIDATE] as never);
    vi.mocked(ruleService.validateRule).mockResolvedValue({ valid: true, error: null } as never);
    vi.mocked(ruleService.setRules).mockResolvedValue(["candidate-4-0"] as never);
  });
  afterEach(() => {
    vi.mocked(candidateService.scanCandidates).mockReset();
    vi.mocked(ruleService.validateRule).mockClear();
    vi.mocked(ruleService.setRules).mockClear();
  });

  test("a row shows the length and the masked excerpt", async () => {
    render(<CandidateReview />);
    fireEvent.click(screen.getByRole("button", { name: "Scan document" }));
    expect(await screen.findByText("20 characters")).toBeInTheDocument();
    expect(screen.getByText(`Write to ${MASKED} today.`)).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Include Email candidate 1" })).toBeChecked();
  });

  test("adding a candidate sends the sealed id and an empty pattern", async () => {
    render(<CandidateReview />);
    fireEvent.click(screen.getByRole("button", { name: "Scan document" }));
    fireEvent.click(await screen.findByRole("button", { name: "Add selected (1)" }));
    await screen.findByText(/Added 1 rule/);
    const sent = vi.mocked(ruleService.setRules).mock.calls[0]?.[0];
    expect(sent).toHaveLength(1);
    expect(sent?.[0]).toMatchObject({
      id: "candidate-4-0",
      pattern: "",
      label: "EMAIL",
      whole_word: true,
    });
  });

  test("a scan re-fetches the source preview so new candidates are masked (DEV-28)", async () => {
    const loadPreview = vi.fn().mockResolvedValue(undefined);
    useDocumentStore.setState({ previewIsSource: true, loadPreview } as never);
    render(<CandidateReview />);
    fireEvent.click(screen.getByRole("button", { name: "Scan document" }));
    await screen.findByText("20 characters");
    expect(loadPreview).toHaveBeenCalledWith(null);
  });

  test("a scan leaves an output preview alone", async () => {
    const loadPreview = vi.fn().mockResolvedValue(undefined);
    useDocumentStore.setState({ previewIsSource: false, loadPreview } as never);
    render(<CandidateReview />);
    fireEvent.click(screen.getByRole("button", { name: "Scan document" }));
    await screen.findByText("20 characters");
    expect(loadPreview).not.toHaveBeenCalled();
  });
});
