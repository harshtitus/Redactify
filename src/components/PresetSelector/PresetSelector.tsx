/**
 * Preset selector (PRD section 9.4, FR-011..FR-015; UI spec section 9).
 *
 * Lists the built-in presets with their rule counts. Built-in presets are marked
 * as protected, which is what the backend enforces. Saved (custom) presets also
 * carry delete, rename and export controls (PRD FR-015), and - when the parent
 * asks for it - an import button that opens the file picker.
 */

import { useState } from "react";

import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";

import {
  inspectPresetFile,
  trustPresetFile,
  type PresetFileInfo,
} from "../../services/presetTrustService";
import { openPresetsFolder } from "../../services/ruleService";
import { useApplicationStore } from "../../stores/applicationStore";
import { useRuleStore } from "../../stores/ruleStore";
import type { Preset } from "../../types/rules";

interface PresetSelectorProps {
  /** Restricts which presets are shown, for example to a single category. */
  filter?: (preset: Preset) => boolean;
  /** Shows the import control, for the Saved Presets tab. */
  allowImport?: boolean;
}

export function PresetSelector({
  filter,
  allowImport = false,
}: PresetSelectorProps = {}): JSX.Element {
  const presets = useRuleStore((state) => state.presets);
  const enabledPresets = useRuleStore((state) => state.enabledPresets);
  const togglePreset = useRuleStore((state) => state.togglePreset);
  const deletePreset = useRuleStore((state) => state.deletePreset);
  const renamePreset = useRuleStore((state) => state.renamePreset);
  const importPreset = useRuleStore((state) => state.importPreset);
  const exportPreset = useRuleStore((state) => state.exportPreset);
  const presetsFolder = useRuleStore((state) => state.presetsFolder);
  const loadPresets = useRuleStore((state) => state.loadPresets);
  const setError = useApplicationStore((state) => state.setError);
  const clearError = useApplicationStore((state) => state.clearError);

  /** The custom preset currently being renamed, if any. */
  const [renaming, setRenaming] = useState<string | null>(null);
  const [newName, setNewName] = useState("");
  /** A chosen file awaiting the user's trust decision (D-129). */
  const [pending, setPending] = useState<(PresetFileInfo & { path: string }) | null>(null);

  const shown = filter === undefined ? presets : presets.filter(filter);

  if (shown.length === 0 && !allowImport) {
    return <p className="empty-state">No presets in this category.</p>;
  }

  const startRename = (preset: Preset): void => {
    setRenaming(preset.name);
    setNewName(preset.name);
  };

  const confirmRename = async (): Promise<void> => {
    if (renaming === null) return;
    const from = renaming;
    setRenaming(null);
    if (newName.trim() === "" || newName === from) return;
    await renamePreset(from, newName.trim());
  };

  const exportOne = async (preset: Preset): Promise<void> => {
    const chosen = await saveDialog({
      title: "Export preset",
      defaultPath: `${preset.name}.json`,
      filters: [{ name: "Preset (JSON)", extensions: ["json"] }],
    });
    if (chosen === null || Array.isArray(chosen)) return;
    await exportPreset(preset.name, chosen);
  };

  const importOne = async (): Promise<void> => {
    const chosen = await openDialog({
      multiple: false,
      directory: false,
      title: "Import preset",
      filters: [{ name: "Preset (JSON)", extensions: ["json"] }],
    });
    if (chosen === null || Array.isArray(chosen)) return;
    // D-129: a pinned file imports straight away; any other file shows its
    // SHA-256 and waits for the user.
    const info = await inspectPresetFile(chosen);
    if (info.trusted) {
      setPending(null);
      await importPreset(chosen);
      return;
    }
    setPending({ ...info, path: chosen });
  };

  const confirmImport = async (trust: boolean): Promise<void> => {
    if (pending === null) return;
    const { path } = pending;
    setPending(null);
    if (trust) await trustPresetFile(path);
    await importPreset(path);
  };

  return (
    <div>
      {allowImport && (
        <button
          type="button"
          className="preset-import"
          aria-label="Import a preset from a JSON file"
          onClick={() => void importOne()}
        >
          Import…
        </button>
      )}
      {allowImport && (
        // DEF-17 (D-C A, D-115): rule packs are not signed yet.
        <p className="field__hint" role="note">
          Preset files are unsigned: Redactify cannot confirm who made one. Import only files you
          trust. Each rule is still checked before it is used. A file you mark as trusted is
          remembered by its exact contents (SHA-256); any change makes it untrusted again.
        </p>
      )}
      {pending !== null && (
        <div
          className="notice notice--warning"
          role="alertdialog"
          aria-label="Untrusted preset file"
        >
          <p>
            This file is not in your trusted list. SHA-256:{" "}
            <code data-testid="preset-sha256">{pending.sha256}</code>
          </p>
          <button type="button" onClick={() => void confirmImport(false)}>
            Import once
          </button>{" "}
          <button type="button" onClick={() => void confirmImport(true)}>
            Trust and import
          </button>{" "}
          <button type="button" onClick={() => setPending(null)}>
            Cancel
          </button>
        </div>
      )}
      {presetsFolder !== null && (
        // D-144: the user's own words for the built-in presets.
        <p className="field__hint" role="note">
          Add your own words to a built-in preset: put <code>pii.txt</code>,{" "}
          <code>financial.txt</code>, <code>credential.txt</code>, <code>legal.txt</code> or{" "}
          <code>project.txt</code> in <code>{presetsFolder}</code>, one word or phrase per line.{" "}
          <button
            type="button"
            aria-label="Open the folder of your words"
            onClick={() => {
              clearError();
              void openPresetsFolder().catch(setError);
            }}
          >
            Open folder
          </button>{" "}
          <button type="button" aria-label="Reload your words" onClick={() => void loadPresets()}>
            Reload
          </button>
        </p>
      )}
      {shown.some((preset) => preset.extra_words_problem != null) && (
        // D-146: why the saved words could not be updated from a `.txt` file.
        <div className="notice notice--warning" role="alert">
          {shown.map((preset) =>
            preset.extra_words_problem != null ? (
              <p key={preset.id}>{preset.extra_words_problem}</p>
            ) : null,
          )}
        </div>
      )}
      <ul className="rules__list" aria-label="Built-in presets">
        {shown.map((preset) => {
          const active = enabledPresets.includes(preset.id);
          const custom = !preset.protected;
          return (
            <li key={preset.id} className="rule">
              <input
                type="checkbox"
                className="switch"
                checked={active}
                onChange={() => void togglePreset(preset.id)}
                aria-label={`Enable the ${preset.name} preset`}
              />
              {renaming === preset.name ? (
                <span className="preset-rename">
                  <input
                    type="text"
                    value={newName}
                    aria-label={`New name for ${preset.name}`}
                    onChange={(event) => setNewName(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void confirmRename();
                    }}
                  />
                  <button
                    type="button"
                    aria-label="Save the new preset name"
                    onClick={() => void confirmRename()}
                  >
                    Save
                  </button>
                  <button
                    type="button"
                    aria-label="Cancel the rename"
                    onClick={() => setRenaming(null)}
                  >
                    Cancel
                  </button>
                </span>
              ) : (
                <span className="rule__pattern" title={preset.description}>
                  {preset.name}
                </span>
              )}
              {preset.protected && <span className="rule__badge">built-in</span>}
              {(preset.extra_words ?? 0) > 0 && (
                <span className="rule__badge">{preset.extra_words} of your words</span>
              )}
              <span className="rule__count" title="Rules in this preset">
                {preset.rules.length}
              </span>
              {custom && (
                <span className="preset-actions">
                  <button
                    type="button"
                    aria-label={`Export the ${preset.name} preset`}
                    onClick={() => void exportOne(preset)}
                  >
                    Export
                  </button>
                  <button
                    type="button"
                    aria-label={`Rename the ${preset.name} preset`}
                    onClick={() => startRename(preset)}
                  >
                    Rename
                  </button>
                  <button
                    type="button"
                    aria-label={`Delete the ${preset.name} preset`}
                    onClick={() => void deletePreset(preset.name)}
                  >
                    Delete
                  </button>
                </span>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
