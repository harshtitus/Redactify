import { describe, expect, it } from "vitest";
import { verificationGate, type VerificationReport } from "./redaction";

const report = (code: string): VerificationReport => ({
  passed: true,
  checked_rules: 2,
  remaining_matches: 0,
  metadata_checked: true,
  raw_content_checked: true,
  ocr_checked: false,
  output_reopened: true,
  annotations_checked: true,
  warnings: [{ code, count: 1, message: "m" }],
});

describe("verificationGate and TRD section 70.1 codes", () => {
  it("does not fail a clean output because of a NOTICE", () => {
    expect(verificationGate(report("NOTICE"))).toBe("verified_with_warnings");
  });

  it("still fails when a verification step could not run (GENERAL)", () => {
    expect(verificationGate(report("GENERAL"))).toBe("failed");
  });
});
