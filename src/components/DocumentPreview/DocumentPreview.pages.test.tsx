/**
 * Requirement: the page counter and the match list use the document's real
 * pages; the properties block is its own view, not "page 0" or an extra page.
 * Technique: requirements_based_testing
 * Oracle: Independent - DOM text
 * Synthetic data: synthetic text only
 */
import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';

import { useDocumentStore } from '../../stores/documentStore';
import { useRuleStore } from '../../stores/ruleStore';
import type { MatchResult } from '../../types/redaction';
import { DocumentPreview } from './DocumentPreview';

const match = (id: string, page: number): MatchResult =>
  ({
    id,
    rule_id: 'rule-x',
    confidence: 0.95,
    location: { kind: 'pdf', page, bounds: { x: 0, y: 0, width: 0, height: 0 } },
  }) as unknown as MatchResult;

const segment = (segment_id: string, segment_type: string, content: string, page: number) => ({
  segment_id,
  segment_type,
  page,
  content,
});

describe('DocumentPreview pages', () => {
  beforeEach(() => {
    act(() => {
      useDocumentStore.setState({
        sourcePath: 'C:/synthetic/a.pdf',
        fileName: 'a.pdf',
        fileType: 'pdf',
        fileSize: 100,
        pageCount: 3,
        preview: {
          filename: 'a.pdf',
          // Page 2 has no text; the properties block comes last.
          segments: [
            segment('page1', 'pdf_text', 'first page text', 1),
            segment('page3', 'pdf_text', 'third page text', 2),
            segment('doc-metadata', 'pdf_metadata', 'Title: synthetic title', 3),
          ],
        },
      } as never);
      useRuleStore.setState({
        matches: [match('a', 0), match('b', 1), match('c', 3)],
      } as never);
    });
  });

  it('does not count the properties block as a page', () => {
    render(<DocumentPreview />);
    expect(screen.getByText('1 / 2')).toBeInTheDocument();
  });

  it('labels the properties row instead of "Page 0" and opens it', () => {
    render(<DocumentPreview />);
    expect(screen.queryByText('Page 0')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Document properties/ }));
    expect(screen.getByText(/synthetic title/)).toBeInTheDocument();
  });

  it('opens the page a row names, even when an earlier page has no text', () => {
    render(<DocumentPreview />);
    fireEvent.click(screen.getByRole('button', { name: /Page 3/ }));
    expect(screen.getByText(/third page text/)).toBeInTheDocument();
    expect(screen.getByText('2 / 2')).toBeInTheDocument();
  });
});
