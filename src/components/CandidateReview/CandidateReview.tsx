/**
 * Candidate review (brief Task 5, UI spec section 8).
 *
 * The "Auto-Detect" tab: the user scans the open document, the engine proposes
 * the values it believes are worth hiding, and the user decides. Nothing is
 * redacted by a scan -- a ticked row becomes an ordinary rule, an unticked one
 * is left alone, and an ignored one is only hidden from this list.
 *
 * TRD 17 and 54.6 (DEV-1, D-86): no candidate value reaches this component.
 * Each row shows the kind, length and masked context excerpts; a ticked row is
 * added as a rule with the candidate's sealed id and an empty pattern, and the
 * backend fills the pattern in. The label check that needs the value (a label
 * must not print it) runs in the backend when the rule is validated.
 */

import { useEffect, useMemo, useState } from "react";

import { CandidateRow } from "./CandidateRow";
import { groupLinks, partnerOf } from "./grouping";
import { scanCandidates } from "../../services/candidateService";
import { saveCustomPreset } from "../../services/ruleService";
import { useApplicationStore } from "../../stores/applicationStore";
import { useDocumentStore } from "../../stores/documentStore";
import { useRuleStore } from "../../stores/ruleStore";
import {
  ALL_CANDIDATE_KINDS,
  DEFAULT_CANDIDATE_OPTIONS,
  KIND_LABELS,
  candidateRuleName,
  categoryForKind,
  type Candidate,
  type CandidateKind,
} from "../../types/candidates";
import {
  createRuleDraft,
  isValidLabel,
  type RedactionRule,
} from "../../types/rules";

/**
 * The score floor asked of the backend, as opposed to the one applied to the
 * list.
 *
 * The backend applies `min_score` before it returns anything, so asking for the
 * slider's value would mean a round trip per slider move, and a candidate the
 * user lowered the slider to see could never appear at all. The scan therefore
 * asks for everything and the floor is applied here.
 */
const SCAN_SCORE_FLOOR = 0;

/** Candidates at or above this score start ticked; the rest start unticked. */
const PRE_TICK_SCORE = 0.8;

/** Why a label cannot be used, or null when it can. */
function labelProblemFor(label: string): string | null {
  if (!isValidLabel(label)) {
    return "Use letters, digits and hyphens only, up to 32 characters.";
  }
  return null;
}

/** Whether a candidate matches the search box. */
function matchesQuery(candidate: Candidate, label: string, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (needle === "") return true;
  return [
    ...candidate.excerpts,
    KIND_LABELS[candidate.kind],
    label,
    candidate.suggested_label,
    ...candidate.reasons,
  ]
    .join(" ")
    .toLowerCase()
    .includes(needle);
}

/**
 * The rule a ticked candidate becomes.
 *
 * Built from the shared draft helper so it cannot drift from the rules the
 * editor writes, then adjusted to what a suggestion is: a whole-word literal
 * (the detector found a word, not a pattern) in the category its kind belongs
 * to, carrying the detector's score as its confidence.
 */
function ruleFor(candidate: Candidate, label: string): RedactionRule {
  const trimmed = label.trim();
  return {
    ...createRuleDraft("", false, trimmed === "" ? null : trimmed),
    // The sealed id the scan issued. The pattern stays empty: the backend fills
    // it in from the value it kept (DEV-1, D-86).
    id: candidate.rule_id,
    name: candidateRuleName(candidate),
    whole_word: true,
    category: categoryForKind(candidate.kind),
    confidence: candidate.score,
  };
}

function withToggled(current: ReadonlySet<number>, index: number): ReadonlySet<number> {
  const next = new Set(current);
  if (next.has(index)) {
    next.delete(index);
  } else {
    next.add(index);
  }
  return next;
}

