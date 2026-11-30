// src/components/AiAssistDialog/AiAssistDialog.initialPaths.test.tsx
/**
 * Requirement: TRD 1.4 section 44.2.1 (rehydration offered after a failed exact restore)
 * Technique: equivalence_partitioning
 * Oracle: Independent - verifies DOM state and that no backend call is made
 * Synthetic data: synthetic paths under C:/synthetic/
 *
 * Opened from the restore dialog, the AI-assisted flow starts with the two
 * paths filled in, but runs nothing: the user still enters the password and
 * presses Reconcile, then reviews every placeholder.
 */

import { render, screen } from '@testing-library/react';
import { AiAssistDialog } from './AiAssistDialog';
import * as aiAssistedService from '../../services/aiAssistedService';

vi.mock('../../services/aiAssistedService', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../services/aiAssistedService')>();
  return { ...actual, reconcileDocument: vi.fn(), aiAssistedRestore: vi.fn() };
});

describe('AiAssistDialog initial paths', () => {
  test('the handed-over paths are filled in and nothing runs by itself', () => {
    render(
      <AiAssistDialog
        onClose={vi.fn()}
        initialReturnedPath="C:/synthetic/returned.docx"
        initialRecoveryPath="C:/synthetic/job.rcpt"
      />,
    );

    expect(screen.getByLabelText('Returned document')).toHaveValue('C:/synthetic/returned.docx');
    expect(screen.getByLabelText('Recovery file')).toHaveValue('C:/synthetic/job.rcpt');
    expect(screen.getByLabelText('Password')).toHaveValue('');
    expect(aiAssistedService.reconcileDocument).not.toHaveBeenCalled();
    expect(aiAssistedService.aiAssistedRestore).not.toHaveBeenCalled();
  });

  test('without initial paths the fields start empty, as before', () => {
    render(<AiAssistDialog onClose={vi.fn()} />);
    expect(screen.getByLabelText('Returned document')).toHaveValue('');
    expect(screen.getByLabelText('Recovery file')).toHaveValue('');
  });
});
