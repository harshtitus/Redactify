// src/services/workFolder.test.ts
/**
 * Requirement: D-179 (paths confined to the folder the user chose)
 * Technique: state_transition_testing
 * Oracle: Independent - verifies the IPC commands and dialog options called
 */

import { beforeEach, describe, expect, test, vi } from "vitest";

const call = vi.fn();
const openDialog = vi.fn();
vi.mock("./tauriClient", () => ({ call: (...args: unknown[]) => call(...args) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => openDialog(...args),
  save: vi.fn(),
}));

// The shared setup imports the stores, which load documentService with the
// real client before this file's mocks exist, so import a fresh copy.
async function pickDocument(): Promise<string | null> {
  vi.resetModules();
  const service = await import("./documentService");
  return service.pickDocument();
}

describe("pickDocument and the work folder", () => {
  beforeEach(() => {
    call.mockReset();
    openDialog.mockReset();
  });

  test("with no folder chosen, the folder picker runs first and the file picker opens there", async () => {
    call.mockImplementation((command: string) =>
      Promise.resolve(command === "get_work_folder" ? null : "C:/work"),
    );
    openDialog.mockResolvedValue("C:/work/a.txt");

    expect(await pickDocument()).toBe("C:/work/a.txt");
    expect(call.mock.calls.map((args) => args[0])).toEqual([
      "get_work_folder",
      "choose_work_folder",
    ]);
    expect(openDialog.mock.calls[0]?.[0]).toMatchObject({ defaultPath: "C:/work" });
  });

  test("cancelling the folder picker opens no file picker", async () => {
    call.mockResolvedValue(null);

    expect(await pickDocument()).toBeNull();
    expect(openDialog).not.toHaveBeenCalled();
  });

  test("with a folder chosen, the folder picker does not run again", async () => {
    call.mockResolvedValue("C:/work");
    openDialog.mockResolvedValue("C:/work/a.txt");

    await pickDocument();
    expect(call.mock.calls.map((args) => args[0])).toEqual(["get_work_folder"]);
  });
});
