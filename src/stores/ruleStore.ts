/**
 * Rule state (TRD section 7, `RuleState`).
 *
 * Holds the configured rules, the available presets and the matches found by
 * the last scan. The rules live here rather than in the backend session because
 * the editor needs to render them before they are committed.
 */

import { create } from "zustand";

import * as ruleService from "../services/ruleService";
import { useApplicationStore } from "./applicationStore";
import type { MatchResult } from "../types/redaction";
import type { Preset, PresetRule, RedactionRule } from "../types/rules";

interface RuleStore {
  activeRules: RedactionRule[];
  presets: Preset[];
  /** Where the user keeps their own words for the built-in presets (D-144). */
  presetsFolder: string | null;
  enabledPresets: string[];
  matches: MatchResult[];
  warnings: string[];

  loadPresets: () => Promise<void>;
  addRule: (rule: RedactionRule) => Promise<void>;
  removeRule: (id: string) => Promise<void>;
  toggleRule: (id: string) => Promise<void>;
  /** Make one rule match whole words only (the P4 warning's quick fix). */
  setWholeWord: (id: string) => Promise<void>;
  clearRules: () => Promise<void>;
  togglePreset: (id: string) => Promise<void>;
  deletePreset: (name: string) => Promise<boolean>;
  renamePreset: (oldName: string, newName: string) => Promise<boolean>;
  importPreset: (path: string) => Promise<string | null>;
  exportPreset: (name: string, path: string) => Promise<boolean>;
  setMatches: (matches: MatchResult[], warnings: string[]) => void;
  clearMatches: () => void;
}

/**
 * Give a rule a stable, unique id.
 *
 * The backend rejects a duplicate id, and the overlap tie-break is defined in
 * terms of the id, so ids must be unique per rule and stable across edits.
 */
function assignId(rule: RedactionRule, existing: RedactionRule[]): string {
  const base = rule.id !== "" ? rule.id : `rule-${rule.pattern.slice(0, 24)}`;
  let candidate = base;
  let suffix = 2;
  while (existing.some((other) => other.id === candidate)) {
    candidate = `${base}-${suffix}`;
    suffix += 1;
  }
  return candidate;
}

/**
 * The rules the engine should actually apply.
 *
 * Only enabled rules are sent. The engine has no notion of a disabled rule, so
 * filtering here is what makes the toggle meaningful.
 */
function enabledOnly(rules: RedactionRule[]): RedactionRule[] {
  return rules.filter((rule) => rule.enabled);
}

/**
 * Expand a preset rule into a full redaction rule.
 *
 * `load_presets` returns only the fields needed to describe a preset rule
 * (`id`, `name`, `pattern`, `category`, and for a saved preset its match type,
 * case and whole-word settings). The backend needs a complete rule, so the
 * remaining fields are filled in here.
 *
 * Preset rules are matched by the engine, not by the user, so `whole_word` is
 * false: the patterns carry their own boundaries, and adding implicit word
 * boundaries would change what a preset matches.
 */
function expandPresetRule(rule: PresetRule): RedactionRule {
  return {
    id: rule.id,
    name: rule.name,
    pattern: rule.pattern,
    // A user's own-words rule says `regex`; every other preset rule is `preset`.
    match_type: rule.match_type ?? "preset",
    // Built-in patterns are written case-sensitively (`presets::rules_for`);
    // ignoring case, "Project X" also matches "project steady". A user's own
    // words (`regex`) ignore case.
    case_sensitive: rule.case_sensitive ?? rule.match_type === undefined,
    // A saved preset keeps its own settings (audit 2026-12-22, fault 4).
    whole_word: rule.whole_word ?? false,
    enabled: true,
    replacement: null,
    category: rule.category,
    priority: 0,
    confidence: null,
    // The label is what makes `labelled` mode useful for a preset: without it
    // every preset match would collapse to a bare `[RDT]`.
    label: rule.label ?? null,
  };
}

/**
 * After a reload, swap the own-words rules of every enabled preset for the new
 * ones, so an edited file takes effect without toggling the preset (D-144).
 */
async function refreshOwnWords(
  get: () => RuleStore,
  set: (partial: Partial<RuleStore>) => void,
  presets: Preset[],
): Promise<void> {
  const enabled = get().enabledPresets;
  if (enabled.length === 0) return;
  const isWords = (id: string): boolean =>
    enabled.some((preset) => id.startsWith(`preset:${preset}:extra-words-`));
  const fresh = presets
    .filter((preset) => enabled.includes(preset.id))
    .flatMap((preset) => preset.rules.filter((rule) => isWords(rule.id)))
    .map(expandPresetRule);
  const next = [...get().activeRules.filter((rule) => !isWords(rule.id)), ...fresh];
  await ruleService.setRules(enabledOnly(next));
  set({ activeRules: next });
}

