// src/components/ActionBar/ActionBar.upgrade.test.tsx
/**
 * Requirement: TRD 1.4 section 48.5.5 (migration is an explicit user action), RFV-07
 * Technique: equivalence_partitioning, state_transition_testing
 * Oracle: Independent - verifies DOM state and the dialog mode requested
 * Synthetic data: none (no document content involved)
 *
 * The upgrade action opens the upgrade dialog only where it can succeed: while
 * the format 4 writer is disabled it is offered disabled, with the reason.
 */

import { fireEvent, render, screen } from '@testing-library/react';
import { ActionBar } from './ActionBar';

function renderBar(canUpgradeRecovery: boolean | undefined, setDialog = vi.fn()) {
  render(
    <ActionBar
      onAnalyse={vi.fn()}
      onConvert={vi.fn()}
      onExport={vi.fn()}
      onSaveRecovery={vi.fn()}
      onVerify={vi.fn()}
      onCancel={vi.fn()}
      setDialog={setDialog}
      {...(canUpgradeRecovery !== undefined && { canUpgradeRecovery })}
      canAnalyse={false}
      canConvert={false}
      hasOutput={false}
      busy={false}
      jobId={null}
      elapsedSeconds={0}
    />,
  );
  return setDialog;
}

describe('ActionBar upgrade recovery file', () => {
  test('disabled with the reason while the format 4 writer is off (the default)', () => {
    renderBar(undefined);
    const button = screen.getByRole('button', { name: 'Upgrade Recovery File' });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute('title', expect.stringMatching(/independent security review/i));
  });

  test('enabled when the build writes format 4, and opens the upgrade dialog', () => {
    const setDialog = renderBar(true);
    const button = screen.getByRole('button', { name: 'Upgrade Recovery File' });
    expect(button).toBeEnabled();
    fireEvent.click(button);
    expect(setDialog).toHaveBeenCalledWith('upgrade');
  });
});
