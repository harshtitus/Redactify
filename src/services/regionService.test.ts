/**
 * D-143, MR-1, MR-8: the region service turns a drag into page fractions and
 * calls the three region commands. Written before the feature.
 *
 * Requirement: MR-1, MR-8 (docs/REQUIREMENT_TRACEABILITY.md)
 * Technique: boundary_value_analysis, equivalence_partitioning
 * Oracle: Independent - hand-computed fractions; the command name and arguments
 * Synthetic data: pixel sizes only
 */

import { beforeEach, describe, expect, test, vi } from "vitest";

const call = vi.fn();
vi.mock("./tauriClient", () => ({ call: (...args: unknown[]) => call(...args) }));

import {
  clearManualRegions,
  regionFromDrag,
  renderPagePreview,
  setManualRegions,
} from "./regionService";

const SURFACE = { width: 200, height: 100 };

describe("regionFromDrag", () => {
  test("a drag becomes fractions of the surface, origin top left", () => {
    expect(regionFromDrag({ x: 50, y: 25 }, { x: 150, y: 75 }, SURFACE)).toEqual({
      x: 0.25,
      y: 0.25,
      width: 0.5,
      height: 0.5,
    });
  });

  test("a drag in any direction gives the same box", () => {
    const forward = regionFromDrag({ x: 50, y: 25 }, { x: 150, y: 75 }, SURFACE);
    expect(regionFromDrag({ x: 150, y: 75 }, { x: 50, y: 25 }, SURFACE)).toEqual(forward);
    expect(regionFromDrag({ x: 150, y: 25 }, { x: 50, y: 75 }, SURFACE)).toEqual(forward);
  });

  test("a drag past the edge is clamped to the surface", () => {
    expect(regionFromDrag({ x: -20, y: -20 }, { x: 300, y: 300 }, SURFACE)).toEqual({
      x: 0,
      y: 0,
      width: 1,
      height: 1,
    });
  });

  test("a drag under 4 pixels in either direction makes no box", () => {
    expect(regionFromDrag({ x: 10, y: 10 }, { x: 13, y: 60 }, SURFACE)).toBeNull();
    expect(regionFromDrag({ x: 10, y: 10 }, { x: 60, y: 13 }, SURFACE)).toBeNull();
    expect(regionFromDrag({ x: 10, y: 10 }, { x: 10, y: 10 }, SURFACE)).toBeNull();
    expect(regionFromDrag({ x: 10, y: 10 }, { x: 14, y: 14 }, SURFACE)).not.toBeNull();
  });

  test("a surface with no size makes no box", () => {
    expect(regionFromDrag({ x: 0, y: 0 }, { x: 50, y: 50 }, { width: 0, height: 0 })).toBeNull();
  });
});

describe("the region commands", () => {
  beforeEach(() => call.mockReset());

  test("setManualRegions sends the document id and the regions", async () => {
    call.mockResolvedValue(1);
    const regions = [{ page: 1, x: 0.25, y: 0.25, width: 0.5, height: 0.5 }];
    await expect(setManualRegions("C:/synthetic/a.pdf", regions)).resolves.toBe(1);
    expect(call).toHaveBeenCalledWith("set_manual_regions", {
      documentId: "C:/synthetic/a.pdf",
      regions,
    });
  });

  test("clearManualRegions sends the document id", async () => {
    call.mockResolvedValue(null);
    await clearManualRegions("C:/synthetic/a.pdf");
    expect(call).toHaveBeenCalledWith("clear_manual_regions", { documentId: "C:/synthetic/a.pdf" });
  });

  test("renderPagePreview asks for one page at a width", async () => {
    const preview = { page: 2, page_count: 3, width_px: 800, height_px: 1000, png_base64: "AAAA" };
    call.mockResolvedValue(preview);
    await expect(renderPagePreview("C:/synthetic/a.pdf", 2, 800)).resolves.toEqual(preview);
    expect(call).toHaveBeenCalledWith("render_page_preview", {
      documentId: "C:/synthetic/a.pdf",
      page: 2,
      maxWidthPx: 800,
    });
  });
});
