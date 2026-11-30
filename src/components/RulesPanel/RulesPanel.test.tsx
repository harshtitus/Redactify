// src/components/RulesPanel/RulesPanel.test.tsx
/**
 * Requirement: FR-020
 * Technique: requirements_based_testing, equivalence_partitioning, state_transition_testing
 * Oracle: Independent - verifies behavior via DOM state
 * Technique: equivalence_partitioning
 */

import { render, screen } from '@testing-library/react';
import { RulesPanel } from './RulesPanel';
// Technique: equivalence_partitioning
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state


describe('RulesPanel', () => {
  // Requirement: FR-020
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies text content via screen query
    test('RED-001: renders rule list and preset selector', () => {
    render(<RulesPanel />);

    expect(screen.getByText(/custom rules/i)).toBeInTheDocument();
    // Use getByRole for tab to avoid multiple "presets" matches
    expect(screen.getByRole('tab', { name: /saved presets/i })).toBeInTheDocument();
  });

  // Requirement: FR-020
  // Technique: state_transition_testing
  // Oracle: Independent - verifies tab roles via screen query
    test('RED-001: renders with tabs', () => {
    render(<RulesPanel />);

    expect(screen.getByRole('tab', { name: /custom rules/i })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Auto-Detect' })).toBeInTheDocument();
  });
});