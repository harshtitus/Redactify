/**
 * Match summary (UI spec section 11).
 *
 * The compact summary beside the document page: the total match count, a
 * breakdown by category and a per-page count that navigates the preview.
 *
 * No matched value is shown. The backend never sends one, and this component
 * reads only `rule_id` and `location`.
 */

import { useMemo } from "react";

import { PROPERTIES_LABEL } from "../DocumentPreview/previewPages";
import { useRuleStore } from "../../stores/ruleStore";
import { pageOf, type MatchResult } from "../../types/redaction";
import type { RuleCategory } from "../../types/common";

interface MatchSummaryProps {
  matches: MatchResult[];
  /** The page currently shown in the preview, highlighted in the list. */
  page: number;
  onSelectPage: (page: number) => void;
}

const CATEGORY_LABELS: Record<RuleCategory, string> = {
  custom: "Custom",
  pii: "PII",
  financial: "Financial",
  contact: "Contact",
  credential: "Credential",
  organisation: "Organisation",
  legal: "Legal",
  project: "Project",
};

export function MatchSummary({ matches, page, onSelectPage }: MatchSummaryProps): JSX.Element {
  const rules = useRuleStore((state) => state.activeRules);

  const byCategory = useMemo(() => {
    const categoryOf = new Map<string, RuleCategory>();
    for (const rule of rules) if (!categoryOf.has(rule.id)) categoryOf.set(rule.id, rule.category);
    const counts = new Map<RuleCategory, number>();
    for (const match of matches) {
      const category = categoryOf.get(match.rule_id) ?? "custom";
      counts.set(category, (counts.get(category) ?? 0) + 1);
    }
    return [...counts.entries()].sort((a, b) => b[1] - a[1]);
  }, [matches, rules]);

  const byPage = useMemo(() => {
    const counts = new Map<number, number>();
    for (const match of matches) {
      const number = pageOf(match) ?? 1;
      counts.set(number, (counts.get(number) ?? 0) + 1);
    }
    return [...counts.entries()].sort((a, b) => a[0] - b[0]);
  }, [matches]);

  return (
    <div>
      <div className="matches-title">Matches ({matches.length})</div>

      {byCategory.map(([category, count]) => (
        <div className="cat-row" key={category}>
          <span className={`swatch swatch--${category}`} aria-hidden="true" />
          {CATEGORY_LABELS[category]}
          <span className="n">{count}</span>
        </div>
      ))}

      {byPage.map(([number, count]) => (
        <button
          key={number}
          type="button"
          className="match-item"
          aria-current={number === page}
          onClick={() => onSelectPage(number)}
        >
          <span>{number === 0 ? PROPERTIES_LABEL : `Page ${number}`}</span>
          <span className="v">
            {count} {count === 1 ? "match" : "matches"}
          </span>
        </button>
      ))}
    </div>
  );
}
