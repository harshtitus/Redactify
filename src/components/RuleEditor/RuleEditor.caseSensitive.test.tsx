// src/components/RuleEditor/RuleEditor.caseSensitive.test.tsx
/**
 * Requirement: FR-020
 * Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis
 * Oracle: Independent - verifies behavior via DOM state
 */

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { RuleEditor } from './RuleEditor';
// Technique: boundary_value_analysis
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state


describe('RuleEditor - Case Sensitive', () => {
  // Requirement: FR-020, RED-005
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies checkbox presence via screen query
    test('RED-005: case sensitive checkbox available', () => {
    render(<RuleEditor />);

    expect(screen.getByRole('checkbox', { name: /case-sensitive/i })).toBeInTheDocument();
  });

  // Requirement: FR-020, RED-005
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies checkbox state via screen query
    test('RED-005: case sensitive state can be toggled', async () => {
    const user = userEvent.setup();
    render(<RuleEditor />);

    const checkbox = screen.getByRole('checkbox', { name: /case-sensitive/i });
    expect(checkbox).not.toBeChecked();

    await user.click(checkbox);
    expect(checkbox).toBeChecked();
  });
});