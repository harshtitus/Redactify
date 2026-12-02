/**
 * Requirement: GUI evaluation H4 - the preview note matches what the backend
 * does. The source preview masks values the active rules detected (DEV-28,
 * D-87), so the note must not say they are "still in place".
 * Technique: requirements_based_testing
 * Oracle: Independent - DOM text
 * Synthetic data: synthetic text only
 */
import { act, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";

import { useDocumentStore } from "../../stores/documentStore";
import { useRuleStore } from "../../stores/ruleStore";
import type { MatchResult } from "../../types/redaction";
import { DocumentPreview } from "./DocumentPreview";

describe("DocumentPreview note about detected values", () => {
  beforeEach(() => {
    act(() => {
      useDocumentStore.setState({
        sourcePath: "C:/synthetic/a.txt",
        fileName: "a.txt",
        fileType: "txt",
        fileSize: 10,
        pageCount: 1,
        preview: {
          filename: "a.txt",
          segments: [
            { segment_id: "s1", segment_type: "text", page: 1, content: "plain ••••• text" },
          ],
        },
      } as never);
    });
  });

  it("says detected values are hidden and undetected text is shown as written", () => {
    act(() => {
      useRuleStore.setState({
        matches: [
          {
            match_id: "m1",
            rule_id: "r",
            replacement: "[RDT]",
            confidence: 1,
            location: { kind: "text", segment_id: "s1", start: 6, end: 11 },
          } as unknown as MatchResult,
        ],
      } as never);
    });
    render(<DocumentPreview />);
    const note = screen.getByText(/hidden in this preview/);
    expect(note).toHaveTextContent(/shown as •/);
    expect(note).toHaveTextContent(/shown as written/);
    expect(screen.queryByText(/still in place/)).not.toBeInTheDocument();
  });
});
