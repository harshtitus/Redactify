/**
 * Match viewer (PRD section 9.5).
 *
 * Lists the matches on the current page. Each entry shows the rule that matched,
 * where it matched and the replacement that will be applied.
 *
 * No matched value is shown, because the backend does not send one. This is the
 * mechanism by which the preview cannot leak original content after an
 * irreversible redaction (PRD section 9.5).
 */

import { useState } from "react";

import { getMatchEvidence } from "../../services/redactionService";
import { useSettingsStore } from "../../stores/settingsStore";
import type { MatchEvidence } from "../../types/redaction";
import type { MatchResult } from "../../types/redaction";

interface MatchViewerProps {
  matches: MatchResult[];
  page: number;
}

function describeLocation(match: MatchResult): string {
  const location = match.location;
  switch (location.kind) {
    case "text_offset":
      return `characters ${location.start}–${location.end}`;
    case "pdf":
      return location.page === 0 ? "document properties" : `page ${location.page}`;
    case "spreadsheet":
      return `${location.sheet} ${location.cell}`;
    case "word":
      return `paragraph ${location.paragraph}`;
    case "power_point":
      return `slide ${location.slide}`;
    case "image":
      return location.page === null ? "image region" : `page ${location.page}`;
    default:
      return "document";
  }
}

/** Confidence band, mirroring TRD section 33. */
function confidenceLabel(confidence: number | null): string | null {
  if (confidence === null) return null;
  if (confidence >= 0.9) return "high";
  if (confidence >= 0.75) return "medium";
  return "low";
}

/**
 * True when a match is uncertain enough to need a human look.
 *
 * The requirements ask for low-confidence matches to be highlighted for review
 * (TRD section 33) rather than merely labelled, because a match the engine is
 * unsure about is exactly the one a user should check before committing to it.
 */
function needsReview(confidence: number | null): boolean {
  return confidence !== null && confidence < 0.75;
}

/** Evidence on request, behind the settings toggle (TRD 17.1, DEF-4, D-115). */
function EvidenceButton({ matchId }: { matchId: string }): JSX.Element {
  const [evidence, setEvidence] = useState<MatchEvidence | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const load = async (): Promise<void> => {
    try {
      setEvidence(await getMatchEvidence(matchId));
    } catch (error) {
      setProblem((error as Error).message);
    }
  };
  if (evidence === null) {
    return (
      <>
        <button
          type="button"
          className="ghost"
          aria-label={`Evidence for ${matchId}`}
          onClick={() => void load()}
        >
          Evidence
        </button>
        {problem !== null && <span role="alert">{problem}</span>}
      </>
    );
  }
  return (
    <span className="match-list__evidence" aria-label={`Evidence for ${matchId}`}>
      {evidence.pattern_kind}
      {evidence.pattern !== null ? `: ${evidence.pattern}` : ""}
      {evidence.validator !== null
        ? ` · ${evidence.validator} ${evidence.validator_passed === true ? "passed" : "failed"}`
        : ""}
      {" · "}…{evidence.context_excerpt}…
    </span>
  );
}

export function MatchViewer({ matches, page }: MatchViewerProps): JSX.Element {
  const showEvidence = useSettingsStore((state) => state.showMatchEvidence);
  if (matches.length === 0) {
    return <p className="empty-state">No matches on page {page}.</p>;
  }

  const uncertain = matches.filter((match) => needsReview(match.confidence)).length;

  return (
    <>
      {uncertain > 0 && (
        <p className="notice notice--warning" data-testid="low-confidence-notice" role="note">
          {uncertain === 1
            ? "1 match has low detection confidence. Check it before converting."
            : `${uncertain} matches have low detection confidence. Check them before converting.`}
        </p>
      )}

      <ul className="match-list" aria-label={`Matches on page ${page}`}>
        {matches.map((match) => {
          const band = confidenceLabel(match.confidence);
          const review = needsReview(match.confidence);
          return (
            <li
              key={match.match_id}
              className={review ? "match-list__item match-list__item--review" : "match-list__item"}
            >
              <span className="match-list__rule" title={match.rule_id}>
                {match.rule_id}
              </span>
              <span className="match-list__where">
                {band !== null && (
                  <span
                    className={`rule__badge${review ? " rule__badge--review" : ""}`}
                    title={
                      review
                        ? `Low detection confidence (${band}). Review this match before converting.`
                        : `Detection confidence: ${band}`
                    }
                  >
                    {band}
                  </span>
                )}{" "}
                {describeLocation(match)}
                {match.preset_id !== undefined && (
                  <span className="match-list__preset"> · {match.preset_id}</span>
                )}
                {showEvidence && (
                  <>
                    {" "}
                    <EvidenceButton matchId={match.match_id} />
                  </>
                )}
                {review && <span className="visually-hidden"> — needs review</span>}
              </span>
            </li>
          );
        })}
      </ul>
    </>
  );
}
