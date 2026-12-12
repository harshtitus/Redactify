/**
 * Vitest setup.
 *
 * Loads the jest-dom matchers and resets the stores between tests, because the
 * stores are module-level singletons and state would otherwise leak across cases.
 */

import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, vi } from "vitest";
import { cleanup } from "@testing-library/react";

import { useApplicationStore } from "../stores/applicationStore";
import { useDocumentStore } from "../stores/documentStore";
import { useRuleStore } from "../stores/ruleStore";
import { useSettingsStore } from "../stores/settingsStore";
import { DEFAULT_SETTINGS } from "../types/recovery";
import { DEFAULT_FORMAT_OPTIONS } from "../types/redaction";

// jsdom does not implement window.matchMedia (vitest issue #821). The theme
// code in settingsStore and Header calls it during render; without the mock
// every test that renders the Header dies with
// "TypeError: window.matchMedia is not a function".
// "matches: false" means "prefers-color-scheme: dark" does not match, so
// "system" resolves to light in tests.
if (typeof window.matchMedia !== "function") {
  Object.defineProperty(window, "matchMedia", {
    writable: true,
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
}

// Mock the ruleService to avoid Tauri backend dependency in tests
vi.mock("../services/ruleService", () => ({
  validateRule: vi.fn().mockResolvedValue({ valid: true, error: null }),
  addRule: vi.fn().mockResolvedValue([]),
  setRules: vi.fn().mockResolvedValue([]),
  listRules: vi.fn().mockResolvedValue([]),
  loadPresets: vi.fn().mockResolvedValue({ schema_version: 1, presets: [] }),
  saveCustomPreset: vi.fn().mockResolvedValue(undefined),
  listCustomPresets: vi.fn().mockResolvedValue([]),
  deleteCustomPreset: vi.fn().mockResolvedValue(undefined),
  renameCustomPreset: vi.fn().mockResolvedValue(undefined),
  importCustomPreset: vi.fn().mockResolvedValue(""),
  exportCustomPreset: vi.fn().mockResolvedValue(undefined),
  suggestLabel: vi.fn().mockResolvedValue(null),
}));

beforeEach(() => {
  useApplicationStore.setState({ status: "ready", currentJobId: null, error: null });
  useDocumentStore.setState({
    sourcePath: "C:/test/sample.pdf",
    fileName: "sample.pdf",
    fileType: "PDF",
    pageCount: 0,
    fileSize: 0,
    warnings: [],
    preview: null,
    outputPath: null,
  });
  useRuleStore.setState({
    activeRules: [],
    // Presets are loaded lazily; some tests need built-in presets available.
    // Presets are loaded by loadPresets() from the Rust backend; in tests we
    // manually set them since the backend isn't available in jsdom.
    presets: [
      {
        id: "pii",
        name: "PII",
        description: "Personal Identifiable Information",
        protected: true,
        rules: [
          {
            id: "rule-pii-1",
            name: "SSN",
            pattern: "\\b\\d{3}-\\d{2}-\\d{4}\\b",
            category: "pii",
            label: "SSN",
          },
          {
            id: "rule-pii-2",
            name: "Email",
            pattern: "\\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\\.[A-Z]{2,}\\b",
            category: "pii",
            label: "email",
          },
        ],
      },
      {
        id: "financial",
        name: "Financial",
        description: "Financial information",
        protected: true,
        rules: [
          {
            id: "rule-fin-1",
            name: "Credit Card",
            pattern: "\\b\\d{4}[- ]?\\d{4}[- ]?\\d{4}[- ]?\\d{4}\\b",
            category: "financial",
            label: "credit card",
          },
        ],
      },
      {
        id: "credential",
        name: "Credentials",
        description: "Login credentials",
        protected: true,
        rules: [
          {
            id: "rule-cred-1",
            name: "Password",
            pattern: "\\b(?=.*[a-z])(?=.*[A-Z])(?=.*\\d)[A-Za-z\\d]{8,}\\b",
            category: "credential",
            label: "password",
          },
        ],
      },
    ],
    enabledPresets: ["pii", "financial", "credential"],
    matches: [],
    warnings: [],
  });
  useSettingsStore.setState({
    settings: DEFAULT_SETTINGS,
    replacementTag: DEFAULT_SETTINGS.default_redaction_tag,
    mode: DEFAULT_SETTINGS.default_mode,
    caseSensitiveDefault: false,
    outputDirectory: null,
    // The app-level OCR switch and the per-job option are the same decision,
    // so the fixture keeps them in step: a store whose two halves disagreed
    // would let a test pass on a state the application cannot reach.
    ocrEnabled: true,
    formatOptions: DEFAULT_FORMAT_OPTIONS,
    // DEV-24 (D-105): the RDT default (TRD 1.4 sections 40.2 and 56).
    labelPrefix: "RDT",
  });
});

afterEach(() => {
  cleanup();
});
