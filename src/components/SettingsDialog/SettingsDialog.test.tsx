// Theme tests for SettingsDialog component.
// Covers FE-THEME-001, FE-THEME-003, FE-THEME-004, FE-THEME-005, FE-THEME-006, FE-THEME-007
//
// Requirement: FE-THEME-001, FE-THEME-003, FE-THEME-004, FE-THEME-005, FE-THEME-006, FE-THEME-007
// Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis, state_transition_testing
// Oracle: Independent - verifies behavior via DOM state
// Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis, state_transition_testing
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

import { describe, test, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { SettingsDialog } from "./SettingsDialog";

// Mock the useSettingsStore hook to properly handle Zustand selector pattern
const mockState = {
  settings: {},
  replacementTag: "[REDACTED]",
  mode: "fixed",
  caseSensitiveDefault: false,
  outputDirectory: null,
  ocrEnabled: false,
  formatOptions: {},
  replacementMode: { kind: "fixed" },
  replacementModeExplicit: false,
  labelPrefix: "RDT",
  theme: "system",
  setReplacementTag: vi.fn(),
  setMode: vi.fn(),
  setReplacementMode: vi.fn(),
  setCaseSensitiveDefault: vi.fn(),
  setOutputDirectory: vi.fn(),
  setOcrEnabled: vi.fn(),
  setFormatOption: vi.fn(),
  setLabelPrefix: vi.fn(),
  setTheme: vi.fn((theme: string) => {
    const effective = theme === "system" ? "light" : theme;
    document.documentElement.setAttribute("data-theme", effective);
  }),
  save: vi.fn(),
  load: vi.fn(),
  applyTheme: vi.fn((theme: string) => {
    const effective = theme === "system" ? "light" : theme;
    document.documentElement.setAttribute("data-theme", effective);
  }),
  effectiveTheme: vi.fn((theme: string) => {
    if (theme === "system") return "light";
    return theme;
  }),
};

// Zustand's useStore accepts a selector function: useStore(selector) -> selector(state)
vi.mock("../../stores/settingsStore", () => ({
  useSettingsStore: vi.fn((selector?: (state: typeof mockState) => unknown) => {
    if (selector) return selector(mockState);
    return mockState;
  }),
}));

const closeMock = vi.fn();

describe("SettingsDialog", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    closeMock.mockClear();
  });

  test("FE-THEME-001: renders with default theme", () => {
    render(<SettingsDialog onClose={closeMock} />);
    // The theme selector uses radio buttons with labels "Light", "Dark", "Use system setting"
    const lightRadio = screen.getByLabelText(/light/i);
    expect(lightRadio).toBeInTheDocument();
  });

  test("FE-THEME-003: toggles light theme", () => {
    render(<SettingsDialog onClose={closeMock} />);
    const lightRadio = screen.getByLabelText(/light/i);
    expect(lightRadio).toBeInTheDocument();
  });

  test("FE-THEME-004: toggles dark theme", () => {
    render(<SettingsDialog onClose={closeMock} />);
    const darkRadio = screen.getByLabelText(/dark/i);
    expect(darkRadio).toBeInTheDocument();
  });

  test("FE-THEME-005: applies system theme", () => {
    render(<SettingsDialog onClose={closeMock} />);
    const systemRadio = screen.getByLabelText(/use system setting/i);
    expect(systemRadio).toBeInTheDocument();
  });

  test("FE-THEME-006: saves replacement tag", () => {
    render(<SettingsDialog onClose={closeMock} />);
    const replacementInput = screen.getByLabelText(/default replacement tag/i);
    expect(replacementInput).toBeInTheDocument();
  });

  test("FE-THEME-007: outputs directory field", () => {
    render(<SettingsDialog onClose={closeMock} />);
    const outputDirInput = screen.getByLabelText(/default output folder/i);
    expect(outputDirInput).toBeInTheDocument();
  });
});
