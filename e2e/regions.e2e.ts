/**
 * Requirement: D-143, MR-8 (docs/REQUIREMENT_TRACEABILITY.md): open a PDF, draw
 * a box, apply it, and convert with no rules. Written before the feature.
 * Technique: use_case_testing
 * Oracle: Independent - DOM text and the commands sent to the fake backend
 * Synthetic data: synthetic paths, a plain white picture and pixel positions only
 */
import { expect, test } from "@playwright/test";

import { calls, installFakeBackend } from "./fakeBackend";

import { deflateSync } from "node:zlib";

/** A plain white PNG of the given size, so the drawing surface has room to drag on. */
function whitePng(width: number, height: number): string {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (bytes: Buffer) => {
    let c = 0xffffffff;
    for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(body));
    return Buffer.concat([length, body, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 2, 0, 0, 0], 8); // 8-bit RGB
  const row = Buffer.concat([Buffer.from([0]), Buffer.alloc(width * 3, 255)]);
  const pixels = deflateSync(Buffer.concat(Array.from({ length: height }, () => row)));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", pixels),
    chunk("IEND", Buffer.alloc(0)),
  ]).toString("base64");
}

const PAGE_PNG = whitePng(400, 500);

const pdfOverrides = {
  "plugin:dialog|open": "C:/synthetic/form.pdf",
  "plugin:dialog|save": "C:/synthetic/form-redacted.pdf",
  open_document: {
    path: "C:/synthetic/form.pdf",
    filename: "form.pdf",
    file_type: "pdf",
    file_size: 2048,
    segment_count: 1,
    page_count: 1,
    warnings: [],
  },
  get_document_preview: {
    filename: "form.pdf",
    segments: [{ segment_id: "s1", segment_type: "text", page: 1, content: "Synthetic form" }],
  },
  render_page_preview: {
    page: 1,
    page_count: 1,
    width_px: 400,
    height_px: 500,
    png_base64: PAGE_PNG,
  },
  set_manual_regions: 1,
  clear_manual_regions: null,
};

test("draw a box on a PDF, apply it, and convert with no rules", async ({ page }) => {
  await installFakeBackend(page, pdfOverrides);
  await page.goto("/");

  await page.getByRole("button", { name: "Open File" }).click();
  await expect(page.getByText("form.pdf").first()).toBeVisible();

  await page.getByRole("button", { name: /draw boxes/i }).click();
  const surface = page.getByTestId("region-surface");
  await expect(surface).toBeVisible();
  const area = await surface.boundingBox();
  expect(area).not.toBeNull();
  const { x, y, width, height } = area!;
  await page.mouse.move(x + width * 0.25, y + height * 0.25);
  await page.mouse.down();
  await page.mouse.move(x + width * 0.75, y + height * 0.5, { steps: 5 });
  await page.mouse.up();
  await expect(page.getByText(/box 1, page 1/i)).toBeVisible();

  await page.getByRole("button", { name: /apply boxes/i }).click();
  await expect
    .poll(async () => (await calls(page)).some((c) => c.command === "set_manual_regions"))
    .toBe(true);
  const set = (await calls(page)).find((c) => c.command === "set_manual_regions")?.args as {
    documentId: string;
    regions: { page: number; x: number; y: number; width: number; height: number }[];
  };
  expect(set.documentId).toBe("C:/synthetic/form.pdf");
  expect(set.regions).toHaveLength(1);
  expect(set.regions[0].page).toBe(1);
  expect(set.regions[0].x).toBeCloseTo(0.25, 1);
  expect(set.regions[0].y).toBeCloseTo(0.25, 1);
  expect(set.regions[0].width).toBeCloseTo(0.5, 1);
  expect(set.regions[0].height).toBeCloseTo(0.25, 1);

  // The page picture is gone once the drawing view closes.
  await expect(page.getByTestId("region-surface")).toHaveCount(0);

  // With a box held and no rules, Convert is allowed (irreversible consent first).
  await page.getByRole("button", { name: /Convert File/ }).click();
  const consent = page.getByTestId("confirm-irreversible");
  await expect(consent).toBeVisible();
  await consent.getByRole("button", { name: /continue|convert/i }).click();
  await expect
    .poll(async () => (await calls(page)).some((c) => c.command === "apply_redactions"))
    .toBe(true);
});

test("Draw Boxes is not offered for a text document", async ({ page }) => {
  await installFakeBackend(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Open File" }).click();
  await expect(page.getByText("notes.txt").first()).toBeVisible();
  await expect(page.getByRole("button", { name: /draw boxes/i })).toHaveCount(0);
});

test("a reversible job cannot be started while boxes are held", async ({ page }) => {
  await installFakeBackend(page, pdfOverrides);
  await page.goto("/");
  await page.getByRole("button", { name: "Open File" }).click();
  await page.getByRole("button", { name: /draw boxes/i }).click();
  const area = (await page.getByTestId("region-surface").boundingBox())!;
  await page.mouse.move(area.x + 20, area.y + 20);
  await page.mouse.down();
  await page.mouse.move(area.x + 120, area.y + 120, { steps: 4 });
  await page.mouse.up();
  await page.getByRole("button", { name: /apply boxes/i }).click();
  await page.getByRole("button", { name: /Reversible \+ Encrypted/ }).click();
  await expect(page.getByRole("button", { name: /Convert File/ })).toBeDisabled();
  await expect(page.getByText(/boxes .*irreversible/i)).toBeVisible();
});
