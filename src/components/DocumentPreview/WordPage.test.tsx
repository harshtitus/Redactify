/**
 * Requirement: D-150. The Word preview is offline: no link in it goes anywhere.
 * Technique: requirements_based_testing
 * Oracle: Independent - DOM attributes
 * Synthetic data: none
 */
import { act, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { WordPage } from "./WordPage";

vi.mock("docx-preview", () => ({
  renderAsync: vi.fn(async (_data: unknown, element: HTMLElement) => {
    element.innerHTML =
      '<p><a href="https://example.invalid/x">link</a></p><iframe srcdoc="<a href=x>y</a>"></iframe>';
  }),
}));

describe("WordPage", () => {
  it("removes every link target from the drawn page", async () => {
    render(<WordPage base64="AA==" zoom={1} />);
    await act(async () => {});
    expect(screen.getByText("link")).not.toHaveAttribute("href");
  });

  // F57: embedded HTML (altChunk) runs with no script, origin or top navigation.
  it("sandboxes every embedded HTML frame", async () => {
    const { container } = render(<WordPage base64="AA==" zoom={1} />);
    await act(async () => {});
    const frame = container.querySelector("iframe");
    expect(frame).toHaveAttribute("sandbox", "");
  });
});
