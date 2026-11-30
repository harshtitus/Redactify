/**
 * The AI hand-off instruction text (TRD 1.4 section 6.4, DEV-21).
 *
 * Static content built in the frontend from the job's tag prefix. Redactify
 * never sends it anywhere: the user copies it and pastes it into whatever
 * external tool they choose. It carries no document value, only the tag shape.
 */

/** The instruction text for a labelled document whose tags use `prefix`. */
export function handoffInstructions(prefix: string): string {
  const shape = `[${prefix}-<LABEL>-<NNNN>]`;
  const example = `[${prefix}-PERSON-0001]`;
  return [
    `This document contains placeholder tags of the form ${shape}, for example ${example}. Follow these rules:`,
    `- Preserve every tag exactly as written, character for character.`,
    `- Do not rename, translate, reformat or split a tag.`,
    `- Do not invent, infer or substitute a value for a tag.`,
    `- Keep repeated tags identical.`,
    `- Do not remove a tag unless I explicitly ask for that content to be removed.`,
    `- Preserve the document's structure and formatting where possible.`,
    `- Return the document in its original file type where supported.`,
    `- Keep any final line starting with "redactify-job:" (or the matching HTML comment) unchanged.`,
  ].join("\n");
}

/** The notice shown whenever a job wrote a recovery file (section 6.4). */
export const NEVER_UPLOAD_NOTICE =
  "Never upload the recovery file (.rcpt) to an AI service or anywhere else. " +
  "It holds the original values and stays on this computer.";
