/**
 * In-document search over preview segments.
 *
 * Kept as a pure function so it can be tested without a DOM, and so the
 * component only has to render what it returns.
 *
 * The search is a literal, case-insensitive substring match. It deliberately
 * does not accept a regular expression: a user-supplied pattern would run over
 * every segment of the document, and a pathological one could hang the window
 * (the same reason the backend constrains regex input, TRD section 30).
 */

import type { PreviewSegment } from "../../types/document";

/** One occurrence of the query. */
interface SearchHit {
  segmentId: string;
  /** Character offset of the first character of the hit. */
  start: number;
  /** Character offset one past the last character of the hit. */
  end: number;
}

/** The longest query that will be run, to bound the work. */
export const MAX_QUERY_LENGTH = 200;

/**
 * Find every occurrence of `query` in the given segments.
 *
 * An empty or whitespace-only query returns nothing rather than every offset.
 * Overlapping occurrences are not reported: the scan continues after the end of
 * each hit, so `aaa` in `aaaa` yields one hit at 0, not two.
 */
export function findInSegments(segments: PreviewSegment[], query: string): SearchHit[] {
  const needle = query.trim().toLowerCase();
  if (needle === "" || needle.length > MAX_QUERY_LENGTH) {
    return [];
  }

  const hits: SearchHit[] = [];
  for (const segment of segments) {
    const haystack = segment.content.toLowerCase();
    let from = 0;
    for (;;) {
      const at = haystack.indexOf(needle, from);
      if (at === -1) break;
      hits.push({
        segmentId: segment.segment_id,
        start: at,
        end: at + needle.length,
      });
      from = at + needle.length;
    }
  }
  return hits;
}

/** The segment a hit belongs to, or `null` when it no longer exists. */
export function segmentOfHit(segments: PreviewSegment[], hit: SearchHit): PreviewSegment | null {
  return segments.find((segment) => segment.segment_id === hit.segmentId) ?? null;
}
