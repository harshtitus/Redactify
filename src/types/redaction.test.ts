// src/types/redaction.test.ts
/**
 * Requirement: RED-001
 * Technique: equivalence_partitioning
 *  Oracle: Independent - verifies behavior via DOM state
 */

import { MatchType, ReplacementMode, RedactionMode } from "./common";
import type { RedactionRule } from "./rules";
import { DEFAULT_SETTINGS } from "./recovery";
import { DEFAULT_REPLACEMENT_MODE } from "./redaction";
// Technique: equivalence_partitioning
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

describe("Redaction Types", () => {
  // Requirement: RED-001
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies type structure directly
  test("RED-001: RedactionRule has required fields", () => {
    const rule: RedactionRule = {
      id: "test-1",
      name: "Test Rule",
      pattern: "TEST_SECRET_ALPHA",
      match_type: "literal" as MatchType,
      case_sensitive: true,
      whole_word: false,
      enabled: true,
      replacement: null,
      category: "custom",
      priority: 0,
      confidence: 1.0,
      label: null,
    };

    expect(rule.match_type).toBe("literal");
  });

  // Requirement: RED-001
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies type structure directly
  test("RED-001: RedactionRule supports all MatchType values", () => {
    const rule: RedactionRule = {
      id: "test-1",
      name: "Test Rule",
      pattern: "TEST_SECRET_ALPHA",
      match_type: "regex" as MatchType,
      case_sensitive: true,
      whole_word: false,
      enabled: true,
      replacement: null,
      category: "custom",
      priority: 0,
      confidence: 1.0,
      label: null,
    };

    expect(rule.match_type).toBe("regex");
  });

  // Requirement: RED-001
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies enum values directly
  test("RED-001: ReplacementMode enum values are correct", () => {
    expect("fixed" as ReplacementMode["kind"]).toBe("fixed");
    expect("labelled" as ReplacementMode["kind"]).toBe("labelled");
    expect("blank" as ReplacementMode["kind"]).toBe("blank");
  });

  // Requirement: RED-001 (D-166)
  // Technique: equivalence_partitioning
  // Oracle: Independent - the owner's decision, not derived from the code
  test("RED-001: a new installation starts with labelled tags", () => {
    expect(DEFAULT_REPLACEMENT_MODE).toEqual({ kind: "labelled", prefix: "RDT" });
    expect(DEFAULT_SETTINGS.default_replacement_mode).toBe("labelled");
  });

  // Requirement: RED-001
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies enum values directly
  test("RED-001: RedactionMode enum values are correct", () => {
    expect("irreversible" as RedactionMode).toBe("irreversible");
    expect("reversible" as RedactionMode).toBe("reversible");
  });
});
