/**
 * Requirement: GUI evaluation H3 - a modal dialog moves focus in, keeps Tab
 * inside, closes on Escape and hands focus back (WAI-ARIA Authoring Practices,
 * Dialog (Modal) Pattern; WCAG 2.1.2, 2.4.3).
 * Technique: state_transition_testing, boundary_value_analysis (first / last
 * focusable element)
 * Oracle: Independent - document.activeElement and the close callback
 * Synthetic data: none
 */
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { SettingsDialog } from "../SettingsDialog/SettingsDialog";
import { focusableWithin } from "./useModalBehaviour";

function open(onClose = vi.fn()) {
  const opener = document.createElement("button");
  opener.textContent = "open settings";
  document.body.appendChild(opener);
  opener.focus();
  const view = render(<SettingsDialog onClose={onClose} />);
  return { opener, onClose, view };
}

describe("modal dialog keyboard contract (SettingsDialog)", () => {
  it("moves focus into the dialog when it opens", () => {
    const { opener } = open();
    expect(screen.getByRole("dialog")).toHaveFocus();
    opener.remove();
  });

  it("closes on Escape", async () => {
    const user = userEvent.setup();
    const { opener, onClose } = open();
    await user.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalledTimes(1);
    opener.remove();
  });

  it("wraps Tab from the last focusable control to the first", async () => {
    const user = userEvent.setup();
    const { opener } = open();
    const items = focusableWithin(screen.getByRole("dialog"));
    expect(items.length).toBeGreaterThan(1);
    items[items.length - 1]!.focus();
    await user.tab();
    expect(items[0]).toHaveFocus();
    opener.remove();
  });

  it("wraps Shift+Tab from the first focusable control to the last", async () => {
    const user = userEvent.setup();
    const { opener } = open();
    const items = focusableWithin(screen.getByRole("dialog"));
    items[0]!.focus();
    await user.tab({ shift: true });
    expect(items[items.length - 1]).toHaveFocus();
    opener.remove();
  });

  it("returns focus to the control that opened it", () => {
    const { opener, view } = open();
    view.unmount();
    expect(opener).toHaveFocus();
    opener.remove();
  });
});
