/**
 * Requirement: GUI evaluation H5 - Settings lists optional features from a
 * registry; a planned feature (AI-assisted word filtering) is shown disabled and
 * labelled, never as a working switch.
 * Technique: requirements_based_testing, equivalence_partitioning (planned /
 * available with a setting / available without one)
 * Oracle: Independent - DOM state of the checkbox and the registry's own fields
 * Synthetic data: none
 */
import { render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { FEATURES, isFeatureToggleable, type FeatureDescriptor } from "../../types/features";
import { SettingsDialog } from "./SettingsDialog";

describe("Settings optional features", () => {
  it("lists every registry entry as a disabled, unchecked, labelled switch while planned", () => {
    render(<SettingsDialog onClose={vi.fn()} />);
    const group = screen.getByTestId("optional-features");
    expect(within(group).getByText("Optional features")).toBeInTheDocument();

    for (const feature of FEATURES) {
      expect(feature.status).toBe("planned");
      const input = within(group).getByRole("checkbox", { name: new RegExp(feature.label) });
      expect(input).toBeDisabled();
      expect(input).not.toBeChecked();
    }
    expect(within(group).getAllByText("Planned")).toHaveLength(FEATURES.length);
  });

  it("says AI-assisted filtering is not available and runs on this device", () => {
    render(<SettingsDialog onClose={vi.fn()} />);
    const group = screen.getByTestId("optional-features");
    expect(within(group).getByText(/AI-assisted word filtering/)).toBeInTheDocument();
    expect(within(group).getAllByText(/Not available in this version/).length).toBeGreaterThan(0);
    expect(within(group).getByText(/on this device/)).toBeInTheDocument();
  });

  it("keeps feature ids unique", () => {
    const ids = FEATURES.map((feature) => feature.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe("isFeatureToggleable", () => {
  const base: FeatureDescriptor = {
    id: "x",
    label: "X",
    description: "d",
    status: "planned",
    reference: "r",
  };

  it("is false for a planned feature, even one that names a setting", () => {
    expect(isFeatureToggleable(base)).toBe(false);
    expect(isFeatureToggleable({ ...base, setting: "x_enabled" })).toBe(false);
  });

  it("is false for an available feature with no setting (a registry mistake)", () => {
    expect(isFeatureToggleable({ ...base, status: "available" })).toBe(false);
  });

  it("is true only for an available feature that names its setting", () => {
    expect(isFeatureToggleable({ ...base, status: "available", setting: "x_enabled" })).toBe(true);
  });
});
