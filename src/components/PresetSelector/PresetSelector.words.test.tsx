/**
 * Requirement: D-144 (UW-6): the Presets tab shows where the user keeps their
 * own words, how many each built-in preset has, why a file was skipped, and
 * reloads on request.
 * Technique: requirements_based_testing
 * Oracle: Independent - DOM text and the store action called
 * Synthetic data: synthetic folder and counts only
 */

import { fireEvent, render, screen } from "@testing-library/react";
import { PresetSelector } from "./PresetSelector";
import { useRuleStore } from "../../stores/ruleStore";

vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

const preset = (
  id: string,
  name: string,
  extra_words: number,
  extra_words_problem: string | null,
) => ({
  id,
  name,
  description: "",
  protected: true,
  rules: [],
  extra_words,
  extra_words_problem,
});

describe("own words in the preset list (D-144)", () => {
  const loadPresets = vi.fn().mockResolvedValue(undefined);
  beforeEach(() => {
    loadPresets.mockClear();
    useRuleStore.setState({
      presets: [
        preset("pii", "PII", 3, null),
        preset("legal", "Legal", 0, "The file has more than 1000 words."),
        preset("financial", "Financial", 0, null),
      ],
      enabledPresets: [],
      presetsFolder: "C:/synthetic/presets",
      loadPresets,
    } as never);
  });

  test("shows the folder, a count where there are words, and a skipped file reason", () => {
    render(<PresetSelector />);
    expect(screen.getByText("C:/synthetic/presets")).toBeInTheDocument();
    expect(screen.getByText("3 of your words")).toBeInTheDocument();
    expect(screen.getByText(/more than 1000 words/)).toBeInTheDocument();
    expect(screen.queryByText(/0 of your words/)).toBeNull();
  });

  test("Reload asks the store to load the presets again", () => {
    render(<PresetSelector />);
    fireEvent.click(screen.getByRole("button", { name: /reload your words/i }));
    expect(loadPresets).toHaveBeenCalledTimes(1);
  });

  test("shows no folder note when the backend gave no folder", () => {
    useRuleStore.setState({ presetsFolder: null } as never);
    render(<PresetSelector />);
    expect(screen.queryByRole("button", { name: /reload your words/i })).toBeNull();
  });
});
