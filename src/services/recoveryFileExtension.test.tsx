// src/services/recoveryFileExtension.test.tsx
/**
 * Requirement: FR-021 (restore from the recovery container); the backend writes
 * recovery containers as `<output>.rcpt` (src-tauri commands::redaction).
 * Technique: equivalence_partitioning
 * Oracle: Independent - inspects the arguments handed to the native file
 *         dialog and the rendered hint text, not Redactify's own path logic
 * Synthetic data: synthetic paths under C:/synthetic/
 *
 * The frontend used to expect `.redactify`, so the Browse picker could not
 * find the `.rcpt` files the backend writes, and the hint named the wrong
 * extension.
 */

import { render, screen } from '@testing-library/react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { pickRecoveryFile } from './recoveryService';
import { savePathProblem } from './savePath';
import { RECOVERY_SUFFIX } from '../types/recovery';
import { RecoveryDialog } from '../components/RecoveryDialog/RecoveryDialog';

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), save: vi.fn() }));

describe('recovery file extension is .rcpt', () => {
  test('the Browse picker offers .rcpt files', async () => {
    vi.mocked(openDialog).mockResolvedValueOnce('C:/synthetic/job.docx.rcpt');

    const chosen = await pickRecoveryFile();

    expect(chosen).toBe('C:/synthetic/job.docx.rcpt');
    const options = vi.mocked(openDialog).mock.calls[0]?.[0] as {
      filters: { name: string; extensions: string[] }[];
    };
    expect(options.filters[0]?.extensions).toContain('rcpt');
  });

  test('the default container name and the type check use .rcpt', () => {
    expect(RECOVERY_SUFFIX).toBe('.rcpt');
    expect(savePathProblem('C:/synthetic/job.docx.rcpt', 'rcpt').kind).toBe('ok');
  });

  test('the restore dialog hint names a .rcpt file', () => {
    render(<RecoveryDialog mode="restore" onClose={vi.fn()} />);
    expect(
      screen.getByText('Add a .rcpt file — the recovery container created for this document.'),
    ).toBeInTheDocument();
    expect(screen.queryByText(/\.redactify/)).not.toBeInTheDocument();
  });
});
