/**
 * Requirement: TRD 1.4 section 59.6 (DEF-17 option A, D-129): a pinned preset
 * file imports directly; an unpinned one shows its SHA-256 and is imported
 * once, trusted then imported, or cancelled.
 * Technique: state_transition_testing
 * Oracle: Independent - DOM text and the service calls made
 * Synthetic data: synthetic path and hash only
 */

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { PresetSelector } from "./PresetSelector";
import * as trust from "../../services/presetTrustService";
import { useRuleStore } from "../../stores/ruleStore";

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue("C:/synthetic/pack.json"),
  save: vi.fn(),
}));
vi.mock("../../services/presetTrustService", () => ({
  inspectPresetFile: vi.fn(),
  trustPresetFile: vi.fn().mockResolvedValue({ sha256: "a".repeat(64), trusted: true }),
  untrustPresetHash: vi.fn(),
}));

describe("PresetSelector trust pins (D-129)", () => {
  const importPreset = vi.fn().mockResolvedValue(true);
  beforeEach(() => {
    importPreset.mockClear();
    vi.mocked(trust.trustPresetFile).mockClear();
    useRuleStore.setState({ presets: [], enabledPresets: [], importPreset } as never);
  });

  test("a pinned file imports without asking", async () => {
    vi.mocked(trust.inspectPresetFile).mockResolvedValue({ sha256: "a".repeat(64), trusted: true });
    render(<PresetSelector allowImport />);
    fireEvent.click(screen.getByRole("button", { name: "Import a preset from a JSON file" }));
    await waitFor(() => expect(importPreset).toHaveBeenCalledWith("C:/synthetic/pack.json"));
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  test("an unpinned file shows its hash; Trust and import pins it first", async () => {
    vi.mocked(trust.inspectPresetFile).mockResolvedValue({
      sha256: "b".repeat(64),
      trusted: false,
    });
    render(<PresetSelector allowImport />);
    fireEvent.click(screen.getByRole("button", { name: "Import a preset from a JSON file" }));
    expect(await screen.findByTestId("preset-sha256")).toHaveTextContent("b".repeat(64));
    expect(importPreset).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Trust and import" }));
    await waitFor(() => expect(importPreset).toHaveBeenCalledTimes(1));
    expect(trust.trustPresetFile).toHaveBeenCalledWith("C:/synthetic/pack.json");
  });

  test("Cancel imports nothing", async () => {
    vi.mocked(trust.inspectPresetFile).mockResolvedValue({
      sha256: "c".repeat(64),
      trusted: false,
    });
    render(<PresetSelector allowImport />);
    fireEvent.click(screen.getByRole("button", { name: "Import a preset from a JSON file" }));
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(importPreset).not.toHaveBeenCalled();
    expect(trust.trustPresetFile).not.toHaveBeenCalled();
  });
});
