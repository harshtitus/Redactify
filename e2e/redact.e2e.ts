/**
 * Requirement: TRD 1.4 sections 2.1 and 6.3 (DEF-12, D-115): open a document,
 * add a rule, convert irreversibly after consent, and see the output.
 * Technique: use_case_testing
 * Oracle: Independent - DOM text and the commands sent to the fake backend
 * Synthetic data: synthetic paths and a synthetic term only
 */
import { expect, test } from "@playwright/test";

import { calls, installFakeBackend } from "./fakeBackend";

test("open, add a rule, convert after consent, and see the output", async ({ page }) => {
  await installFakeBackend(page);
  await page.goto("/");

  await page.getByRole("button", { name: "Open File" }).click();
  await expect(page.getByText("notes.txt").first()).toBeVisible();

  await page.getByLabel("Word, phrase or regular expression to obscure").fill("Aurora");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect
    .poll(async () => (await calls(page)).some((call) => call.command === "set_rules"))
    .toBe(true);

  await page.getByRole("button", { name: /Convert File/ }).click();
  // An irreversible job asks for explicit consent first (TRD 38.2).
  const consent = page.getByTestId("confirm-irreversible");
  await expect(consent).toBeVisible();
  await consent.getByRole("button", { name: /continue|convert/i }).click();

  await expect
    .poll(async () => (await calls(page)).some((call) => call.command === "apply_redactions"))
    .toBe(true);
  const request = (await calls(page)).find((call) => call.command === "apply_redactions")?.args as
    { request: { mode: string; output_path: string } } | undefined;
  expect(request?.request.mode).toBe("irreversible");
  expect(request?.request.output_path).toBe("C:/synthetic/notes-redacted.txt");
});
