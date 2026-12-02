/**
 * Requirement: GUI evaluation H1 - a disabled Export or Verify Redaction says
 * why (Nielsen heuristic 1, visibility of system status).
 * Technique: equivalence_partitioning over the Export gate (no output, not
 * verified, failed, verified, busy)
 * Oracle: Independent - button title, visible note and disabled state in the DOM
 * Synthetic data: none
 */
import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { VerificationGate } from "../../types/redaction";
import { ActionBar, exportBlockedReason, verifyBlockedReason } from "./ActionBar";

function bar(over: { hasOutput: boolean; gate: VerificationGate; busy?: boolean }) {
  return render(
    <ActionBar
      onAnalyse={vi.fn()}
      onConvert={vi.fn()}
      onExport={vi.fn()}
      onSaveRecovery={vi.fn()}
      onVerify={vi.fn()}
      setDialog={vi.fn()}
      canAnalyse
      canConvert
      hasOutput={over.hasOutput}
      verificationGate={over.gate}
      busy={over.busy ?? false}
      onCancel={vi.fn()}
      jobId={null}
      elapsedSeconds={0}
    />,
  );
}

const exportButton = () => screen.getByRole("button", { name: /Export/ });

describe("Export blocked reason", () => {
  it("explains each blocked state and none when export is allowed", () => {
    expect(exportBlockedReason(false, false, "not_run")).toMatch(/after you convert/i);
    expect(exportBlockedReason(true, false, "not_run")).toMatch(/Run Verify Redaction/);
    expect(exportBlockedReason(true, false, "failed")).toMatch(/Verification failed/);
    expect(exportBlockedReason(true, true, "verified")).toMatch(/running/);
    expect(exportBlockedReason(true, false, "verified")).toBeNull();
    expect(exportBlockedReason(true, false, "verified_with_warnings")).toBeNull();
  });

  it("explains why Verify is blocked", () => {
    expect(verifyBlockedReason(false, false)).toMatch(/after you convert/i);
    expect(verifyBlockedReason(true, true)).toMatch(/running/);
    expect(verifyBlockedReason(true, false)).toBeNull();
  });
});

describe("ActionBar disabled-state explanations", () => {
  it("shows a visible note and describes the button after conversion, before verification", () => {
    bar({ hasOutput: true, gate: "not_run" });
    expect(exportButton()).toBeDisabled();
    const note = screen.getByTestId("export-blocked");
    expect(note).toHaveTextContent(/Run Verify Redaction before exporting/);
    expect(exportButton()).toHaveAttribute("aria-describedby", note.id);
    expect(exportButton()).toHaveAttribute("title", expect.stringMatching(/Run Verify Redaction/));
  });

  it("names the failed verdict as the reason", () => {
    bar({ hasOutput: true, gate: "failed" });
    expect(exportButton()).toBeDisabled();
    expect(screen.getByTestId("export-blocked")).toHaveTextContent(/Verification failed/);
  });

  it("puts the reason on the button only, with no note, before any output exists", () => {
    bar({ hasOutput: false, gate: "not_run" });
    expect(exportButton()).toBeDisabled();
    expect(exportButton()).toHaveAttribute("title", expect.stringMatching(/after you convert/i));
    expect(screen.queryByTestId("export-blocked")).not.toBeInTheDocument();
  });

  it("shows no note and enables Export once verified", () => {
    bar({ hasOutput: true, gate: "verified" });
    expect(exportButton()).toBeEnabled();
    expect(screen.queryByTestId("export-blocked")).not.toBeInTheDocument();
  });

  it("shows no note while a job is running", () => {
    bar({ hasOutput: true, gate: "not_run", busy: true });
    expect(screen.queryByTestId("export-blocked")).not.toBeInTheDocument();
  });
});
