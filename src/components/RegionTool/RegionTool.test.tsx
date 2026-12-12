/**
 * D-143, MR-8: the drawing view. Written before the feature.
 *
 * Requirement: MR-8 (docs/REQUIREMENT_TRACEABILITY.md)
 * Technique: state_transition_testing, use_case_testing
 * Oracle: Independent - DOM state and the commands sent to the mocked bridge
 * Synthetic data: a one-pixel PNG and pixel sizes only
 */

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, test, vi } from "vitest";

const call = vi.fn();
vi.mock("../../services/tauriClient", () => ({ call: (...args: unknown[]) => call(...args) }));

import { RegionTool } from "./RegionTool";

const ONE_PIXEL_PNG =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

function preview(page: number) {
  return { page, page_count: 2, width_px: 200, height_px: 100, png_base64: ONE_PIXEL_PNG };
}

function answer(command: string, args?: { page?: number }) {
  if (command === "render_page_preview") return Promise.resolve(preview(args?.page ?? 1));
  if (command === "set_manual_regions")
    return Promise.resolve((args as never as { regions: unknown[] }).regions.length);
  return Promise.resolve(null);
}

function drag(from: [number, number], to: [number, number]) {
  const surface = screen.getByTestId("region-surface");
  fireEvent.mouseDown(surface, { clientX: from[0], clientY: from[1] });
  fireEvent.mouseMove(surface, { clientX: to[0], clientY: to[1] });
  fireEvent.mouseUp(surface, { clientX: to[0], clientY: to[1] });
}

describe("RegionTool", () => {
  beforeEach(() => {
    call.mockReset();
    call.mockImplementation(answer);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
      x: 0,
      y: 0,
      left: 0,
      top: 0,
      right: 200,
      bottom: 100,
      width: 200,
      height: 100,
      toJSON: () => ({}),
    });
  });

  async function open(onClose = vi.fn()) {
    render(<RegionTool documentId="C:/synthetic/a.pdf" onClose={onClose} />);
    await screen.findByRole("img", { name: /page 1 of 2/i });
    return onClose;
  }

  test("it asks for page 1 and shows it", async () => {
    await open();
    expect(call).toHaveBeenCalledWith("render_page_preview", {
      documentId: "C:/synthetic/a.pdf",
      page: 1,
      maxWidthPx: expect.any(Number),
    });
  });

  test("dragging adds a box that is listed", async () => {
    await open();
    expect(screen.getByRole("button", { name: /undo last box/i })).toBeDisabled();
    drag([50, 25], [150, 75]);
    expect(await screen.findByText(/box 1, page 1/i)).toBeInTheDocument();
    expect(screen.getByText(/1 box\b/i)).toBeInTheDocument();
  });

  test("a tiny drag adds nothing", async () => {
    await open();
    drag([10, 10], [12, 12]);
    expect(screen.queryByText(/box 1/i)).not.toBeInTheDocument();
  });

  test("undo removes the last box and clear removes all", async () => {
    const user = userEvent.setup();
    await open();
    drag([10, 10], [60, 60]);
    drag([70, 10], [120, 60]);
    expect(await screen.findByText(/box 2, page 1/i)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /undo last box/i }));
    expect(screen.queryByText(/box 2/i)).not.toBeInTheDocument();
    expect(screen.getByText(/box 1, page 1/i)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /clear boxes/i }));
    expect(screen.queryByText(/box 1/i)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /clear boxes/i })).toBeDisabled();
  });

  test("Apply sends every box, with its page, and closes with the count", async () => {
    const user = userEvent.setup();
    const onClose = await open();
    drag([50, 25], [150, 75]);
    await user.click(screen.getByRole("button", { name: /next page/i }));
    await screen.findByRole("img", { name: /page 2 of 2/i });
    drag([0, 0], [100, 50]);
    await user.click(screen.getByRole("button", { name: /apply boxes/i }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith("set_manual_regions", {
        documentId: "C:/synthetic/a.pdf",
        regions: [
          { page: 1, x: 0.25, y: 0.25, width: 0.5, height: 0.5 },
          { page: 2, x: 0, y: 0, width: 0.5, height: 0.5 },
        ],
      }),
    );
    expect(onClose).toHaveBeenCalledWith(2);
  });

  test("Apply with no boxes clears the held set", async () => {
    const user = userEvent.setup();
    const onClose = await open();
    await user.click(screen.getByRole("button", { name: /apply boxes/i }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith("clear_manual_regions", {
        documentId: "C:/synthetic/a.pdf",
      }),
    );
    expect(onClose).toHaveBeenCalledWith(0);
  });

  test("Cancel sends nothing and releases the page picture", async () => {
    const user = userEvent.setup();
    const onClose = await open();
    drag([50, 25], [150, 75]);
    call.mockClear();
    await user.click(screen.getByRole("button", { name: /cancel/i }));
    expect(onClose).toHaveBeenCalledWith(null);
    expect(call).not.toHaveBeenCalledWith("set_manual_regions", expect.anything());
    expect(screen.queryByRole("img")).not.toBeInTheDocument();
  });

  test("a failed page render is announced and no picture is shown", async () => {
    call.mockImplementation((command: string) =>
      command === "render_page_preview"
        ? Promise.reject({ code: "UNSUPPORTED_FILE_TYPE", message: "The page could not be drawn." })
        : Promise.resolve(null),
    );
    render(<RegionTool documentId="C:/synthetic/a.pdf" onClose={vi.fn()} />);
    expect(await screen.findByRole("alert")).toHaveTextContent(/could not be drawn/i);
    expect(screen.queryByRole("img")).not.toBeInTheDocument();
  });
});
