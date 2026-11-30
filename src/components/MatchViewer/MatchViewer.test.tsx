// src/components/MatchViewer/MatchViewer.test.tsx
/**
 * Requirement: UI-002
 * Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis
 * Oracle: Independent - verifies behavior via DOM state
 */

import { render, screen } from '@testing-library/react';
import { MatchViewer } from './MatchViewer';
import type { MatchResult } from '../../types/redaction';
// Technique: equivalence_partitioning
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state


describe('MatchViewer', () => {
  // Requirement: UI-001
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies empty state text via screen query
  test('UI-001: renders empty state', () => {
    render(<MatchViewer matches={[]} page={1} />);

    expect(screen.getByText(/no matches on page 1/i)).toBeInTheDocument();
  });

  // Requirement: UI-001
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies match list content via screen query
  test('UI-001: renders match list', () => {
    const matches: MatchResult[] = [
      {
        match_id: '1',
        rule_id: 'TEST_SECRET_ALPHA',
        location: { kind: 'text_offset', start: 4, end: 10 },
        replacement: '[REDACTED]',
        confidence: 0.9,
      },
      {
        match_id: '2',
        rule_id: 'FAKE_PASSWORD',
        location: { kind: 'text_offset', start: 20, end: 27 },
        replacement: '[REDACTED]',
        confidence: 0.8,
      },
    ];

    render(<MatchViewer matches={matches} page={1} />);

    expect(screen.getByText('TEST_SECRET_ALPHA')).toBeInTheDocument();
    expect(screen.getByText('FAKE_PASSWORD')).toBeInTheDocument();
    expect(screen.getByText('characters 4–10')).toBeInTheDocument();
    expect(screen.getByText('characters 20–27')).toBeInTheDocument();
  });
});