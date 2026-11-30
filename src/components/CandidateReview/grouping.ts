/**
 * Group-linked candidates (brief Task 5).
 *
 * Some detectors report the same thing twice: an acronym definition yields both
 * `Northern Lights Logistics` and `NLL`. Ticking one without the other leaves
 * half the disclosure in the document, so the review list offers the partner
 * with an "also tick" hint.
 *
 * The link is the backend's `group` field: two candidates carrying the same
 * key are partners. A `group:<key>` reason is honoured as well, so a payload
 * that predates the field still links. The frontend no longer derives a link
 * from initials: it never holds the values (DEV-1, D-86).
 *
 * A candidate with no declared group is its own group and gets no hint.
 */

import type { Candidate } from "../../types/candidates";

/** The reason prefix a backend-declared group would use. */
const GROUP_REASON_PREFIX = "group:";

/** The group a candidate declared for itself, if it declared one. */
function declaredGroup(candidate: Candidate): string | null {
  if (candidate.group !== undefined && candidate.group !== null && candidate.group !== "") {
    return candidate.group;
  }

  const declared = candidate.reasons.find((reason) => reason.startsWith(GROUP_REASON_PREFIX));
  if (declared === undefined) return null;
  const key = declared.slice(GROUP_REASON_PREFIX.length);
  return key === "" ? null : key;
}

/**
 * Map each candidate index to the key of the group it belongs to.
 *
 * Candidates with no partner are absent from the map rather than mapped to a
 * key of their own, so callers can treat "has a key" as "has a partner".
 */
export function groupLinks(candidates: readonly Candidate[]): Map<number, string> {
  const links = new Map<number, string>();

  for (const candidate of candidates) {
    const declared = declaredGroup(candidate);
    if (declared !== null) {
      links.set(candidate.index, declared);
    }
  }

  return links;
}

/**
 * The candidate this one should be ticked with, or `undefined`.
 *
 * `listed` is the rows the user can currently see, not every candidate: the
 * hint ticks what it names, so offering a partner that a filter or an "ignore"
 * has hidden would tick a row the user cannot see or untick.
 */
export function partnerOf(
  candidate: Candidate,
  listed: readonly Candidate[],
  links: ReadonlyMap<number, string>,
): Candidate | undefined {
  const key = links.get(candidate.index);
  if (key === undefined) return undefined;
  return listed.find((other) => other.index !== candidate.index && links.get(other.index) === key);
}
