/** Rule service: validation, presets and custom presets (PRD FR-005..FR-015). */

import { call } from "./tauriClient";
import type { PresetCollection, RedactionRule, RuleValidation } from "../types/rules";

/**
 * Validate a rule before it is added.
 *
 * Validation runs in Rust because a regex must be compiled by the same engine
 * that will execute it, and because the frontend is not a security boundary
 * (PRD SEC-028, TRD section 13.3).
 */
export function validateRule(rule: RedactionRule): Promise<RuleValidation> {
  return call<RuleValidation>("validate_rule", { rule });
}

/** Add a rule to the active set and return the resulting rule ids. */
export function addRule(rule: RedactionRule): Promise<string[]> {
  return call<string[]>("add_rule", { rule });
}

/**
 * Replace the entire active rule set and return the resulting rule ids.
 *
 * The frontend owns the rule list, so it sends the desired state rather than
 * issuing add/remove pairs. That keeps the UI and the backend session from
 * drifting apart, which is what previously let the engine hold rules the user
 * had switched off.
 */
export function setRules(rules: RedactionRule[]): Promise<string[]> {
  return call<string[]>("set_rules", { rules });
}

/** The rules currently registered with the engine. */
export function listRules(): Promise<RedactionRule[]> {
  return call<RedactionRule[]>("list_rules");
}

/** Load the built-in presets. */
export function loadPresets(): Promise<PresetCollection> {
  return call<PresetCollection>("load_presets");
}

/** Show the folder of the user's words files in the system's file manager. */
export function openPresetsFolder(): Promise<void> {
  return call<void>("open_presets_folder");
}

/** Persist a user-defined preset. Built-in presets are refused by the backend. */
export function saveCustomPreset(name: string, rules: RedactionRule[]): Promise<void> {
  return call<void>("save_custom_preset", { name, rules });
}

/** List the user's custom preset names. */
export function listCustomPresets(): Promise<string[]> {
  return call<string[]>("list_custom_presets");
}

/** Delete a custom preset (PRD FR-015). Built-in presets are refused by the backend. */
export function deleteCustomPreset(name: string): Promise<void> {
  return call<void>("delete_custom_preset", { name });
}

/** Rename a custom preset (PRD FR-015). Built-in presets are refused by the backend. */
export function renameCustomPreset(oldName: string, newName: string): Promise<void> {
  return call<void>("rename_custom_preset", { oldName, newName });
}

/** Import a custom preset from a JSON file the user picked (PRD FR-015). */
export function importCustomPreset(path: string): Promise<string> {
  return call<string>("import_custom_preset", { path });
}

/** Export a custom preset to a JSON file the user chose (PRD FR-015). */
export function exportCustomPreset(name: string, path: string): Promise<void> {
  return call<void>("export_custom_preset", { name, path });
}

/**
 * Suggest a coarse semantic label for a pattern, or null when unsure.
 *
 * `context` is the document text the frontend already holds; it helps the
 * backend pick a label but may be empty. The result is only a starting value
 * for the label field and never discloses the pattern: the backend withholds
 * any suggestion that would, returning null instead.
 */
export function suggestLabel(pattern: string, context: string): Promise<string | null> {
  return call<string | null>("suggest_label", { pattern, context });
}
