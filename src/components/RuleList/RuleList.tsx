/**
 * Rule list (PRD section 9.4, FR-006; UI spec section 8).
 *
 * A list of the configured rules with an enable/disable toggle, a
 * "type • category" subtitle, the number of matches the last scan found for
 * each, and a remove button that asks before removing.
 *
 * `filters` narrows what is shown; it never changes what a rule matches.
 * Sorting by match count only reorders the display.
 */

import { useState } from "react";
import { useDocumentStore } from "../../stores/documentStore";
import { useRuleStore } from "../../stores/ruleStore";
import { partialWordMatches } from "../../services/partialWordMatches";
import { ConfirmDialog } from "../dialogs/ConfirmDialog";
import type { RedactionRule } from "../../types/rules";

/**
 * What a rule is shown as. A rule added from a candidate has an empty pattern
 * on this side, because its value stays in the backend (DEV-1, D-86), so its
 * name is shown instead. A preset rule is shown by name too: its pattern is a
 * long regular expression the user did not write.
 */
function shownTitle(rule: RedactionRule): string {
  const byName = rule.pattern === "" || rule.id.startsWith("preset:");
  return byName && rule.name !== "" ? rule.name : rule.pattern;
}

interface RuleListFilters {
  /** Free text matched against the pattern, name, category and match type. */
  query?: string;
  caseSensitive?: boolean;
  wholeWord?: boolean;
  regex?: boolean;
}

interface RuleListProps {
  filters?: RuleListFilters;
}

function isVisible(rule: RedactionRule, filters: RuleListFilters): boolean {
  const needle = filters.query?.trim().toLowerCase() ?? "";
  if (needle !== "") {
    const haystack =
      `${rule.pattern} ${rule.name} ${rule.category} ${rule.match_type}`.toLowerCase();
    if (!haystack.includes(needle)) return false;
  }
  if (filters.caseSensitive === true && !rule.case_sensitive) return false;
  if (filters.wholeWord === true && !rule.whole_word) return false;
  if (filters.regex === true && rule.match_type !== "regex") return false;
  return true;
}

export function RuleList({ filters = {} }: RuleListProps = {}): JSX.Element {
  const activeRules = useRuleStore((state) => state.activeRules);
  const matches = useRuleStore((state) => state.matches);
  const removeRule = useRuleStore((state) => state.removeRule);
  const toggleRule = useRuleStore((state) => state.toggleRule);
  const setWholeWord = useRuleStore((state) => state.setWholeWord);
  // The open document's text, for the "also matches inside other words"
  // warning (D-76). Only the source preview: a redacted output has no matches.
  const preview = useDocumentStore((state) => state.preview);
  const previewTexts = preview?.segments.map((segment) => segment.content) ?? [];

  const [sortByMatches, setSortByMatches] = useState(false);
  const [pendingRemoval, setPendingRemoval] = useState<RedactionRule | null>(null);

  const matchCounts = new Map<string, number>();
  for (const match of matches) {
    matchCounts.set(match.rule_id, (matchCounts.get(match.rule_id) ?? 0) + 1);
  }
  const visible = activeRules.filter((rule) => isVisible(rule, filters));
  if (sortByMatches) {
    // Array.prototype.sort is stable, so rules with equal counts keep their
    // configured order.
    visible.sort((a, b) => (matchCounts.get(b.id) ?? 0) - (matchCounts.get(a.id) ?? 0));
  }

  if (visible.length === 0) {
    return (
      <p className="empty-state">No rules yet. Add a word or phrase above, or enable a preset.</p>
    );
  }

  return (
    <>
      <div className="rules__list-header">
        <span>Rule</span>
        <button
          type="button"
          className="ghost rules__sort"
          aria-pressed={sortByMatches}
          onClick={() => setSortByMatches((on) => !on)}
          title="Sort rules by the number of matches found in the last scan"
        >
          Matches {sortByMatches ? "↓" : "↕"}
        </button>
      </div>
      <ul className="rules__list" aria-label="Configured redaction rules">
        {visible.map((rule) => {
          const found = matchCounts.get(rule.id) ?? 0;
          const partial = partialWordMatches(rule, previewTexts);
          return (
            <li key={rule.id} className="rule">
              <input
                type="checkbox"
                className="switch"
                checked={rule.enabled}
                onChange={() => void toggleRule(rule.id)}
                aria-label={`Enable ${shownTitle(rule)}`}
              />
              <span className="rule__info">
                <span
                  className={`rule__pattern${rule.enabled ? "" : " rule__pattern--disabled"}`}
                  title={rule.pattern || rule.name}
                >
                  {shownTitle(rule)}
                </span>
                <span className="rule__sub">
                  {rule.match_type} • {rule.category}
                </span>
                <span className="rule__badges">
                  {rule.match_type === "preset" && <span className="rule__badge">preset</span>}
                  {rule.case_sensitive && <span className="rule__badge">Aa</span>}
                  {rule.whole_word && <span className="rule__badge">word</span>}
                  {/*
                  The label is what a reader will see in the output, so it is shown
                  here rather than only in the editor. A rule with no label writes a
                  bare `[RDT]`, and the absence is worth making visible.
                */}
                  {rule.label !== null && rule.label !== "" && (
                    <span
                      className="rule__badge rule__badge--label"
                      title={`Written as [RDT-${rule.label}-0001] (with the default prefix)`}
                    >
                      {rule.label}
                    </span>
                  )}
                </span>
              </span>
              <span className="rule__count" title="Matches found in the last scan">
                {found}
              </span>
              <button
                type="button"
                className="ghost danger"
                onClick={() => setPendingRemoval(rule)}
                aria-label={`Remove ${shownTitle(rule)}`}
              >
                🗑
              </button>
              {partial.count > 0 && (
                <div className="rule__note" role="note" data-testid={`partial-words-${rule.id}`}>
                  <span>
                    Also matches inside {partial.count} other word{partial.count === 1 ? "" : "s"}:{" "}
                    {partial.examples.join(", ")}
                    {partial.count > partial.examples.length ? "…" : ""}
                  </span>
                  <button
                    type="button"
                    className="ghost rule__note-action"
                    onClick={() => void setWholeWord(rule.id)}
                    aria-label={`Match whole words only for ${shownTitle(rule)}`}
                  >
                    Match whole words only
                  </button>
                </div>
              )}
            </li>
          );
        })}
      </ul>
      {pendingRemoval !== null && (
        <ConfirmDialog
          title="Remove this rule?"
          body={`"${shownTitle(pendingRemoval)}" will no longer be redacted. You can add it again later.`}
          confirmLabel="Remove"
          tone="danger"
          onConfirm={() => {
            const id = pendingRemoval.id;
            setPendingRemoval(null);
            void removeRule(id);
          }}
          onCancel={() => setPendingRemoval(null)}
          data-testid="remove-rule-confirm"
        />
      )}
    </>
  );
}
