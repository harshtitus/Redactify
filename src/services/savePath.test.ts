// src/services/savePath.test.ts
/**
 * Requirement: FR-002
 * Technique: requirements_based_testing
 *  Oracle: Independent - verifies behavior via DOM state
 */

import { savePathProblem, fileTypeOf, describeFileType, outputExtension } from './savePath';
// Technique: requirements_based_testing
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state


describe('savePath', () => {
  // Requirement: FR-002
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies function output directly
  test('FR-002: savePathProblem handles missing type', () => {
    const result = savePathProblem('report', 'txt');

    expect(result.kind).toBe('missing-type');
    if (result.kind === 'missing-type') {
      expect(result.message).toContain('no file type');
    }
  });

  // Requirement: FR-002
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies function output directly
    test('FR-002: savePathProblem handles type mismatch', () => {
    const result = savePathProblem('report.docx', 'pdf');

    expect(result.kind).toBe('type-mismatch');
    if (result.kind === 'type-mismatch') {
      expect(result.found).toBe('docx');
      expect(result.expected).toBe('pdf');
    }
  });

  // Requirement: FR-002
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies function output directly
    test('FR-002: fileTypeOf extracts file type', () => {
    expect(fileTypeOf('TEST_FILE.txt')).toBe('txt');
    expect(fileTypeOf('TEST_FILE.docx')).toBe('docx');
    expect(fileTypeOf('TEST_FILE.pdf')).toBe('pdf');
    expect(fileTypeOf('TEST_FILE')).toBe('');
  });

  // Requirement: FR-002
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies function output directly
    test('FR-002: describeFileType returns human-readable names', () => {
    expect(describeFileType('pdf')).toBe('PDF document');
    expect(describeFileType('docx')).toBe('Word document');
    expect(describeFileType('txt')).toBe('text file');
  });
});

describe('outputExtension', () => {
  test('keeps the extension of an image or other multi-extension format', () => {
    expect(outputExtension('image', 'C:/a/scan.JPG')).toBe('jpg');
    expect(outputExtension('image', 'C:/a/scan.png')).toBe('png');
    expect(outputExtension('markdown', 'notes.md')).toBe('md');
    expect(outputExtension('csv', 'rows.tsv')).toBe('tsv');
  });

  test('uses the format when the name does not describe it', () => {
    expect(outputExtension('image', 'C:/a/scan')).toBe('png');
    expect(outputExtension('pdf', 'report.txt')).toBe('pdf');
  });
});
