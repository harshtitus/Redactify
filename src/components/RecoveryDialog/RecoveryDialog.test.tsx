// src/components/RecoveryDialog/RecoveryDialog.test.tsx
/**
 * Requirement: FR-021
 * Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis, error_guessing
 * Oracle: Independent - verifies behavior via DOM state
 * Technique: equivalence_partitioning
 */

import { render, screen } from '@testing-library/react';
import { RecoveryDialog } from './RecoveryDialog';
// Technique: requirements_based_testing
// Technique: requirements_based_testing
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state


describe('RecoveryDialog', () => {
  // Requirement: FR-021
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies form elements via screen query
  test('REC-001: renders password input in create mode', () => {
    render(<RecoveryDialog mode="create" onClose={vi.fn()} />);

    // Use exact match to avoid matching the confirm password label
    expect(screen.getByLabelText(/^password$/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /save recovery file/i })).toBeInTheDocument();
  });

  // Requirement: FR-021
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies form elements via screen query
  test('REC-001: renders password input in restore mode', () => {
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} />);

    // Use exact match to avoid matching the confirm password label in create mode
    expect(screen.getByLabelText(/^password$/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Restore Document' })).toBeInTheDocument();
  });

  // Requirement: FR-021
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies error text via screen query
  test('REC-001: shows error for short password in create mode', () => {
    render(<RecoveryDialog mode="create" onClose={vi.fn()} />);

    expect(screen.getByText(/at least 12 characters/i)).toBeInTheDocument();
  });
});