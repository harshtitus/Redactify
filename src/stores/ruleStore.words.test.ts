/**
 * Requirement: D-144 (UW-6): a preset's own-words rules keep their `match_type`,
 * the folder is remembered, and reloading swaps the words of an enabled preset.
 * Technique: state_transition_testing
 * Oracle: Independent - the rules handed to the backend
 * Synthetic data: synthetic words only
 */

import { useRuleStore } from "./ruleStore";
import * as ruleService from "../services/ruleService";

// ruleService is mocked for every test in src/tests/setup.ts.

const builtIn = {
  id: "preset:pii:email",
  name: "Email",
  pattern: "\\S+@\\S+",
  category: "pii",
  label: "EMAIL",
};
const words = (n: number, pattern: string) => ({
  id: `preset:pii:extra-words-${n}`,
  name: "Your own words",
  pattern,
  category: "pii",
  label: "PII-TERM",
  match_type: "regex",
});
const collection = (extra: unknown[], count: number) => ({
  schema_version: 1,
  presets_folder: "C:/synthetic/presets",
  presets: [
    {
      id: "pii",
      name: "PII",
      description: "",
      protected: true,
      extra_words: count,
      extra_words_problem: null,
      rules: [builtIn, ...extra],
    },
  ],
});

describe("own words in a preset (D-144)", () => {
  beforeEach(() => {
    vi.mocked(ruleService.setRules).mockClear();
    useRuleStore.setState({
      activeRules: [],
      presets: [],
      enabledPresets: [],
      presetsFolder: null,
    } as never);
  });

  test("the folder is kept and a words rule is sent with its own match_type", async () => {
    vi.mocked(ruleService.loadPresets).mockResolvedValue(
      collection([words(1, "(?:\\bzebrafox\\b)")], 1) as never,
    );
    await useRuleStore.getState().loadPresets();
    expect(useRuleStore.getState().presetsFolder).toBe("C:/synthetic/presets");

    await useRuleStore.getState().togglePreset("pii");
    const sent = vi.mocked(ruleService.setRules).mock.calls[0]![0];
    expect(sent.find((rule) => rule.id === "preset:pii:email")?.match_type).toBe("preset");
    // Built-in patterns are case-sensitive, as `presets::rules_for` has them.
    expect(sent.find((rule) => rule.id === "preset:pii:email")?.case_sensitive).toBe(true);
    const own = sent.find((rule) => rule.id === "preset:pii:extra-words-1");
    expect(own?.match_type).toBe("regex");
    expect(own?.case_sensitive).toBe(false);
  });

  test("a saved preset's rule keeps its match type, case and whole-word settings", async () => {
    // Audit 2026-12-22, fault 4: a literal "C++" came back as a case-sensitive
    // preset pattern.
    vi.mocked(ruleService.loadPresets).mockResolvedValue({
      schema_version: 1,
      presets_folder: null,
      presets: [
        {
          id: "custom:Mine",
          name: "Mine",
          description: "",
          protected: false,
          rules: [
            {
              id: "r1",
              name: "C++",
              pattern: "C++",
              category: "custom",
              label: "",
              match_type: "literal",
              case_sensitive: false,
              whole_word: true,
            },
          ],
        },
      ],
    } as never);
    await useRuleStore.getState().loadPresets();
    await useRuleStore.getState().togglePreset("custom:Mine");
    const sent = vi.mocked(ruleService.setRules).mock.calls[0]![0];
    expect(sent[0]).toMatchObject({
      match_type: "literal",
      case_sensitive: false,
      whole_word: true,
    });
  });

  test("reloading swaps the words of an enabled preset and drops stale ones", async () => {
    vi.mocked(ruleService.loadPresets).mockResolvedValue(
      collection([words(1, "(?:\\bold\\b)"), words(2, "(?:\\bolder\\b)")], 2) as never,
    );
    await useRuleStore.getState().loadPresets();
    await useRuleStore.getState().togglePreset("pii");
    vi.mocked(ruleService.setRules).mockClear();

    vi.mocked(ruleService.loadPresets).mockResolvedValue(
      collection([words(1, "(?:\\bnew\\b)")], 1) as never,
    );
    await useRuleStore.getState().loadPresets();

    const ids = useRuleStore.getState().activeRules.map((rule) => rule.id);
    expect(ids).toContain("preset:pii:extra-words-1");
    expect(ids).not.toContain("preset:pii:extra-words-2");
    expect(
      useRuleStore.getState().activeRules.find((rule) => rule.id === "preset:pii:extra-words-1")
        ?.pattern,
    ).toContain("new");
    expect(ruleService.setRules).toHaveBeenCalledTimes(1);
  });

  test("reloading with nothing enabled sends no rules", async () => {
    vi.mocked(ruleService.loadPresets).mockResolvedValue(collection([], 0) as never);
    await useRuleStore.getState().loadPresets();
    expect(ruleService.setRules).not.toHaveBeenCalled();
  });
});
