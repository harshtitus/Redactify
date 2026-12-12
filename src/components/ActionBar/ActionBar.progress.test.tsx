/**
 * Requirement: TRD 1.4 sections 21 and 23 (DEF-8 option A, D-123): while a job
 * runs, the bar shows the backend's segment counts as a percentage, and stays
 * indeterminate until a count arrives.
 * Technique: state_transition_testing
 * Oracle: Independent - DOM text and ARIA attributes
 * Synthetic data: synthetic job ids and counts only
 */

import { render, screen } from "@testing-library/react";
import { ActionBar } from "./ActionBar";
import * as jobService from "../../services/jobService";

vi.mock("../../services/jobService", async (original) => ({
  ...(await original<typeof import("../../services/jobService")>()),
  useJobProgress: vi.fn(),
}));

const props = {
  onAnalyse: () => undefined,
  onConvert: () => undefined,
  onExport: () => undefined,
  onSaveRecovery: () => undefined,
  onVerify: () => undefined,
  onCancel: () => undefined,
  setDialog: () => undefined,
  canAnalyse: true,
  canConvert: true,
  hasOutput: false,
  busy: true,
  jobId: "job-1",
  elapsedSeconds: 3,
};

describe("ActionBar job progress (D-123)", () => {
  test("indeterminate until counts arrive", () => {
    vi.mocked(jobService.useJobProgress).mockReturnValue(null);
    render(<ActionBar {...(props as unknown as Parameters<typeof ActionBar>[0])} />);
    expect(screen.queryByTestId("job-progress")).toBeNull();
    expect(screen.getByRole("progressbar", { name: "Job progress" })).toHaveAttribute(
      "aria-valuetext",
      "In progress",
    );
  });

  test("shows the percentage of parts done", () => {
    vi.mocked(jobService.useJobProgress).mockReturnValue({
      job_id: "job-1",
      operation: "scan",
      state: "running",
      done: 3,
      total: 4,
    });
    render(<ActionBar {...(props as unknown as Parameters<typeof ActionBar>[0])} />);
    expect(screen.getByTestId("job-progress")).toHaveTextContent("75% (3 of 4 parts)");
    expect(screen.getByRole("progressbar", { name: "Job progress" })).toHaveAttribute(
      "aria-valuenow",
      "75",
    );
  });
});
