// src/components/DocumentPreview/tagPattern.test.ts
/**
 * Requirement: TRD 1.4 sections 40.2 and 56 (DEV-24, D-105): the preview
 * highlights the tags the app writes with the `RDT` default, the job's own
 * prefix and the legacy `REDACTED` prefix, and not ordinary bracketed text.
 * Technique: equivalence_partitioning
 * Oracle: Independent - compares regex matches with hand-written expectations
 * Synthetic data: synthetic tags only
 */

import { tagPattern } from './DocumentPreview';

const found = (text: string, prefix = 'RDT', fixed = '[RDT]'): string[] =>
  [...text.matchAll(tagPattern(prefix, fixed))].map((match) => match[0]);

describe('tagPattern (DEV-24)', () => {
  test('labelled and fixed RDT tags are highlighted', () => {
    expect(found('A [RDT-SSN-0001] and [RDT] and [RDT-AU-TFN-0012].')).toEqual([
      '[RDT-SSN-0001]',
      '[RDT]',
      '[RDT-AU-TFN-0012]',
    ]);
  });

  test('a custom prefix and the legacy prefix are both recognised', () => {
    expect(found('[ACME-NAME-0003] [REDACTED-SSN-0001]', 'ACME', '[RDT]')).toEqual([
      '[ACME-NAME-0003]',
      '[REDACTED-SSN-0001]',
    ]);
  });

  test('ordinary bracketed text is not a tag', () => {
    expect(found('See [NOTE] and [1] and [RDT-SSN] and [RDTX].')).toEqual([]);
  });

  test('an empty prefix highlights the short form', () => {
    expect(found('[SSN-0001] here', '', '[RDT]')).toEqual(['[SSN-0001]']);
  });
});
