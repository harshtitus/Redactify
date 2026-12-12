/**
 * One candidate in the review list (brief Task 5).
 *
 * The row shows the masked value and its length (never the value itself, DEV-1,
 * D-86), context excerpts with every value masked, what kind of thing the
 * detector thinks it is, the
 * score and occurrence count that justify that belief, and the reasons behind
 * the score. The label field is editable because the suggestion is only a
 * starting point, and it is the label -- not the value -- that ends up in the
 * output as `[RDT-<label>-0001]`.
 */

import { useId } from "react";

import { KIND_LABELS, maskedValue, type Candidate } from "../../types/candidates";
import { MAX_LABEL_LEN } from "../../types/rules";

interface CandidateRowProps {
  candidate: Candidate;
  selected: boolean;
  label: string;
  /** Why the label cannot be used, or null when it can. */
  labelProblem: string | null;
  /**
   * The linked candidate to offer with an "also tick" hint, or null when there
   * is none, or the user already ticked it.
   */
  partner: Candidate | null;
  onToggle: (index: number) => void;
  onLabelChange: (index: number, label: string) => void;
  onIgnore: (index: number) => void;
  onTickPartner: (index: number) => void;
}

export function CandidateRow({
  candidate,
  selected,
  label,
  labelProblem,
  partner,
  onToggle,
  onLabelChange,
  onIgnore,
  onTickPartner,
}: CandidateRowProps): JSX.Element {
  const labelId = useId();
  const problemId = useId();
  const name = `${KIND_LABELS[candidate.kind]} candidate ${candidate.index + 1}`;

  return (
    <li className="candidate">
      <div className="candidate__head">
        <input
          type="checkbox"
          className="switch"
          checked={selected}
          aria-label={`Include ${name}`}
          onChange={() => onToggle(candidate.index)}
        />
        <span
          className="candidate__value"
          aria-label={`Masked value, ${candidate.value_length} characters`}
        >
          {maskedValue(candidate.value_length)}
        </span>
        <span className="candidate__length">{candidate.value_length} characters</span>
        <span className="candidate__kind">{KIND_LABELS[candidate.kind]}</span>
        <span className="candidate__score" title="Detector score">
          {candidate.score.toFixed(2)}
        </span>
        <span className="candidate__count" title="Occurrences in the document">
          ×{candidate.count}
        </span>
        <button
          type="button"
          className="candidate__ignore ghost"
          aria-label={`Ignore ${name}`}
          onClick={() => onIgnore(candidate.index)}
        >
          ignore
        </button>
      </div>

      {candidate.excerpts.length > 0 && (
        <ul className="candidate__excerpts" aria-label={`Context for ${name}`}>
          {candidate.excerpts.map((excerpt, position) => (
            <li key={position}>{excerpt}</li>
          ))}
        </ul>
      )}

      {candidate.reasons.length > 0 && (
        <p className="candidate__reasons">Signals: {candidate.reasons.join(", ")}</p>
      )}

      <div className="candidate__foot">
        <label className="visually-hidden" htmlFor={labelId}>
          Label for {name}
        </label>
        <input
          id={labelId}
          className="candidate__label"
          type="text"
          value={label}
          placeholder="e.g. NAME"
          autoComplete="off"
          spellCheck={false}
          maxLength={MAX_LABEL_LEN}
          aria-invalid={labelProblem !== null}
          aria-describedby={labelProblem === null ? undefined : problemId}
          onChange={(event) => onLabelChange(candidate.index, event.target.value)}
        />
        {partner !== null && (
          <button
            type="button"
            className="candidate__link ghost"
            onClick={() => onTickPartner(partner.index)}
          >
            also tick {KIND_LABELS[partner.kind]} candidate {partner.index + 1}
          </button>
        )}
        {labelProblem !== null && (
          <span id={problemId} className="candidate__blocked" role="alert">
            {labelProblem}
          </span>
        )}
      </div>
    </li>
  );
}
