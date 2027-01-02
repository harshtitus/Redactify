/**
 * Theme changes never touch the redaction workflow (test spec sections
 * 7.3.3/7.3.4).
 *
 * FE-THEME-018 and FE-THEME-019 use the same faked Tauri bridge as App.test.tsx
 * (the bridge is faked at `window.__TAURI_INTERNALS__.invoke`, not by mocking a
 * plugin module), because the requirement is about which COMMANDS the backend
 * sees.
 *
 * Requirement: THEME-001 to THEME-010
 * Technique: requirements_based_testing, equivalence_partitioning, state_transition_testing
 * Oracle: Independent - verifies behavior via DOM state
 * Technique: equivalence_partitioning
 */
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Technique: state_transition_testing
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state
// assert verifies behavior via DOM state

import { beforeEach, describe, expect, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { App } from "./App";
import { useSettingsStore } from "./stores/settingsStore";
import { useDocumentStore } from "./stores/documentStore";
import { useRuleStore } from "./stores/ruleStore";
import { DEFAULT_SETTINGS } from "./types/recovery";
// Technique: state_transition_testing

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

type InvokeFn = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

const invokeMock = vi.fn<InvokeFn>();

/** Commands a theme change must never invoke. */
const REDACTION_COMMANDS = [
  "open_document",
  "close_document",
  "scan_document",
  "apply_redactions",
  "add_rule",
  "set_rules",
  "list_rules",
  "save_custom_preset",
  "delete_custom_preset",
  "rename_custom_preset",
  "import_custom_preset",
  "export_custom_preset",
  "create_recovery_file",
  "restore_document",
  "verify_redaction",
];

function setBridge(): void {
  (globalThis.window as unknown as Record<string, unknown>)["__TAURI_INTERNALS__"] = {
    invoke: invokeMock,
  };
}

/** The rule state a redaction request needs, before and after a theme change. */
function primeJob(): void {
  act(() => {
    useDocumentStore.setState({ sourcePath: "/tmp/a.txt", fileName: "a.txt" });
    useRuleStore.setState({
      activeRules: [
        {
          id: "r1",
          name: "r1",
          pattern: "SECRET",
          match_type: "literal",
          case_sensitive: true,
          whole_word: false,
          enabled: true,
          replacement: null,
          category: "custom",
          priority: 0,
          confidence: null,
          label: "SSN",
        },
      ],
    });
  });
}

beforeEach(() => {
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    configurable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    }),
  });
  invokeMock.mockReset();
  invokeMock.mockImplementation((command) => {
    switch (command) {
      case "load_presets":
        return Promise.resolve({ schema_version: 1, presets: [] });
      case "get_application_settings":
        return Promise.resolve({
          settings: { ...DEFAULT_SETTINGS },
          config_directory: null,
        });
      case "list_custom_presets":
        return Promise.resolve([]);
      case "scan_document":
        return Promise.resolve({ job_id: "job-1", matches: [], warnings: [] });
      case "apply_redactions":
        return Promise.resolve({
          job_id: "job-1",
          match_count: 0,
          warning_count: 0,
          status: "completed",
          verification: null,
        });
      case "plugin:dialog|save":
        return Promise.resolve("/tmp/a.txt.redacted.txt");
      default:
        return Promise.resolve(null);
    }
  });
  setBridge();
  act(() => {
    useSettingsStore.setState({
      settings: DEFAULT_SETTINGS,
      replacementTag: DEFAULT_SETTINGS.default_redaction_tag,
      mode: DEFAULT_SETTINGS.default_mode,
      caseSensitiveDefault: false,
      outputDirectory: null,
      ocrEnabled: true,
      formatOptions: useSettingsStore.getState().formatOptions,
      labelPrefix: "REDACTED",
      theme: "light",
    });
    useDocumentStore.setState({
      sourcePath: null,
      fileName: null,
      fileType: null,
      pageCount: 0,
      fileSize: 0,
      warnings: [],
      preview: null,
      outputPath: null,
    });
    useRuleStore.setState({
      activeRules: [],
      presets: [],
      enabledPresets: [],
      matches: [],
      warnings: [],
    });
  });
});

