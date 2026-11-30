// src/components/MatchViewer/MatchViewer.evidence.test.tsx
/**
 * Requirement: TRD 1.4 section 17.1 (DEF-4, D-115): evidence is available on
 * explicit request behind a settings toggle, and the preset is shown.
 * Technique: state_transition_testing
 * Oracle: Independent - verifies DOM text and the service argument
 * Synthetic data: masked excerpt only; no value exists here
 */

import { fireEvent, render, screen } from '@testing-library/react';
import { MatchViewer } from './MatchViewer';
import * as service from '../../services/redactionService';
import { useSettingsStore } from '../../stores/settingsStore';

vi.mock('../../services/redactionService', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../services/redactionService')>();
  return { ...actual, getMatchEvidence: vi.fn() };
});

const MATCH = {
  match_id: 's1-0',
  rule_id: 'preset:financial:fin-credit-card',
  location: { kind: 'text_offset', start: 0, end: 19 },
  replacement: '',
  confidence: 0.95,
  preset_id: 'financial',
  confidence_band: 'high',
  confidence_kind: 'validator',
} as const;

describe('MatchViewer evidence (DEF-4)', () => {
  test('no Evidence button while the setting is off', () => {
    useSettingsStore.setState({ showMatchEvidence: false } as never);
    const { container } = render(<MatchViewer matches={[MATCH as never]} page={1} />);
    expect(screen.queryByRole('button', { name: /Evidence/ })).toBeNull();
    expect(container.querySelector('.match-list__preset')).toHaveTextContent('financial');
  });

  test('with the setting on, evidence is fetched for that match and shown', async () => {
    useSettingsStore.setState({ showMatchEvidence: true } as never);
    vi.mocked(service.getMatchEvidence).mockResolvedValueOnce({
      match_id: 's1-0',
      rule_id: MATCH.rule_id,
      pattern_kind: 'regex',
      pattern: '\\d{4}',
      validator: 'luhn',
      validator_passed: true,
      context_excerpt: 'Pay •••• now',
      ocr_confidence: null,
    });
    render(<MatchViewer matches={[MATCH as never]} page={1} />);
    fireEvent.click(screen.getByRole('button', { name: 'Evidence for s1-0' }));
    expect(await screen.findByText(/luhn passed/)).toBeInTheDocument();
    expect(service.getMatchEvidence).toHaveBeenCalledWith('s1-0');
  });
});
