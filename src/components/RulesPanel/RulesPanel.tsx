/**
 * Rules panel (UI spec section 8).
 *
 * The left-hand column: a title, source tabs with live counts, the active and
 * detected-match statistics, the rule editor, a search box, filters, and the
 * list for the selected tab.
 *
 * The tabs group rules by where they come from rather than duplicating state:
 * "Custom Rules" shows the rules the user wrote, "Auto-Detect" proposes
 * candidates for the open document, the preset tabs show the built-in presets of
 * that category, and "Saved Presets" shows any preset the backend reports as not
 * protected.
 */

import { useMemo, useRef, useState, type KeyboardEvent } from "react";

import { CandidateReview } from "../CandidateReview/CandidateReview";
import { PresetSelector } from "../PresetSelector/PresetSelector";
import { ReferenceLists } from "../ReferenceLists/ReferenceLists";
import { RuleEditor } from "../RuleEditor/RuleEditor";
import { RuleList } from "../RuleList/RuleList";
import { useRuleStore } from "../../stores/ruleStore";
import type { Preset } from "../../types/rules";

type TabId = "custom" | "suggestions" | "pii" | "financial" | "saved";

const TAB_LABELS: ReadonlyArray<{ id: TabId; label: string }> = [
  { id: "custom", label: "Custom Rules" },
  { id: "suggestions", label: "Auto-Detect" },
  { id: "pii", label: "PII Presets" },
  { id: "financial", label: "Financial Presets" },
  { id: "saved", label: "Saved Presets" },
];

const PRESET_FILTERS: Record<
  Exclude<TabId, "custom" | "suggestions">,
  (preset: Preset) => boolean
> = {
  pii: (preset) => preset.rules.some((rule) => rule.category === "pii"),
  financial: (preset) => preset.rules.some((rule) => rule.category === "financial"),
  saved: (preset) => !preset.protected,
};

const tabElementId = (id: TabId): string => `rules-tab-${id}`;
const PANEL_ID = "rules-tabpanel";

export function RulesPanel(): JSX.Element {
  const activeRules = useRuleStore((state) => state.activeRules);
  const presets = useRuleStore((state) => state.presets);
  const matches = useRuleStore((state) => state.matches);

  const [tab, setTab] = useState<TabId>("custom");
  const tabRefs = useRef<Partial<Record<TabId, HTMLButtonElement | null>>>({});
  const [query, setQuery] = useState("");
  const [caseOnly, setCaseOnly] = useState(false);
  const [wholeWordOnly, setWholeWordOnly] = useState(false);
  const [regexOnly, setRegexOnly] = useState(false);

  // "Auto-Detect" has no count here: it is not a source of rules until the user
  // adds one, and a 0 beside the tab would read as "the scan found nothing"
  // before any scan has run.
  const counts = useMemo<Partial<Record<TabId, number>>>(
    () => ({
      custom: activeRules.filter((rule) => rule.category === "custom").length,
      pii: presets.filter(PRESET_FILTERS.pii).length,
      financial: presets.filter(PRESET_FILTERS.financial).length,
      saved: presets.filter(PRESET_FILTERS.saved).length,
    }),
    [activeRules, presets],
  );

  const enabledCount = activeRules.filter((rule) => rule.enabled).length;

  /**
   * Arrow-key navigation for the tab list (WAI-ARIA Authoring Practices, Tabs
   * pattern, automatic activation). Only the selected tab is in the Tab order;
   * Left and Right move between tabs and wrap, Home and End jump to the ends.
   */
  const onTabKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number): void => {
    const last = TAB_LABELS.length - 1;
    let next: number;
    switch (event.key) {
      case "ArrowRight":
        next = index === last ? 0 : index + 1;
        break;
      case "ArrowLeft":
        next = index === 0 ? last : index - 1;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = last;
        break;
      default:
        return;
    }
    event.preventDefault();
    const target = (TAB_LABELS[next] as { id: TabId }).id;
    setTab(target);
    tabRefs.current[target]?.focus();
  };

  return (
    <>
      <h2 className="col-title" id="rules-heading">
        <span aria-hidden="true">📋</span> Redaction Rules
        <span
          className="info-dot"
          aria-hidden="true"
          title="Rules are applied on this device by the local engine."
        >
          i
        </span>
      </h2>

      <div className="tabs" role="tablist" aria-label="Rule sources">
        {TAB_LABELS.map(({ id, label }, index) => (
          <button
            key={id}
            id={tabElementId(id)}
            ref={(element) => {
              tabRefs.current[id] = element;
            }}
            type="button"
            role="tab"
            aria-selected={tab === id}
            aria-controls={PANEL_ID}
            tabIndex={tab === id ? 0 : -1}
            onKeyDown={(event) => onTabKeyDown(event, index)}
            className={`tab${tab === id ? " tab--active" : ""}`}
            onClick={() => setTab(id)}
          >
            {label}
            {counts[id] !== undefined && ` ${counts[id]}`}
          </button>
        ))}
      </div>

      <div className="stat-row">
        <div className="stat">
          <div className="num">
            <span data-testid="active-rule-count">{enabledCount}</span> / {activeRules.length}
          </div>
          <div className="label">Active Rules</div>
        </div>
        <div className="stat">
          <div className="num" data-testid="detected-match-count">
            {matches.length}
          </div>
          <div className="label">Detected Matches</div>
        </div>
      </div>

      {/* `display: contents` (see app.css) keeps the column layout exactly as it
          was while giving the tab list the tabpanel it points at. */}
      <div role="tabpanel" id={PANEL_ID} aria-labelledby={tabElementId(tab)} className="tabpanel">
        {tab === "custom" ? (
          <>
            <RuleEditor />
            <ReferenceLists />

            <div className="search-box">
              <span aria-hidden="true">🔍</span>
              <label className="visually-hidden" htmlFor="rule-search">
                Search rules
              </label>
              <input
                id="rule-search"
                type="search"
                value={query}
                placeholder="Search rules…"
                autoComplete="off"
                onChange={(event) => setQuery(event.target.value)}
              />
            </div>

            {/* These narrow the list below; they do not change what a rule
              matches. A filter that looked like an edit control would be a lie. */}
            <div className="toggle-row">
              <span>Filter:</span>
              <label htmlFor="filter-case">
                <input
                  id="filter-case"
                  type="checkbox"
                  className="switch"
                  checked={caseOnly}
                  onChange={(event) => setCaseOnly(event.target.checked)}
                />
                Case Sensitive
              </label>
              <label htmlFor="filter-word">
                <input
                  id="filter-word"
                  type="checkbox"
                  className="switch"
                  checked={wholeWordOnly}
                  onChange={(event) => setWholeWordOnly(event.target.checked)}
                />
                Whole Word
              </label>
              <label htmlFor="filter-regex">
                <input
                  id="filter-regex"
                  type="checkbox"
                  className="switch"
                  checked={regexOnly}
                  onChange={(event) => setRegexOnly(event.target.checked)}
                />
                Regex
              </label>
            </div>

            <RuleList
              filters={{
                query,
                caseSensitive: caseOnly,
                wholeWord: wholeWordOnly,
                regex: regexOnly,
              }}
            />
          </>
        ) : tab === "suggestions" ? (
          <CandidateReview />
        ) : (
          <PresetSelector filter={PRESET_FILTERS[tab]} allowImport={tab === "saved"} />
        )}
      </div>
    </>
  );
}
