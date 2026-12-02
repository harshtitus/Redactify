/**
 * Requirement: the window is filled by the interface at every size, with no
 * dead space below the footer and no page-level scrolling (UI layout).
 * Technique: boundary_value_analysis over window sizes
 * Oracle: Independent - the browser's own layout measurements
 * Synthetic data: synthetic paths only
 */
import { expect, test } from "@playwright/test";

import { installFakeBackend } from "./fakeBackend";

const SIZES: Array<[number, number]> = [
  [1000, 560],
  [1500, 600],
  [1280, 850],
  [1920, 1080],
  [1920, 1400],
  [1000, 1200],
  [900, 700],
];

for (const [width, height] of SIZES) {
  test(`no blank space below the footer at ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await installFakeBackend(page);
    await page.goto("/");
    await page.getByRole("button", { name: "Open File" }).click();
    await expect(page.getByText("notes.txt").first()).toBeVisible();

    const m = await page.evaluate(() => {
      const footer = document.querySelector(".footer")?.getBoundingClientRect();
      const doc = document.documentElement;
      return {
        footerBottom: footer?.bottom ?? -1,
        viewport: window.innerHeight,
        scrollHeight: doc.scrollHeight,
        bodyScrollHeight: document.body.scrollHeight,
      };
    });
    // Page does not scroll as a whole.
    expect(m.scrollHeight, JSON.stringify(m)).toBeLessThanOrEqual(m.viewport);
    expect(m.bodyScrollHeight, JSON.stringify(m)).toBeLessThanOrEqual(m.viewport);
    // The footer sits at the bottom edge (within the page padding).
    expect(m.viewport - m.footerBottom, JSON.stringify(m)).toBeLessThanOrEqual(24);
  });
}
