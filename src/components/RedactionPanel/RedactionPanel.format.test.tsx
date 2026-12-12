// src/components/RedactionPanel/RedactionPanel.format.test.tsx
/**
 * Requirement: TRD 1.4 sections 38.3 and 61.1 (DEV-23, D-104): before a job
 * runs, the panel states that an unrated format is not rehydration-capable,
 * and offers the rehydration workflow only for a rated one.
 * Technique: equivalence_partitioning
 * Oracle: Independent - verifies DOM text
 * Synthetic data: none (format names only)
 */

import { render, screen } from "@testing-library/react";
import { RedactionPanel } from "./RedactionPanel";
import { useDocumentStore } from "../../stores/documentStore";
import { useSettingsStore } from "../../stores/settingsStore";

function renderPanel(): void {
  render(
    <RedactionPanel
      report={null}
      onRunVerification={() => {}}
      busy={false}
      placeholders={[]}
      hasOutput={false}
      password=""
      confirmPassword=""
      passwordProblem={null}
      onPasswordChange={() => {}}
      onConfirmPasswordChange={() => {}}
    />,
  );
}

describe("RedactionPanel format notice (DEV-23)", () => {
  beforeEach(() => {
    useSettingsStore.setState({
      mode: "reversible",
      replacementMode: { kind: "labelled", prefix: "RDT" },
    } as never);
  });

  // D-138: PDF was the unrated example here; an image is the one that remains.
  test("a labelled reversible image job is told rehydration is unavailable", () => {
    useDocumentStore.setState({ fileType: "png" } as never);
    renderPanel();
    expect(screen.getByText(/format \(PNG\) is not rated for rehydration/)).toBeInTheDocument();
    expect(screen.queryByText(/Rehydration workflow\./)).toBeNull();
  });

  test("a labelled reversible PDF job is offered the rehydration workflow", () => {
    useDocumentStore.setState({ fileType: "pdf" } as never);
    renderPanel();
    expect(screen.getByText(/Rehydration workflow\./)).toBeInTheDocument();
    expect(screen.queryByText(/not rated for rehydration/)).toBeNull();
  });

  test("a labelled reversible DOCX job is offered the rehydration workflow", () => {
    useDocumentStore.setState({ fileType: "docx" } as never);
    renderPanel();
    expect(screen.getByText(/Rehydration workflow\./)).toBeInTheDocument();
    expect(screen.queryByText(/not rated for rehydration/)).toBeNull();
  });

  test("a fixed-tag reversible job keeps the replacement-mode notice only", () => {
    useSettingsStore.setState({ replacementMode: { kind: "fixed", tag: "[RDT]" } } as never);
    useDocumentStore.setState({ fileType: "pdf" } as never);
    renderPanel();
    expect(screen.getByText(/Rehydration requires/)).toBeInTheDocument();
    expect(screen.queryByText(/not rated for rehydration/)).toBeNull();
  });
});
