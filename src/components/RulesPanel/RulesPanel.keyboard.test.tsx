/**
 * Requirement: GUI evaluation H2 - the rule-source tabs follow the WAI-ARIA
 * Authoring Practices Tabs pattern: one tab in the Tab order, arrow keys / Home
 * / End move and activate, and each tab controls a labelled tabpanel.
 * Technique: state_transition_testing, boundary_value_analysis (wrap at both ends)
 * Oracle: Independent - roles, tabindex, aria-selected and focus in the DOM
 * Synthetic data: none
 */
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { RulesPanel } from "./RulesPanel";

const tabs = () => screen.getAllByRole("tab");

describe("RulesPanel tabs keyboard support", () => {
  it("puts only the selected tab in the Tab order", () => {
    render(<RulesPanel />);
    const all = tabs();
    expect(all).toHaveLength(5);
    all.forEach((tab, index) => {
      expect(tab).toHaveAttribute("tabindex", index === 0 ? "0" : "-1");
    });
  });

  it("moves and activates with ArrowRight, wrapping from the last tab to the first", async () => {
    const user = userEvent.setup();
    render(<RulesPanel />);
    tabs()[0]!.focus();
    await user.keyboard("{ArrowRight}");
    expect(tabs()[1]).toHaveFocus();
    expect(tabs()[1]).toHaveAttribute("aria-selected", "true");
    expect(tabs()[1]).toHaveAttribute("tabindex", "0");
    expect(tabs()[0]).toHaveAttribute("tabindex", "-1");

    await user.keyboard("{End}");
    expect(tabs()[4]).toHaveFocus();
    await user.keyboard("{ArrowRight}");
    expect(tabs()[0]).toHaveFocus();
    expect(tabs()[0]).toHaveAttribute("aria-selected", "true");
  });

  it("moves with ArrowLeft, wrapping from the first tab to the last, and Home jumps to the first", async () => {
    const user = userEvent.setup();
    render(<RulesPanel />);
    tabs()[0]!.focus();
    await user.keyboard("{ArrowLeft}");
    expect(tabs()[4]).toHaveFocus();
    await user.keyboard("{Home}");
    expect(tabs()[0]).toHaveFocus();
  });

  it("leaves other keys alone", async () => {
    const user = userEvent.setup();
    render(<RulesPanel />);
    tabs()[0]!.focus();
    await user.keyboard("a");
    expect(tabs()[0]).toHaveFocus();
  });

  it("gives the selected tab a labelled tabpanel it controls", async () => {
    const user = userEvent.setup();
    render(<RulesPanel />);
    const panel = screen.getByRole("tabpanel");
    expect(tabs()[0]).toHaveAttribute("aria-controls", panel.id);
    expect(panel).toHaveAttribute("aria-labelledby", tabs()[0]!.id);

    tabs()[0]!.focus();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("tabpanel")).toHaveAttribute("aria-labelledby", tabs()[1]!.id);
  });
});
