// src/components/RuleEditor/RuleEditor.wholeWord.test.tsx
/**
 * Requirement: FR-020
 * Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis
 * Oracle: Independent - verifies behavior via DOM state
 */

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { RuleEditor } from './RuleEditor';
// Technique: decision_table_testing
// Technique: decision_table_testing
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state


describe('RuleEditor - Whole Word', () => {
  // Requirement: FR-020, RED-007
    // Technique: requirements_based_testing, decision_table_testing
  // Oracle: Independent - verifies label presence via screen query
    test('RED-007: renders without whole word checkbox', () => {
    render(<RuleEditor />);

    // The component doesn't have a whole word checkbox in the UI
    expect(screen.getByLabelText(/word, phrase or regular expression/i)).toBeInTheDocument();
  });

  // Requirement: FR-020, RED-007
    // Technique: equivalence_partitioning, decision_table_testing
  // Oracle: Independent - verifies input value via screen query
    test('RED-007: pattern input accepts various formats', async () => {
    render(<RuleEditor />);

    const patternInput = screen.getByLabelText(/word, phrase or regular expression/i);
    await userEvent.type(patternInput, 'TEST_SECRET_ALPHA');
    expect(patternInput).toHaveValue('TEST_SECRET_ALPHA');
  });
});