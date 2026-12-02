/**
 * Requirement: GUI evaluation H1-H5 render and behave in the browser UI: a
 * blocked Export says why (H1), the rule tabs follow the APG Tabs keyboard
 * pattern (H2), a dialog keeps focus and closes on Escape (H3), the preview note
 * matches the masking the backend does (H4), and Settings lists planned optional
 * features as disabled (H5).
 * Technique: use_case_testing, equivalence_partitioning over the Export gate
 * (not verified / failed)
 * Oracle: Independent - DOM roles, attributes, focus and text
 * Synthetic data: synthetic paths and a synthetic term only
 */
import { expect, test, type Page } from "@playwright/test";

import { installFakeBackend } from "./fakeBackend";

const MATCH = {
  match_id: "m1",
  rule_id: "rule-1",
  replacement: "[RDT]",
  confidence: 1,
  location: { kind: "text", segment_id: "s1", start: 5, end: 8 },
};
const APPLIED = {
  job_id: "job-1",
  match_count: 1,
  warning_count: 0,
  status: "Completed",
  placeholders: [],
};
const FAILED_VERIFICATION = {
  passed: false,
  checked_rules: 1,
  remaining_matches: 1,
  metadata_checked: true,
  raw_content_checked: true,
  ocr_checked: false,
  warnings: [],
};

async function openDocument(page: Page, overrides = {}) {
  await page.setViewportSize({ width: 1500, height: 700 });
  await installFakeBackend(page, overrides);
  await page.goto("/");
  await page.getByRole("button", { name: "Open File" }).click();
  await expect(page.getByText("notes.txt").first()).toBeVisible();
}

async function analyseThenConvert(page: Page) {
  await page.getByLabel("Word, phrase or regular expression to obscure").fill("Aurora");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await page
    .getByRole("button", { name: /Analy[sz]e/ })
    .first()
    .click();
  await page.getByRole("button", { name: /Convert File/ }).click();
  await page
    .getByTestId("confirm-irreversible")
    .getByRole("button", { name: /continue|convert/i })
    .click();
}

const withMatch = { scan_document: { job_id: "job-1", matches: [MATCH], warnings: [] } };

test("H1: Export says it needs verification after a conversion", async ({ page }) => {
  await openDocument(page, { ...withMatch, apply_redactions: { ...APPLIED, verification: null } });
  await analyseThenConvert(page);

  const exportButton = page.getByRole("button", { name: /Export/ });
  await expect(exportButton).toBeDisabled();
  const note = page.getByTestId("export-blocked");
  await expect(note).toHaveText(/Run Verify Redaction before exporting/);
  await expect(exportButton).toHaveAttribute(
    "aria-describedby",
    (await note.getAttribute("id")) ?? "",
  );
  await expect(exportButton).toHaveAttribute("title", /Run Verify Redaction/);
});

test("H1: Export names a failed verification as the reason", async ({ page }) => {
  await openDocument(page, {
    ...withMatch,
    apply_redactions: { ...APPLIED, verification: FAILED_VERIFICATION },
  });
  await analyseThenConvert(page);

  await expect(page.getByRole("button", { name: /Export/ })).toBeDisabled();
  await expect(page.getByTestId("export-blocked")).toHaveText(/Verification failed/);
});

test("H2: rule tabs use one tab stop and arrow keys move and wrap", async ({ page }) => {
  await openDocument(page);
  const tabs = page.getByRole("tab");
  await expect(tabs).toHaveCount(5);
  await expect(tabs.nth(0)).toHaveAttribute("tabindex", "0");
  await expect(tabs.nth(1)).toHaveAttribute("tabindex", "-1");

  await tabs.nth(0).focus();
  await page.keyboard.press("ArrowRight");
  await expect(tabs.nth(1)).toBeFocused();
  await expect(tabs.nth(1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("End");
  await expect(tabs.nth(4)).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(tabs.nth(0)).toBeFocused();
  await expect(page.getByRole("tabpanel")).toHaveCount(1);
});

test("H3: Settings keeps focus inside, closes on Escape and returns focus", async ({ page }) => {
  await openDocument(page);
  const opener = page.getByRole("button", { name: /Settings/ }).first();
  await opener.click();

  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeFocused();
  for (let press = 0; press < 40; press += 1) await page.keyboard.press("Tab");
  expect(await dialog.evaluate((el) => el.contains(document.activeElement))).toBe(true);

  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(opener).toBeFocused();
});

test("H4: the preview note says detected values are hidden", async ({ page }) => {
  await openDocument(page, withMatch);
  await page.getByLabel("Word, phrase or regular expression to obscure").fill("Aurora");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await page
    .getByRole("button", { name: /Analy[sz]e/ })
    .first()
    .click();

  const note = page.getByText(/hidden in this preview/);
  await expect(note).toHaveText(/shown as written/);
  await expect(page.getByText(/still in place/)).toHaveCount(0);
});

test("H5: Settings lists planned optional features as disabled", async ({ page }) => {
  await openDocument(page);
  await page
    .getByRole("button", { name: /Settings/ })
    .first()
    .click();

  const group = page.getByTestId("optional-features");
  await expect(group.getByText("AI-assisted word filtering")).toBeVisible();
  const boxes = group.getByRole("checkbox");
  await expect(boxes).toHaveCount(2);
  for (let index = 0; index < 2; index += 1) {
    await expect(boxes.nth(index)).toBeDisabled();
    await expect(boxes.nth(index)).not.toBeChecked();
  }
  await expect(group.getByText("Planned")).toHaveCount(2);
});
