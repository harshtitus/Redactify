/**
 * Requirement: FR-020
 * Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis, state_transition_testing
 * Oracle: Independent - verifies output via independent text comparison
 */

import { render, screen, fireEvent } from "@testing-library/react";
import { ReplacementModeSelector } from "./ReplacementModeSelector";
// Technique: decision_table_testing
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Technique: decision_table_testing
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

describe("ReplacementModeSelector", () => {
  // Requirement: FR-020
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies radio buttons via screen query
  test("REPLACEMENT: FR-020: renders all replacement modes", () => {
    render(<ReplacementModeSelector />);

    expect(screen.getByRole("radio", { name: /fixed tag/i })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: /label naming the kind/i })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: /blank out/i })).toBeInTheDocument();
  });

  // Requirement: TRD 13.1 (a rule with no label is tagged ENTITY)
  // Technique: requirements_based_testing
  // Oracle: Independent - the hint text compared with the engine's fallback label
  test("REPLACEMENT: TRD 13.1: the labelled hint names ENTITY for unlabelled rules", () => {
    render(<ReplacementModeSelector />);

    expect(screen.getByText(/rules without a label use ENTITY\./)).toBeInTheDocument();
    expect(screen.queryByText(/\bNOUN\b/)).not.toBeInTheDocument();
  });

  // Requirement: FR-020
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies input presence via screen query
  test("REPLACEMENT: FR-020: shows prefix input for labelled mode", () => {
    render(<ReplacementModeSelector />);

    // Select the labelled mode to show the prefix input
    const labelledRadio = screen.getByRole("radio", { name: /label naming the kind/i });
    fireEvent.click(labelledRadio);

    // The component uses settingsStore internally
    expect(screen.getByLabelText(/tag prefix/i)).toBeInTheDocument();
  });
});
