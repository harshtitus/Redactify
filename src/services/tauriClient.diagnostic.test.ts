/**
 * Requirement: TRD 1.4 section 68 (DEF-10 option A, D-124): a backend error's
 * diagnostic identifier reaches the AppError the interface shows.
 * Technique: equivalence_partitioning
 * Oracle: Independent - compares the AppError fields
 * Synthetic data: synthetic codes and messages only
 */

import { IpcError } from "./tauriClient";

describe("IpcError diagnostic (D-124)", () => {
  test("kept when sent", () => {
    expect(
      new IpcError("AUTHENTICATION_FAILED", "Wrong password.", "REC-003").toAppError(),
    ).toEqual({
      code: "AUTHENTICATION_FAILED",
      message: "Wrong password.",
      diagnostic: "REC-003",
    });
  });

  test("absent when not sent", () => {
    expect(new IpcError("IO_ERROR", "Disk.").toAppError()).toEqual({
      code: "IO_ERROR",
      message: "Disk.",
    });
  });
});
