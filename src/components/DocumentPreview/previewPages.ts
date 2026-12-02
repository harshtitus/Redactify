/**
 * How preview segments map to the pages a user sees and to the page numbers a
 * match location carries.
 *
 * A PDF's segments are its text pages (`page<N>`, skipping a page with no
 * text) plus one block for the document properties (title, subject, ...),
 * which the engine reports as "page 0". That block is not a page: it is shown
 * as its own "Document properties" view, never counted in "n / total".
 */

export interface PageSegment {
  segment_id: string;
  segment_type: string;
}

export const PROPERTIES_LABEL = "Document properties";

const PROPERTIES_TYPE = "pdf_metadata";

/** The segments that are pages, in order. */
export function pagedSegments<T extends PageSegment>(segments: readonly T[]): T[] {
  return segments.filter((segment) => segment.segment_type !== PROPERTIES_TYPE);
}

/** The document-properties block, when the document has one. */
export function propertiesSegment<T extends PageSegment>(segments: readonly T[]): T | undefined {
  return segments.find((segment) => segment.segment_type === PROPERTIES_TYPE);
}

/**
 * The page number a match location uses for this segment: the PDF page named
 * by its id, or its 1-based position for a format whose ids name no page.
 */
export function pageNumberOfSegment(segment: PageSegment, index: number): number {
  const named = segment.segment_id.match(/^page(\d+)$/);
  return named === null ? index + 1 : Number(named[1]);
}

/** Index in `paged` of the segment holding page `pageNumber`, or -1. */
export function indexOfPageNumber(paged: readonly PageSegment[], pageNumber: number): number {
  return paged.findIndex((segment, index) => pageNumberOfSegment(segment, index) === pageNumber);
}
