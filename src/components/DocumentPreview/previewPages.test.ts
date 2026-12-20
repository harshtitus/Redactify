// Requirement: TRD §12.1 (page count), §80.3 (page preview).
import { describe, expect, it } from "vitest";

import {
  indexOfPageNumber,
  pageNumberOfSegment,
  pagedSegments,
  propertiesSegment,
} from "./previewPages";

const seg = (segment_id: string, segment_type = "pdf_text") => ({ segment_id, segment_type });

// A PDF whose page 2 has no text, plus its properties block at the end.
const SEGMENTS = [seg("page1"), seg("page3"), seg("page4"), seg("metadata", "pdf_metadata")];

describe("preview pages", () => {
  it("keeps the properties block out of the paged list", () => {
    expect(pagedSegments(SEGMENTS).map((s) => s.segment_id)).toEqual(["page1", "page3", "page4"]);
    expect(propertiesSegment(SEGMENTS)?.segment_id).toBe("metadata");
  });

  it("uses the PDF page number, not the position, when a page has no text", () => {
    const paged = pagedSegments(SEGMENTS);
    expect(paged.map((s, i) => pageNumberOfSegment(s, i))).toEqual([1, 3, 4]);
    expect(indexOfPageNumber(paged, 3)).toBe(1);
    expect(indexOfPageNumber(paged, 2)).toBe(-1);
  });

  it("falls back to position for formats without page ids", () => {
    const paged = pagedSegments([seg("p0", "paragraph"), seg("p1", "paragraph")]);
    expect(paged.map((s, i) => pageNumberOfSegment(s, i))).toEqual([1, 2]);
  });

  it("has no properties block when the document has none", () => {
    expect(propertiesSegment([seg("page1")])).toBeUndefined();
  });
});
