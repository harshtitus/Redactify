/**
 * A fake Tauri backend for the UI end-to-end tests (DEF-12, D-115).
 *
 * Installed before the page loads, it answers every `invoke` the frontend
 * makes with a well-formed response and records each call, so a test can
 * check what the interface asked the backend to do. Synthetic data only.
 */
import type { Page } from "@playwright/test";

export interface Call {
  command: string;
  args: Record<string, unknown> | undefined;
}

/** Responses a test may override, keyed by command name. */
export type Responses = Record<string, unknown>;

export async function installFakeBackend(page: Page, overrides: Responses = {}): Promise<void> {
  await page.addInitScript((given: Responses) => {
    const defaults: Responses = {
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
      update_application_settings: null,
      list_custom_presets: [],
      list_reference_lists: [],
      recovery_v4_writer_enabled: false,
      // D-179: a folder is already chosen, so Open File goes straight to the file picker.
      get_work_folder: "C:/synthetic",
      choose_work_folder: "C:/synthetic",
      "plugin:dialog|open": "C:/synthetic/notes.txt",
      "plugin:dialog|save": "C:/synthetic/notes-redacted.txt",
      open_document: {
        path: "C:/synthetic/notes.txt",
        filename: "notes.txt",
        file_type: "txt",
        file_size: 64,
        segment_count: 1,
        page_count: 1,
        warnings: [],
      },
      get_document_preview: {
        filename: "notes.txt",
        segments: [
          {
            segment_id: "s1",
            segment_type: "text",
            page: 1,
            content: "Meet \u2022\u2022\u2022 today.",
          },
        ],
      },
      validate_rule: { valid: true, error: null },
      set_rules: ["rule-1"],
      scan_document: { job_id: "job-1", matches: [], warnings: [] },
      apply_redactions: {
        job_id: "job-1",
        match_count: 1,
        warning_count: 0,
        status: "Completed",
        verification: {
          passed: true,
          checked_rules: 1,
          remaining_matches: 0,
          metadata_checked: true,
          raw_content_checked: true,
          ocr_checked: false,
          warnings: [],
        },
        placeholders: [],
      },
    };
    const responses: Responses = { ...defaults, ...given };
    const calls: { command: string; args: unknown }[] = [];
    (window as unknown as { __calls: typeof calls }).__calls = calls;
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke: (command: string, args?: unknown) => {
        calls.push({ command, args });
        const answer = Object.prototype.hasOwnProperty.call(responses, command)
          ? responses[command]
          : null;
        // `{ __error: { code, message } }` makes the command fail the way
        // the Rust side does (an `ErrorPayload`).
        if (answer !== null && typeof answer === "object" && "__error" in (answer as object)) {
          return Promise.reject((answer as { __error: unknown }).__error);
        }
        return Promise.resolve(answer);
      },
      transformCallback: () => 0,
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    };
  }, overrides);
}

/** Every call the page has made to the fake backend. */
export async function calls(page: Page): Promise<Call[]> {
  return page.evaluate(() => (window as unknown as { __calls: Call[] }).__calls);
}
