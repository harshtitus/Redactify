// Captures the README screenshots from the real frontend.
//
//   node tools/capture_readme_screenshots.mjs        (from the repository root)
//
// Development aid, not part of the app or its tests. It drives the Vite dev
// server in Playwright Chromium with the Tauri backend replaced by canned
// answers, the same approach as e2e/fakeBackend.ts. Every name, number and
// address below is synthetic. Nothing is read from a real document and no
// network service is contacted. Output: docs/assets/screenshots/*.png

import { chromium } from "playwright";
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";

const PORT = 1420;
const OUT = "docs/assets/screenshots";
mkdirSync(OUT, { recursive: true });

const TEXT =
  "Client file: Jane Citizen\n" +
  "Email: jane.citizen@example.com\n" +
  "Phone: 0400 000 000\n" +
  "Card: 4111 1111 1111 1111\n" +
  "Account note: Jane Citizen asked for the statement to be re-sent.\n";
const spans = [];
for (const [needle, rule] of [
  ["Jane Citizen", "r-name"],
  ["jane.citizen@example.com", "r-email"],
  ["0400 000 000", "r-phone"],
  ["4111 1111 1111 1111", "r-card"],
]) {
  let from = 0;
  for (;;) {
    const at = TEXT.indexOf(needle, from);
    if (at < 0) break;
    spans.push({ rule, start: at, end: at + needle.length });
    from = at + needle.length;
  }
}
// The real backend sends the preview with matched values already hidden as a
// bullet (PRD 9.5), so the screenshot must do the same.
let masked = TEXT;
for (const s of spans)
  masked = masked.slice(0, s.start) + "•".repeat(s.end - s.start) + masked.slice(s.end);
// The redacted view in labelled mode: rules without a label use ENTITY, and a
// repeated value keeps its number (TRD 40.2).
const numbers = new Map();
let redacted = "";
let at = 0;
for (const s of [...spans].sort((a, b) => a.start - b.start)) {
  const value = TEXT.slice(s.start, s.end);
  if (!numbers.has(value)) numbers.set(value, String(numbers.size + 1).padStart(4, "0"));
  redacted += TEXT.slice(at, s.start) + `[RDT-ENTITY-${numbers.get(value)}]`;
  at = s.end;
}
redacted += TEXT.slice(at);
const matches = spans.map((s, i) => ({
  match_id: `m${i}`,
  rule_id: s.rule,
  location: { kind: "text_offset", start: s.start, end: s.end },
  replacement: "[RDT]",
  confidence: 1,
}));

const responses = {
  load_presets: { schema_version: 1, presets: [] },
  get_application_settings: {
    settings: {
      schema_version: 1,
      default_redaction_tag: "[RDT]",
      default_mode: "irreversible",
      ocr_enabled: false,
      ocr_language: "eng",
      theme: "light",
      default_output_directory: null,
    },
    config_directory: null,
  },
  list_custom_presets: [],
  list_reference_lists: [],
  recovery_v4_writer_enabled: false,
  "plugin:dialog|open": "C:/Documents/client-file.txt",
  "plugin:dialog|save": "C:/Documents/client-file-redacted.txt",
  open_document: {
    path: "C:/Documents/client-file.txt",
    filename: "client-file.txt",
    file_type: "txt",
    file_size: TEXT.length,
    segment_count: 1,
    page_count: 1,
    warnings: [],
  },
  get_document_preview: {
    filename: "client-file.txt",
    segments: [{ segment_id: "s1", segment_type: "text", page: 1, content: masked }],
  },
  validate_rule: { valid: true, error: null },
  set_rules: ["r-name", "r-email", "r-phone", "r-card"],
  scan_document: { job_id: "job-1", matches, warnings: [] },
  build_redacted_preview: {
    generation: 1,
    kind: "text",
    docx_base64: null,
    segments: [{ segment_id: "s1", segment_type: "text", page: 1, content: redacted }],
  },
};

const server = spawn("npx", ["vite", "--port", String(PORT), "--strictPort"], {
  shell: true,
  stdio: "ignore",
});
const up = async () => {
  for (let i = 0; i < 60; i++) {
    try {
      if ((await fetch(`http://localhost:${PORT}/`)).ok) return;
    } catch {}
    await new Promise((r) => setTimeout(r, 1000));
  }
  throw new Error("dev server did not start");
};

try {
  await up();
  const browser = await chromium.launch();
  const page = await browser.newPage({
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 2,
  });
  await page.addInitScript((given) => {
    window.__TAURI_INTERNALS__ = {
      invoke: (command) =>
        Promise.resolve(
          Object.prototype.hasOwnProperty.call(given, command) ? given[command] : null,
        ),
      transformCallback: () => 0,
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    };
  }, responses);
  await page.goto(`http://localhost:${PORT}/`);
  await page.getByRole("button", { name: "Open File" }).waitFor();

  await page.getByRole("button", { name: "Open File" }).click();
  await page.getByText("client-file.txt").first().waitFor();
  const field = page.getByLabel("Word, phrase or regular expression to obscure");
  for (const term of [
    "Jane Citizen",
    "jane.citizen@example.com",
    "0400 000 000",
    "4111 1111 1111 1111",
  ]) {
    await field.fill(term);
    await page.getByRole("button", { name: "Add", exact: true }).click();
  }
  await page.getByRole("button", { name: /Analyse Document/ }).click();
  await page.getByTestId("match-count").filter({ hasText: /[1-9]/ }).waitFor();
  await page.screenshot({ path: `${OUT}/02-rules-and-preview.png` });

  // The print preview: labelled tags, as the export would write them.
  await page.getByRole("radio", { name: /Replace with a label/ }).check();
  await page.getByRole("button", { name: "Redacted", exact: true }).click();
  await page.getByText("[RDT-ENTITY-0001]").first().waitFor();
  await page.screenshot({ path: `${OUT}/03-print-preview.png` });
  await browser.close();
  console.log("captured to", OUT);
} finally {
  server.kill();
  spawn("taskkill", ["/pid", String(server.pid), "/t", "/f"], { shell: true, stdio: "ignore" });
}