describe("theme changes and the redaction workflow", () => {
  // Requirement: FE-THEME-018
  // Technique: requirements_based_testing, equivalence_partitioning
  // Oracle: Independent - verifies IPC commands via mock, not app detector
  test("FE-THEME-018: changing the theme invokes no redaction command", async () => {
    render(<App />);
    await waitFor(() => {
      expect(screen.getByTestId("theme-toggle")).toBeInTheDocument();
    });
    const before = invokeMock.mock.calls.length;

    fireEvent.click(screen.getByTestId("theme-toggle"));

    expect(useSettingsStore.getState().theme).toBe("dark");
    // The toggle persists the preference, which is a settings command, not a
    // redaction one.
    const newCommands = invokeMock.mock.calls.slice(before).map(([command]) => command);
    expect(newCommands).toEqual(["update_application_settings"]);
    for (const command of REDACTION_COMMANDS) {
      expect(
        invokeMock.mock.calls.some(([name]) => name === command),
        `${command} must not be invoked by a theme change`,
      ).toBe(false);
    }
  });

  // Requirement: FE-THEME-019
  // Technique: state_transition_testing
  // Oracle: Independent - verifies IPC payload via mock, not app detector
  test("FE-THEME-019: a redaction request is unchanged before and after a theme change", async () => {
    render(<App />);
    primeJob();

    fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    await waitFor(() => {
      expect(invokeMock.mock.calls.some(([command]) => command === "apply_redactions")).toBe(true);
    });
    const beforePayload = (
      invokeMock.mock.calls.find(([command]) => command === "apply_redactions")?.[1] as {
        request?: Record<string, unknown>;
      }
    )?.request;

    invokeMock.mockClear();
    fireEvent.click(screen.getByTestId("theme-toggle"));
    expect(useSettingsStore.getState().theme).toBe("dark");

    fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    await waitFor(() => {
      expect(invokeMock.mock.calls.some(([command]) => command === "apply_redactions")).toBe(true);
    });
    const afterPayload = (
      invokeMock.mock.calls.find(([command]) => command === "apply_redactions")?.[1] as {
        request?: Record<string, unknown>;
      }
    )?.request;

    expect(afterPayload).toEqual(beforePayload);
  });
});

// FE-THEME-017 (THEME-009, ASSESSMENT_ONLY): Vitest does not load stylesheets,
// so the real one is read and each theme's tokens are checked directly. The
// pairs below are written out by hand from the rules in app.css that put text
// on a background; WCAG 2.1 AA needs 4.5:1 for normal text.
const fileSystemModule = "node:fs";
const { readFileSync } = (await import(fileSystemModule)) as {
  readFileSync: (path: string, encoding: string) => string;
};
const stylesheet = readFileSync("src/styles/app.css", "utf8");

function tokens(selector: string): Map<string, string> {
  const escaped = selector.replace(/[[\]"=]/g, "\\$&");
  const body = stylesheet.match(new RegExp(`(?:^|\\n)${escaped}\\s*\\{([^}]*)\\}`))?.[1] ?? "";
  return new Map(
    [...body.matchAll(/(--color-[\w-]+):\s*(#[0-9a-fA-F]{6});/g)].map((m) => [m[1]!, m[2]!]),
  );
}

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((at) => {
    const value = parseInt(hex.slice(at, at + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

function contrast(foreground: string, background: string): number {
  const [high, low] = [luminance(foreground), luminance(background)].sort((a, b) => b - a);
  return (high! + 0.05) / (low! + 0.05);
}

const light = tokens(":root");
const dark = new Map([...light, ...tokens('[data-theme="dark"]')]);

/** [text, background, where app.css uses it]; "#ffffff" is a literal colour. */
const TEXT_ON_BACKGROUND: [string, string, string][] = [
  ["--color-text", "--color-surface", "body text on panels"],
  ["--color-text", "--color-app-bg", "body text on the page"],
  ["--color-text", "--color-surface-alt", "text on alternate rows"],
  ["--color-muted", "--color-surface", "secondary text on panels"],
  ["--color-muted", "--color-app-bg", "secondary text on the page"],
  ["#ffffff", "--color-primary-strong", "primary buttons, active tab, selected cards"],
  ["--color-danger-strong", "--color-surface", "error notices, danger buttons"],
  ["--color-success", "--color-success-bg", "verified badge, success notice"],
  ["--color-success", "--color-surface", "ready and completed status titles"],
  ["--color-warning-ink", "--color-warning-bg", "warning notices"],
];

describe("FE-THEME-017: both themes keep text readable", () => {
  test("the dark theme defines every colour token the light theme does", () => {
    const darkOwn = tokens('[data-theme="dark"]');

    const missing = [...light.keys()].filter((name) => !darkOwn.has(name));

    expect(light.size).toBeGreaterThan(10);
    expect(missing).toEqual([]);
  });

  test.each(
    [
      ["light", light],
      ["dark", dark],
    ].flatMap(([theme, table]) =>
      TEXT_ON_BACKGROUND.map(
        ([text, background, use]) => [theme, use, text, background, table] as const,
      ),
    ),
  )("%s theme: %s meets 4.5:1", (_theme, _use, text, background, table) => {
    const colour = (name: string) =>
      name.startsWith("#") ? name : (table as Map<string, string>).get(name)!;

    const ratio = contrast(colour(text), colour(background));

    expect(ratio).toBeGreaterThanOrEqual(4.5);
  });
});