export function CandidateReview(): JSX.Element {
  const documentOpen = useDocumentStore((state) => state.sourcePath !== null);
  const addRule = useRuleStore((state) => state.addRule);
  const setError = useApplicationStore((state) => state.setError);

  const [candidates, setCandidates] = useState<Candidate[]>([]);
  const [scanned, setScanned] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [minScore, setMinScore] = useState(DEFAULT_CANDIDATE_OPTIONS.min_score);
  const [kinds, setKinds] = useState<ReadonlySet<CandidateKind>>(
    () => new Set(ALL_CANDIDATE_KINDS),
  );
  const [query, setQuery] = useState("");
  // TRD 59.3 (D-121): an optional rule with a stated false-positive risk.
  const [nameSequences, setNameSequences] = useState(false);
  const [selected, setSelected] = useState<ReadonlySet<number>>(() => new Set());
  const [ignored, setIgnored] = useState<ReadonlySet<number>>(() => new Set());
  const [labels, setLabels] = useState<Readonly<Record<number, string>>>({});
  const [presetName, setPresetName] = useState("");
  const [status, setStatus] = useState<string | null>(null);

  // Candidates belong to one document's scan, so they do not outlive it.
  useEffect(() => {
    if (documentOpen) return;
    setCandidates([]);
    setScanned(false);
    setSelected(new Set());
    setIgnored(new Set());
    setLabels({});
    setStatus(null);
  }, [documentOpen]);

  const labelOf = (candidate: Candidate): string =>
    labels[candidate.index] ?? candidate.suggested_label;

  const visible = useMemo(
    () =>
      candidates.filter(
        (candidate) =>
          !ignored.has(candidate.index) &&
          kinds.has(candidate.kind) &&
          candidate.score >= minScore &&
          matchesQuery(candidate, labels[candidate.index] ?? candidate.suggested_label, query),
      ),
    [candidates, ignored, kinds, labels, minScore, query],
  );

  const links = useMemo(() => groupLinks(candidates), [candidates]);

  const ticked = candidates.filter((candidate) => selected.has(candidate.index));
  const addable = ticked.filter(
    (candidate) => labelProblemFor(labelOf(candidate)) === null,
  );
  const blocked = ticked.length - addable.length;

  const toggle = (index: number): void => {
    setSelected((current) => withToggled(current, index));
    setStatus(null);
  };

  const toggleKind = (kind: CandidateKind): void => {
    setKinds((current) => {
      const next = new Set(current);
      if (next.has(kind)) {
        next.delete(kind);
      } else {
        next.add(kind);
      }
      return next;
    });
  };

  const scan = async (): Promise<void> => {
    setScanning(true);
    setStatus(null);
    setError(null);
    try {
      const found = await scanCandidates({
        ...DEFAULT_CANDIDATE_OPTIONS,
        min_score: SCAN_SCORE_FLOOR,
        name_sequences: nameSequences,
      });
      setCandidates(found);
      setScanned(true);
      // The backend now masks these values in the source preview (DEV-28).
      const documents = useDocumentStore.getState();
      if (documents.previewIsSource) void documents.loadPreview(null);
      setLabels({});
      // A fresh scan renumbers the candidates, so an index ignored in the
      // previous scan would hide a different row now.
      setIgnored(new Set());
      setSelected(
        new Set(found.filter((candidate) => candidate.score >= PRE_TICK_SCORE).map((c) => c.index)),
      );
    } catch (error) {
      setError(error as Error);
    } finally {
      setScanning(false);
    }
  };

  const ignore = (index: number): void => {
    setIgnored((current) => new Set(current).add(index));
    // A hidden row must not stay ticked: it would still be added, and the user
    // could no longer see or untick it.
    setSelected((current) => {
      const next = new Set(current);
      next.delete(index);
      return next;
    });
  };

  const selectAll = (): void => {
    // Both buttons work on the rows currently listed, so filtering first is how
    // a large document is worked through in batches.
    setSelected((current) => {
      const next = new Set(current);
      for (const candidate of visible) next.add(candidate.index);
      return next;
    });
    setStatus(null);
  };

  const selectNone = (): void => {
    setSelected((current) => {
      const next = new Set(current);
      for (const candidate of visible) next.delete(candidate.index);
      return next;
    });
    setStatus(null);
  };

  const addSelected = async (): Promise<void> => {
    const rows = addable;
    const before = useRuleStore.getState().activeRules.length;
    for (const candidate of rows) {
      // Sequential, not parallel: each add re-sends the whole rule set, so two
      // adds in flight at once would race and one of them would be lost.
      await addRule(ruleFor(candidate, labelOf(candidate)));
    }
    // The store reports the rules it actually holds, so this counts the adds
    // that survived validation rather than the ones that were attempted.
    const added = useRuleStore.getState().activeRules.length - before;
    setSelected((current) => {
      const next = new Set(current);
      for (const candidate of rows) next.delete(candidate.index);
      return next;
    });
    setStatus(`Added ${added} rule(s).`);
  };

  const saveAsPreset = async (): Promise<void> => {
    const name = presetName.trim();
    if (name === "" || addable.length === 0) return;
    try {
      // Only the ticked rows are sent. A candidate the user left unticked must
      // not travel into a preset that will redact documents later.
      await saveCustomPreset(
        name,
        addable.map((candidate) => ruleFor(candidate, labelOf(candidate))),
      );
      setStatus(`Saved ${addable.length} rule(s) as the “${name}” preset.`);
    } catch (error) {
      setError(error as Error);
    }
  };

  return (
    <div className="candidates">
      <div className="candidates__scan">
        <button
          type="button"
          className="primary"
          onClick={() => void scan()}
          disabled={!documentOpen || scanning}
        >
          {scanning ? "Scanning…" : "Scan document"}
        </button>
        <span className="candidates__note">
          {documentOpen
            ? "Candidates stay in this window. Nothing is redacted until you add a rule."
            : "Open a document to scan it."}
        </span>
        <label className="candidates__option">
          <input
            id="candidate-name-sequences"
            type="checkbox"
            checked={nameSequences}
            onChange={(event) => setNameSequences(event.target.checked)}
          />
          Also propose capitalised word sequences as names (may also propose places and headings)
        </label>
      </div>

      {scanned && (
        <>
          <div className="candidates__kinds" role="group" aria-label="Filter by kind">
            {ALL_CANDIDATE_KINDS.map((kind) => (
              <button
                key={kind}
                type="button"
                className="candidate-kind"
                aria-pressed={kinds.has(kind)}
                onClick={() => toggleKind(kind)}
              >
                {KIND_LABELS[kind]}
              </button>
            ))}
          </div>

          <div className="candidates__score">
            <label htmlFor="candidate-min-score">Minimum score</label>
            <input
              id="candidate-min-score"
              type="range"
              min={0}
              max={0.99}
              step={0.01}
              value={minScore}
              onChange={(event) => setMinScore(Number(event.target.value))}
            />
            <span className="muted" data-testid="candidate-min-score-value">
              {minScore.toFixed(2)}
            </span>
          </div>

          <div className="search-box">
            <span aria-hidden="true">🔍</span>
            <label className="visually-hidden" htmlFor="candidate-search">
              Search candidates
            </label>
            <input
              id="candidate-search"
              type="search"
              value={query}
              placeholder="Search candidates…"
              autoComplete="off"
              onChange={(event) => setQuery(event.target.value)}
            />
          </div>

          <div className="candidates__actions">
            <button type="button" onClick={selectAll}>
              Select all
            </button>
            <button type="button" onClick={selectNone}>
              Select none
            </button>
            {ignored.size > 0 && (
              <button type="button" onClick={() => setIgnored(new Set())}>
                Restore ignored ({ignored.size})
              </button>
            )}
          </div>

          <p className="candidates__summary" data-testid="candidate-summary">
            Showing {visible.length} of {candidates.length} candidate(s).
          </p>

          {visible.length === 0 ? (
            <p className="empty-state">
              {candidates.length === 0
                ? "No candidates found in this document."
                : "No candidates match the current filters."}
            </p>
          ) : (
            <ul className="candidate-list" aria-label="Suggested terms">
              {visible.map((candidate) => {
                const partner = partnerOf(candidate, visible, links);
                return (
                  <CandidateRow
                    key={candidate.index}
                    candidate={candidate}
                    selected={selected.has(candidate.index)}
                    label={labelOf(candidate)}
                    labelProblem={labelProblemFor(labelOf(candidate))}
                    partner={partner !== undefined && !selected.has(partner.index) ? partner : null}
                    onToggle={toggle}
                    onLabelChange={(index, label) =>
                      setLabels((current) => ({ ...current, [index]: label }))
                    }
                    onIgnore={ignore}
                    onTickPartner={toggle}
                  />
                );
              })}
            </ul>
          )}

          <div className="candidates__add">
            <button
              type="button"
              className="primary"
              onClick={() => void addSelected()}
              disabled={addable.length === 0}
            >
              Add selected ({addable.length})
            </button>
            <label className="visually-hidden" htmlFor="candidate-preset-name">
              Preset name
            </label>
            <input
              id="candidate-preset-name"
              type="text"
              value={presetName}
              placeholder="Preset name"
              autoComplete="off"
              onChange={(event) => setPresetName(event.target.value)}
            />
            <button
              type="button"
              onClick={() => void saveAsPreset()}
              disabled={addable.length === 0 || presetName.trim() === ""}
            >
              Save selection as preset
            </button>
          </div>

          {/*
            A ticked row with an unusable label is not added and is not saved.
            Saying so is the difference between "the button did nothing" and a
            row the user can fix.
          */}
          {blocked > 0 && (
            <p className="notice notice--warning" role="status">
              {blocked} ticked row(s) have a label that cannot be used and will not be added.
            </p>
          )}

          {status !== null && (
            <p className="notice notice--success" role="status">
              {status}
            </p>
          )}
        </>
      )}
    </div>
  );
}
