/**
 * The hand-off panel shown after a job finishes (TRD 1.4 section 6.4, DEV-21).
 *
 * For a job that wrote a recovery file it states that the file is never to be
 * uploaded. For a labelled job it also offers the optional instruction text
 * the user can copy into an external AI tool. Nothing here makes a network
 * call: the text is static and only reaches the clipboard on the user's press.
 */

import { useState } from "react";

import { NEVER_UPLOAD_NOTICE, handoffInstructions } from "./handoffText";

interface AiHandoffProps {
  /** Whether the job wrote a recovery file. */
  reversible: boolean;
  /** The tag prefix of a labelled job, or null for any other job. */
  prefix: string | null;
}

export function AiHandoff({ reversible, prefix }: AiHandoffProps): JSX.Element | null {
  const [copyStatus, setCopyStatus] = useState<string | null>(null);

  if (!reversible && prefix === null) return null;

  const text = prefix === null ? null : handoffInstructions(prefix);

  const copy = async (): Promise<void> => {
    if (text === null) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopyStatus("Instructions copied.");
    } catch {
      setCopyStatus("Copy failed. Select the text and copy it yourself.");
    }
  };

  return (
    <section className="handoff" aria-label="Sending this document to an AI tool">
      {reversible && (
        <p className="handoff__notice" role="note">
          {NEVER_UPLOAD_NOTICE}
        </p>
      )}
      {text !== null && (
        <details className="handoff__prompt">
          <summary>Instructions for an AI tool (optional)</summary>
          <pre className="handoff__text" aria-label="AI instructions">
            {text}
          </pre>
          <button type="button" onClick={() => void copy()}>
            Copy instructions
          </button>
          {copyStatus !== null && (
            <span className="handoff__status" role="status">
              {copyStatus}
            </span>
          )}
        </details>
      )}
    </section>
  );
}
