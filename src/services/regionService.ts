/**
 * Manual region service (D-143): the boxes a user draws on a PDF page or an
 * image, and the page picture they draw on.
 *
 * A box is held as fractions of the page as displayed, origin top left, so it
 * does not depend on screen size or zoom. The frontend only turns a drag into
 * fractions; the backend validates them and removes the content under them.
 */

import { call } from "./tauriClient";

/** One box, `page` 1-based, the rest fractions of the page. */
export interface Region {
  page: number;
  x: number;
  y: number;
  width: number;
  height: number;
}

/** One rendered page. The picture holds original content: show it, never keep it. */
export interface PagePreview {
  page: number;
  page_count: number;
  width_px: number;
  height_px: number;
  png_base64: string;
}

export interface Point {
  x: number;
  y: number;
}

export interface Surface {
  width: number;
  height: number;
}

/** A drag smaller than this, in either direction, is a click and makes no box. */
export const MIN_DRAG_PX = 4;

/** A drag across `surface` as a box, or `null` when it is too small to be one. */
export function regionFromDrag(
  start: Point,
  end: Point,
  surface: Surface,
): Omit<Region, "page"> | null {
  if (surface.width <= 0 || surface.height <= 0) return null;
  const clampX = (value: number) => Math.min(Math.max(value, 0), surface.width);
  const clampY = (value: number) => Math.min(Math.max(value, 0), surface.height);
  const x0 = Math.min(clampX(start.x), clampX(end.x));
  const x1 = Math.max(clampX(start.x), clampX(end.x));
  const y0 = Math.min(clampY(start.y), clampY(end.y));
  const y1 = Math.max(clampY(start.y), clampY(end.y));
  if (x1 - x0 < MIN_DRAG_PX || y1 - y0 < MIN_DRAG_PX) return null;
  return {
    x: x0 / surface.width,
    y: y0 / surface.height,
    width: (x1 - x0) / surface.width,
    height: (y1 - y0) / surface.height,
  };
}

/** Replace the boxes held for a PDF or image. Resolves to how many are held. */
export function setManualRegions(documentId: string, regions: Region[]): Promise<number> {
  return call<number>("set_manual_regions", { documentId, regions });
}

/** Empty the boxes held for a document. */
export function clearManualRegions(documentId: string): Promise<null> {
  return call<null>("clear_manual_regions", { documentId });
}

/** Render one page for drawing. */
export function renderPagePreview(
  documentId: string,
  page: number,
  maxWidthPx: number,
): Promise<PagePreview> {
  return call<PagePreview>("render_page_preview", { documentId, page, maxWidthPx });
}
