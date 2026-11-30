// src/components/ActionBar/ActionBar.verify.test.tsx
/**
 * Requirement: UI spec section 14; owner change 2026-11-29: "Verify Redaction"
 * is greyed out with no file loaded, stays greyed out once a file is loaded,
 * and is available only after the document has been redacted.
 * Technique: state_transition_testing
 * Oracle: Independent - verifies the button's disabled state in the DOM
 *
 * The app passes `hasOutput` as "a redacted output exists" (outputPath set by
 * a redaction job). A restore used to set outputPath to the RESTORED file,
 * which enabled this button with no redaction done; the restore windows no
 * longer do that (see RecoveryDialog.rehydrate.test.tsx).
 */

import { render, screen } from '@testing-library/react';
import { ActionBar } from './ActionBar';

function renderBar(state: { fileLoaded: boolean; redacted: boolean }) {
  return render(
    <ActionBar
      onAnalyse={vi.fn()}
      onConvert={vi.fn()}
      onExport={vi.fn()}
      onSaveRecovery={vi.fn()}
      onVerify={vi.fn()}
      setDialog={vi.fn()}
      canAnalyse={state.fileLoaded}
      canConvert={state.fileLoaded}
      hasOutput={state.redacted}
      busy={false}
      onCancel={vi.fn()}
      jobId={null}
      elapsedSeconds={0}
    />,
  );
}

const verify = () => screen.getByRole('button', { name: 'Verify Redaction' });

describe('Verify Redaction availability', () => {
  test('greyed out when no file is loaded', () => {
    renderBar({ fileLoaded: false, redacted: false });
    expect(verify()).toBeDisabled();
  });

  test('still greyed out once a file is loaded but not yet redacted', () => {
    renderBar({ fileLoaded: true, redacted: false });
    expect(verify()).toBeDisabled();
  });

  test('available once the document has been redacted', () => {
    renderBar({ fileLoaded: true, redacted: true });
    expect(verify()).toBeEnabled();
  });
});
