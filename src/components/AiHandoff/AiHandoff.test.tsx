// src/components/AiHandoff/AiHandoff.test.tsx
/**
 * Requirement: TRD 1.4 section 6.4 (DEV-21): a copyable AI hand-off text for a
 * labelled export, and a notice that the recovery file is never uploaded.
 * Technique: requirements_based_testing, equivalence_partitioning
 * Oracle: Independent - verifies DOM text, the clipboard argument and the
 * rule list against the section 6.4 bullets
 * Synthetic data: synthetic prefix RDT only
 */

import { fireEvent, render, screen } from "@testing-library/react";
import { AiHandoff } from "./AiHandoff";
import { handoffInstructions } from "./handoffText";

describe("AiHandoff (DEV-21)", () => {
  test("the instruction text covers every rule of section 6.4", () => {
    const text = handoffInstructions("RDT");
    for (const needle of [
      "[RDT-<LABEL>-<NNNN>]",
      "[RDT-PERSON-0001]",
      "Preserve every tag exactly",
      "Do not rename, translate, reformat or split a tag",
      "Do not invent, infer or substitute a value",
      "Keep repeated tags identical",
      "Do not remove a tag unless",
      "structure and formatting",
      "original file type",
    ]) {
      expect(text).toContain(needle);
    }
  });

  test("a labelled reversible job shows the notice and copies the text", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.assign(navigator, { clipboard: { writeText } });
    render(<AiHandoff reversible prefix="RDT" />);
    expect(screen.getByRole("note")).toHaveTextContent(/Never upload the recovery file/);
    fireEvent.click(screen.getByRole("button", { name: "Copy instructions" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Instructions copied.");
    expect(writeText).toHaveBeenCalledWith(handoffInstructions("RDT"));
  });

  test("a failed copy says so instead of claiming success", async () => {
    Object.assign(navigator, {
      clipboard: { writeText: vi.fn().mockRejectedValue(new Error("denied")) },
    });
    render(<AiHandoff reversible prefix="RDT" />);
    fireEvent.click(screen.getByRole("button", { name: "Copy instructions" }));
    expect(await screen.findByRole("status")).toHaveTextContent(/Copy failed/);
  });

  test("a fixed-tag reversible job shows the notice without the instructions", () => {
    render(<AiHandoff reversible={false} prefix={null} />);
    expect(screen.queryByRole("note")).toBeNull();
    render(<AiHandoff reversible prefix={null} />);
    expect(screen.getByRole("note")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Copy instructions" })).toBeNull();
  });
});
