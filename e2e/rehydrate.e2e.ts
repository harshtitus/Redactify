/**
 * Requirement: TRD 1.4 sections 6.3, 46.5 and 46.6 (DEF-12, D-115): a returned
 * document that no longer matches exactly opens the rehydration review;
 * nothing is restored until a category is approved; the report is shown.
 * Technique: use_case_testing
 * Oracle: Independent - DOM text and the approval sent to the fake backend
 * Synthetic data: synthetic paths, tags and masked values only
 */
import { expect, test } from "@playwright/test";

import { calls, installFakeBackend } from "./fakeBackend";

const REPORT = {
  status: "ready",
  exact_matches: 1,
  missing_placeholders: 0,
  unknown_placeholders: 0,
  altered_placeholders: 0,
  duplicated_occurrences: 0,
  ambiguous_placeholders: 0,
  warnings: [],
  results: [
    {
      placeholder: "[RDT-EMAIL-0001]",
      status: "exact_match",
      expected_occurrences: 1,
      actual_occurrences: 1,
      candidate_matches: [],
    },
  ],
};

test("restore opens the review; nothing is restored until a category is approved", async ({
  page,
}) => {
  await installFakeBackend(page, {
    restore_document: {
      __error: { code: "RECOVERY_HASH_MISMATCH", message: "The document changed." },
    },
    check_restore_match: { matches: false },
    reconcile_document: { report: REPORT },
    preview_rehydration: {
      preview: {
        reconciliation: REPORT,
        groups: [
          {
            category: "EMAIL",
            high_risk: false,
            eligible: true,
            placeholders: [
              {
                placeholder: "[RDT-EMAIL-0001]",
                status: "exact_match",
                expected_occurrences: 1,
                actual_occurrences: 1,
                masked_value: "j\u2022\u2022\u2022\u2022",
                value_length: 5,
                excerpts: ["write to [RDT-EMAIL-0001] today"],
              },
            ],
          },
        ],
      },
    },
    ai_assisted_restore: {
      output_path: "C:/synthetic/notes-restored.txt",
      report: {
        status: "complete",
        verification_passed: true,
        restored_entities: 1,
        expected_placeholders: 1,
        restored_occurrences: 1,
        unresolved_entities: 0,
        warnings: [],
        decisions: [],
      },
    },
  });
  await page.goto("/");

  await page.getByRole("button", { name: "Document Restoration" }).click();
  await page.locator("#restore-redacted").fill("C:/synthetic/notes-ai.txt");
  await page.locator("#restore-container").fill("C:/synthetic/notes.txt.rcpt");
  await page.locator("#restore-target").fill("C:/synthetic/notes-restored.txt");
  await page.locator("#recovery-dialog-password").fill("synthetic-pass");
  await page.getByRole("button", { name: "Restore Document" }).click();

  const restore = page.getByRole("button", { name: "Restore approved placeholders" });
  await expect(restore).toBeVisible();
  await expect(page.getByText("j\u2022\u2022\u2022\u2022")).toBeVisible();
  await expect(restore).toBeDisabled();
  expect((await calls(page)).some((call) => call.command === "ai_assisted_restore")).toBe(false);

  await page.getByRole("checkbox", { name: /Restore EMAIL/ }).check();
  await restore.click();
  await expect(page.getByLabel("Restoration report")).toBeVisible();
  const sent = (await calls(page)).find((call) => call.command === "ai_assisted_restore")?.args as
    { request: { approval: { categories: string[] } } } | undefined;
  expect(sent?.request.approval.categories).toEqual(["EMAIL"]);
});
