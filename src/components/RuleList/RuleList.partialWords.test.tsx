// src/components/RuleList/RuleList.partialWords.test.tsx
/**
 * Requirement: owner decision D-76 (P4): when a literal rule also matches
 * inside other words, say so with a count and examples and offer whole-word
 * matching for that rule; the default stays "match anywhere".
 * Technique: equivalence_partitioning, boundary_value_analysis
 * Oracle: Independent - hand-counted occurrences in a fixed synthetic text
 * Synthetic data: synthetic sentences
 */

import { fireEvent, render, screen } from "@testing-library/react";
import { RuleList } from "./RuleList";
import { partialWordMatches } from "../../services/partialWordMatches";
import { useRuleStore } from "../../stores/ruleStore";
import { useDocumentStore } from "../../stores/documentStore";
import type { RedactionRule } from "../../types/rules";

function rule(overrides: Partial<RedactionRule> = {}): RedactionRule {
  return {
    id: "r-the",
    name: "the",
    pattern: "the",
    match_type: "literal",
    case_sensitive: false,
    whole_word: false,
    enabled: true,
    replacement: null,
    category: "custom",
    priority: 0,
    confidence: null,
    label: null,
    ...overrides,
  } as RedactionRule;
}

// "the" stands alone twice ("The", "the"); it is inside "their", "other",
// "Furthermore" and "bathe" -- four times, four distinct words.
const TEXT = "The plan: their other offer. Furthermore, the dogs bathe.";

describe("partialWordMatches", () => {
  test("counts only the matches inside longer words, with distinct examples", () => {
    expect(partialWordMatches(rule(), [TEXT])).toEqual({
      count: 4,
      examples: ["their", "other", "Furthermore"],
    });
  });

  test("a whole-word, regex, disabled or empty rule is not flagged", () => {
    expect(partialWordMatches(rule({ whole_word: true }), [TEXT]).count).toBe(0);
    expect(
      partialWordMatches(rule({ match_type: "regex" } as Partial<RedactionRule>), [TEXT]).count,
    ).toBe(0);
    expect(partialWordMatches(rule({ enabled: false }), [TEXT]).count).toBe(0);
    expect(partialWordMatches(rule({ pattern: "" }), [TEXT]).count).toBe(0);
  });

  test("a case-sensitive rule only counts its own case", () => {
    // "The" at the start is a whole word; no capitalised partial match exists.
    expect(partialWordMatches(rule({ pattern: "The", case_sensitive: true }), [TEXT]).count).toBe(
      0,
    );
  });

  test("a pattern found only as whole words is not flagged", () => {
    expect(partialWordMatches(rule({ pattern: "plan" }), [TEXT]).count).toBe(0);
  });
});

describe("RuleList partial-word warning", () => {
  beforeEach(() => {
    useDocumentStore.setState({
      preview: {
        filename: "synthetic.txt",
        segments: [{ segment_id: "s1", segment_type: "text", page: 1, content: TEXT }],
      },
    });
  });

  test("shows the count and examples, and the button sets whole-word on that rule only", async () => {
    const setWholeWord = vi.fn().mockResolvedValue(undefined);
    useRuleStore.setState({
      activeRules: [rule(), rule({ id: "r-plan", pattern: "plan", name: "plan" })],
      matches: [],
      setWholeWord,
    });
    render(<RuleList />);

    const note = screen.getByTestId("partial-words-r-the");
    expect(note).toHaveTextContent("Also matches inside 4 other words: their, other, Furthermore…");
    expect(screen.queryByTestId("partial-words-r-plan")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Match whole words only for the" }));
    expect(setWholeWord).toHaveBeenCalledWith("r-the");
    expect(setWholeWord).toHaveBeenCalledTimes(1);
  });

  test("no document open: no warning", () => {
    useDocumentStore.setState({ preview: null });
    useRuleStore.setState({ activeRules: [rule()], matches: [] });
    render(<RuleList />);
    expect(screen.queryByTestId("partial-words-r-the")).not.toBeInTheDocument();
  });
});