export const useRuleStore = create<RuleStore>((set, get) => ({
  activeRules: [],
  presets: [],
  presetsFolder: null,
  enabledPresets: [],
  matches: [],
  warnings: [],

  loadPresets: async () => {
    try {
      const collection = await ruleService.loadPresets();
      set({ presets: collection.presets, presetsFolder: collection.presets_folder ?? null });
      await refreshOwnWords(get, set, collection.presets);
    } catch {
      // The preset list is optional: a user can still add custom rules.
      set({ presets: [], presetsFolder: null });
    }
  },

  addRule: async (rule) => {
    const app = useApplicationStore.getState();
    const existing = get().activeRules;
    const candidate: RedactionRule = { ...rule, id: assignId(rule, existing) };

    try {
      // Validate before adding. A rule the engine cannot compile must never
      // reach the active set, or every later scan fails.
      const validation = await ruleService.validateRule(candidate);
      if (!validation.valid) {
        app.setError({ code: "INVALID_RULE", message: validation.error ?? "Invalid rule" });
        return;
      }
      const next = [...existing, candidate];
      await ruleService.setRules(enabledOnly(next));
      set({ activeRules: next });
      app.clearError();
    } catch (error) {
      app.setError(error as Error);
    }
  },

  removeRule: async (id) => {
    const app = useApplicationStore.getState();
    const next = get().activeRules.filter((rule) => rule.id !== id);

    try {
      await ruleService.setRules(enabledOnly(next));
      set({ activeRules: next });
      app.clearError();
    } catch (error) {
      app.setError(error as Error);
    }
  },

  /**
   * Enable or disable a rule.
   *
   * The engine only ever sees the registered set, so the backend must be told
   * about the change. Sending the whole set means a rule the user switches off
   * cannot keep being applied, which would be a silent redaction they did not
   * ask for.
   */
  toggleRule: async (id) => {
    const app = useApplicationStore.getState();
    const next = get().activeRules.map((rule) =>
      rule.id === id ? { ...rule, enabled: !rule.enabled } : rule,
    );

    try {
      await ruleService.setRules(enabledOnly(next));
      set({ activeRules: next });
      app.clearError();
    } catch (error) {
      app.setError(error as Error);
    }
  },

  setWholeWord: async (id) => {
    const app = useApplicationStore.getState();
    const next = get().activeRules.map((rule) =>
      rule.id === id ? { ...rule, whole_word: true } : rule,
    );

    try {
      await ruleService.setRules(enabledOnly(next));
      set({ activeRules: next });
      app.clearError();
    } catch (error) {
      app.setError(error as Error);
    }
  },

  clearRules: async () => {
    const app = useApplicationStore.getState();

    try {
      await ruleService.setRules([]);
      set({ activeRules: [], enabledPresets: [], matches: [], warnings: [] });
      app.clearError();
    } catch (error) {
      app.setError(error as Error);
    }
  },

  /**
   * Enable or disable a whole preset.
   *
   * A preset is a source of rules, not a rule itself, so selecting one
   * materialises its rules and registers them. Without this the UI would report
   * a preset as active while the engine held no rules at all, and the
   * conversion would fail with INVALID_RULE.
   */
  togglePreset: async (id) => {
    const app = useApplicationStore.getState();
    const preset = get().presets.find((candidate) => candidate.id === id);
    if (!preset) return;

    const enabled = get().enabledPresets;
    const isActive = enabled.includes(id);
    const memberIds = new Set(preset.rules.map((rule) => rule.id));

    let next: RedactionRule[];
    if (isActive) {
      // Drop the preset's rules but keep any rule the user added by hand that
      // happens to share an id (there should be none, but this must not delete
      // unrelated rules).
      next = get().activeRules.filter((rule) => !memberIds.has(rule.id));
    } else {
      const additions = preset.rules
        .filter((rule) => !get().activeRules.some((existing) => existing.id === rule.id))
        .map(expandPresetRule);
      next = [...get().activeRules, ...additions];
    }

    try {
      await ruleService.setRules(enabledOnly(next));
      set({
        activeRules: next,
        enabledPresets: isActive ? enabled.filter((name) => name !== id) : [...enabled, id],
      });
      app.clearError();
    } catch (error) {
      app.setError(error as Error);
    }
  },

  /**
   * Delete a saved preset (PRD FR-015).
   *
   * Returns whether the delete happened, so the caller can stay quiet when the
   * backend refused it (the error surface already shows the reason).
   */
  deletePreset: async (name) => {
    const app = useApplicationStore.getState();
    try {
      await ruleService.deleteCustomPreset(name);
      await get().loadPresets();
      // The preset's rules may still be in the active set; a deleted preset
      // must not keep redacting.
      const preset = { id: `custom:${name}` };
      const enabled = get().enabledPresets.filter((id) => id !== preset.id);
      const memberIds = new Set(
        get()
          .presets.find((candidate) => candidate.id === preset.id)
          ?.rules.map((rule) => rule.id) ?? [],
      );
      const next = get().activeRules.filter((rule) => !memberIds.has(rule.id));
      set({ enabledPresets: enabled, activeRules: next });
      app.clearError();
      return true;
    } catch (error) {
      app.setError(error as Error);
      return false;
    }
  },

  /** Rename a saved preset (PRD FR-015). */
  renamePreset: async (oldName, newName) => {
    const app = useApplicationStore.getState();
    try {
      await ruleService.renameCustomPreset(oldName, newName);
      await get().loadPresets();
      app.clearError();
      return true;
    } catch (error) {
      app.setError(error as Error);
      return false;
    }
  },

  /** Import a saved preset from a JSON file (PRD FR-015). Returns its name. */
  importPreset: async (path) => {
    const app = useApplicationStore.getState();
    try {
      const name = await ruleService.importCustomPreset(path);
      await get().loadPresets();
      app.clearError();
      return name;
    } catch (error) {
      app.setError(error as Error);
      return null;
    }
  },

  /** Export a saved preset to a JSON file (PRD FR-015). */
  exportPreset: async (name, path) => {
    const app = useApplicationStore.getState();
    try {
      await ruleService.exportCustomPreset(name, path);
      app.clearError();
      return true;
    } catch (error) {
      app.setError(error as Error);
      return false;
    }
  },

  setMatches: (matches, warnings) => set({ matches, warnings }),

  clearMatches: () => set({ matches: [], warnings: [] }),
}));
