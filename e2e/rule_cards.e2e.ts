/**
 * Rule and preset cards stay readable in the narrow side panel (TRD 1.4
 * section 2.1; UI spec section 8): the title is shown in full and nothing on a
 * card overlaps. Checked by measured position, which jsdom cannot do.
 */
import { expect, test, type Page } from "@playwright/test";
import { installFakeBackend } from "./fakeBackend";

const rule = (id: string, name: string, label: string, category: string) => ({
  id: `preset:contact:${id}`,
  name,
  pattern: `(?<![0-9])\\b${id}[0-9]{4}[ -]?[0-9]{3}[ -]?[0-9]{3}\\b(?![0-9])`,
  category,
  label,
});

const PRESETS = {
  schema_version: 1,
  presets: [
    {
      id: "contact",
      name: "Contact details",
      description: "Synthetic",
      protected: true,
      rules: [
        rule("a", "Email address", "EMAIL", "contact"),
        rule("b", "US social security number", "SSN", "pii"),
        rule("c", "Australian mobile number", "AU-MOBILE", "contact"),
        rule("d", "Australian bank state branch number", "AU-DRIVER-LICENCE", "financial"),
      ],
    },
    {
      id: "custom:mine",
      name: "Quarterly case preparation",
      description: "Synthetic",
      protected: false,
      rules: [],
    },
  ],
};

/** Every card problem found: a clipped title, or two pieces that overlap. */
async function problems(page: Page, list: string): Promise<string[]> {
  return page.getByRole("list", { name: list }).evaluate((ul) => {
    const found: string[] = [];
    for (const card of ul.querySelectorAll("li")) {
      const title = card.querySelector<HTMLElement>(".rule__pattern")!;
      const name = title.textContent ?? "";
      if (title.scrollWidth > title.clientWidth || title.scrollHeight > title.clientHeight + 1) {
        found.push(`${name}: title clipped`);
      }
      const box = card.getBoundingClientRect();
      const parts = [
        ...card.querySelectorAll<HTMLElement>(
          ".rule__pattern, .rule__sub, .rule__badge, .rule__count, input, button",
        ),
      ].map((element) => {
        // The text's own box: overflowing text is wider than its element.
        const range = document.createRange();
        range.selectNodeContents(element);
        const text = range.getBoundingClientRect();
        const own = element.getBoundingClientRect();
        return { what: element.textContent || element.tagName, r: text.width > 0 ? text : own };
      });
      parts.forEach((a, i) => {
        if (a.r.right > box.right + 1) found.push(`${name}: "${a.what}" leaves the card`);
        for (const b of parts.slice(i + 1)) {
          const x = Math.min(a.r.right, b.r.right) - Math.max(a.r.left, b.r.left);
          const y = Math.min(a.r.bottom, b.r.bottom) - Math.max(a.r.top, b.r.top);
          if (x > 1 && y > 2) found.push(`${name}: "${a.what}" overlaps "${b.what}"`);
        }
      });
    }
    return found;
  });
}

for (const [width, height] of [
  [1914, 1157],
  [1280, 850],
  [900, 700],
]) {
  test(`rule and preset cards are readable at ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await installFakeBackend(page, { load_presets: PRESETS });
    await page.goto("/");
    await page.getByLabel("Word, phrase or regular expression to obscure").fill("Aurora");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    expect(await problems(page, "Configured redaction rules")).toEqual([]);

    // One card here also has Export, Rename and Delete buttons.
    await page.getByRole("tab", { name: /Saved Presets/ }).click();
    expect.soft(await problems(page, "Built-in presets")).toEqual([]);
    await page.getByRole("tab", { name: /PII Presets/ }).click();
    expect.soft(await problems(page, "Built-in presets")).toEqual([]);
    await page.getByRole("checkbox", { name: "Enable the Contact details preset" }).click();

    await page.getByRole("tab").first().click();
    const rules = page.getByRole("list", { name: "Configured redaction rules" });
    await expect(rules.getByRole("listitem")).toHaveCount(5);
    expect.soft(await problems(page, "Configured redaction rules")).toEqual([]);
    await expect(rules.getByText("Australian mobile number", { exact: true })).toBeVisible();
    await rules.screenshot({ path: `out_review/rule_cards_${width}.png` });
  });
}
