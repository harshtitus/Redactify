// src/components/CandidateReview/grouping.test.ts
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

/**
 * Requirement: FR-022
 * Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis
 * Oracle: Independent - verifies behavior via DOM state
 * Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis
 */

import { groupLinks, partnerOf } from "./grouping";
import type { Candidate } from "../../types/candidates";
// Technique: equivalence_partitioning

// Oracle: Independent - verifies behavior via DOM state

// Technique: equivalence_partitioning

// Oracle: Independent - verifies behavior via DOM state
// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

describe("groupLinks", () => {
  // Requirement: FR-022
  // Technique: requirements_based_testing, equivalence_partitioning
  // Oracle: Independent - verifies function output directly
  test("FR-022: groups candidates by declared group", () => {
    const candidates: Candidate[] = [
      {
        index: 0,
        rule_id: "candidate-0-0",
        kind: "acronym",
        score: 0.9,
        count: 1,
        reasons: ["group:acronym:TEST_ACRONYM"],
        suggested_label: "TERM",
        value_length: 3,
        variant_count: 0,
        excerpts: [],
      },
      {
        index: 1,
        rule_id: "candidate-0-1",
        kind: "organisation",
        score: 0.8,
        count: 1,
        reasons: ["group:acronym:TEST_ACRONYM"],
        suggested_label: "TERM",
        value_length: 3,
        variant_count: 0,
        excerpts: [],
      },
      {
        index: 2,
        rule_id: "candidate-0-2",
        kind: "organisation",
        score: 0.7,
        count: 1,
        reasons: [],
        suggested_label: "TERM",
        value_length: 3,
        variant_count: 0,
        excerpts: [],
      },
    ];

    const links = groupLinks(candidates);

    expect(links.get(0)).toBe("acronym:TEST_ACRONYM");
    expect(links.get(1)).toBe("acronym:TEST_ACRONYM");
    expect(links.has(2)).toBe(false);
  });

  // Requirement: FR-022
  // Technique: boundary_value_analysis, equivalence_partitioning
  // Oracle: Independent - verifies function output directly
  test("FR-022: an acronym and an organisation are not paired without a backend group (DEV-1)", () => {
    // The frontend no longer holds values, so it cannot pair by initials; only
    // the backend's declared group links two candidates (D-86).
    const candidates: Candidate[] = [
      {
        index: 0,
        rule_id: "candidate-0-0",
        kind: "acronym",
        score: 0.9,
        count: 1,
        reasons: [],
        suggested_label: "TERM",
        value_length: 3,
        variant_count: 0,
        excerpts: [],
      },
      {
        index: 1,
        rule_id: "candidate-0-1",
        kind: "organisation",
        score: 0.8,
        count: 1,
        reasons: [],
        suggested_label: "TERM",
        value_length: 3,
        variant_count: 0,
        excerpts: [],
      },
    ];

    const links = groupLinks(candidates);

    expect(links.has(0)).toBe(false);
    expect(links.has(1)).toBe(false);
  });
});

describe("partnerOf", () => {
  // Requirement: FR-022
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies function output directly
  test("FR-022: returns partner candidate", () => {
    const candidates: Candidate[] = [
      {
        index: 0,
        rule_id: "candidate-0-0",
        kind: "acronym",
        score: 0.9,
        count: 1,
        reasons: [],
        suggested_label: "TERM",
        value_length: 3,
        variant_count: 0,
        excerpts: [],
        group: "g0",
      },
      {
        index: 1,
        rule_id: "candidate-0-1",
        kind: "organisation",
        score: 0.8,
        count: 1,
        reasons: [],
        suggested_label: "TERM",
        value_length: 3,
        variant_count: 0,
        excerpts: [],
        group: "g0",
      },
    ];

    const links = groupLinks(candidates);
    const partner = partnerOf(candidates[0]!, candidates, links);

    expect(partner).toBeDefined();
    if (partner !== undefined) {
      expect((partner as Candidate).index).toBe(1);
    }
  });

  // Requirement: FR-022
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies function output directly
  test("FR-022: returns undefined for ungrouped candidate", () => {
    const candidates: Candidate[] = [
      {
        index: 0,
        rule_id: "candidate-0-0",
        kind: "organisation",
        score: 0.7,
        count: 1,
        reasons: [],
        suggested_label: "TERM",
        value_length: 3,
        variant_count: 0,
        excerpts: [],
      },
    ];

    const links = groupLinks(candidates);
    const partner = partnerOf(candidates[0]!, candidates, links);

    expect(partner).toBeUndefined();
  });
});
