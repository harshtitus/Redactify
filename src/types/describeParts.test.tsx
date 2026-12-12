// src/types/describeParts.test.tsx
/**
 * Requirement: P6 (2026-11-29): the restore message says what was restored
 * beyond the text values, and what could not be and why; D-74, D-75.
 * Technique: equivalence_partitioning
 * Oracle: Independent - expected sentences written out by hand
 */

import { fireEvent, render, screen } from "@testing-library/react";
import { describeParts } from "./recovery";
import { RecoveryDialog } from "../components/RecoveryDialog/RecoveryDialog";
import * as recoveryService from "../services/recoveryService";

vi.mock("../services/recoveryService", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../services/recoveryService")>();
  return {
    ...actual,
    restoreDocument: vi.fn(),
    checkRestoreMatch: vi.fn().mockResolvedValue({ matches: true, rehydration_capable: true }),
  };
});

const none = {
  images_restored: 0,
  properties_restored: 0,
  images_not_restored: 0,
  properties_not_restored: 0,
};

describe("describeParts", () => {
  test("nothing beyond the text: no extra sentence (older backends send nothing)", () => {
    expect(describeParts(undefined)).toBe("");
    expect(describeParts(none)).toBe("");
  });

  test("restored images and properties are named, singular and plural", () => {
    expect(describeParts({ ...none, images_restored: 1, properties_restored: 1 })).toBe(
      " Also restored: 1 image and 1 document-properties part.",
    );
    expect(describeParts({ ...none, images_restored: 2, properties_restored: 3 })).toBe(
      " Also restored: 2 images and 3 document-properties parts.",
    );
  });

  test("parts that could not be restored say why", () => {
    expect(describeParts({ ...none, images_restored: 1, images_not_restored: 1 })).toBe(
      " Also restored: 1 image. Not restored: 1 image, changed after redaction.",
    );
  });
});

test("the exact restore message includes the parts put back", async () => {
  vi.mocked(recoveryService.restoreDocument).mockResolvedValueOnce({
    restored_count: 510,
    output_path: "C:/synthetic/restored.docx",
    parts: { ...none, images_restored: 1, properties_restored: 1 },
  });
  render(<RecoveryDialog mode="restore" onClose={vi.fn()} />);
  fireEvent.change(screen.getByLabelText("Redacted document"), {
    target: { value: "C:/synthetic/r.docx" },
  });
  fireEvent.change(screen.getByLabelText("Recovery file"), {
    target: { value: "C:/synthetic/r.docx.rcpt" },
  });
  fireEvent.change(screen.getByLabelText("Restore to"), {
    target: { value: "C:/synthetic/restored.docx" },
  });
  fireEvent.change(screen.getByLabelText(/^password$/i), { target: { value: "pw" } });
  fireEvent.click(screen.getByRole("button", { name: "Restore Document" }));

  expect(
    await screen.findByText(
      "Restored 510 value(s) to C:/synthetic/restored.docx. Also restored: 1 image and 1 document-properties part.",
    ),
  ).toBeInTheDocument();
});
