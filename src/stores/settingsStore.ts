/**
 * Settings state (TRD section 7, `SettingsState`).
 *
 * The password for a recovery operation is deliberately *not* here. It is held
 * by the dialog component for the duration of the request and then discarded,
 * so it never enters centralised state (PRD section 10.5, TRD section 13.3).
 */

import { create } from "zustand";

import * as settingsService from "../services/settingsService";
import { useApplicationStore } from "./applicationStore";
import { DEFAULT_SETTINGS, type Settings } from "../types/recovery";
import {
  DEFAULT_FORMAT_OPTIONS,
  type BooleanFormatOption,
  type FormatOptions,
  DEFAULT_LABEL_PREFIX,
  DEFAULT_REPLACEMENT_MODE,
  isValidLabelPrefix,
  replacementModeFromName,
  replacementModeName,
  type ReplacementMode,
} from "../types/redaction";
import type { RedactionMode } from "../types/common";

type Theme = "light" | "dark" | "system";

interface SettingsStore {
  settings: Settings;
  /** The replacement tag currently selected in the toolbar (PRD section 9.3). */
  replacementTag: string;
  mode: RedactionMode;
  /**
   * Whether a new rule is case-sensitive before the user says otherwise
   * (TRD section 7, `SettingsState.caseSensitiveDefault`).
   */
  caseSensitiveDefault: boolean;
  /** Show match evidence on request (TRD 17.1, DEF-4, D-115). */
  showMatchEvidence: boolean;
  /**
   * Where a redacted document is written by default. `null` means the save
   * dialog decides, which is the safe default: nothing is written without the
   * user naming a destination (TRD section 7, `outputDirectory`).
   */
  outputDirectory: string | null;
  /** Whether text inside images is scanned (TRD section 7, `ocrEnabled`). */
  ocrEnabled: boolean;
  /**
   * What a search covers for each format (TRD sections 25 and 26).
   *
   * Held here rather than in the rule store because these describe the
   * document, not the rules: they say which parts of a file are in scope.
   */
  formatOptions: FormatOptions;
  /**
   * How each match is replaced (TRD section 35.1).
   *
   * Held here rather than in the rule store because it is one decision for a
   * whole run, not a property of any single rule.
   */
  replacementMode: ReplacementMode;
  /**
   * Whether the user chose a replacement mode, as opposed to it being the
   * factory default.
   *
   * Only an explicit choice is sent with a job: with no mode the backend
   * applies the format-aware default, so a PDF keeps its layout-preserving
   * blank (TRD section 51c). Sending the factory default would override that.
   */
  replacementModeExplicit: boolean;
  /** What a labelled tag starts with (TRD section 35.2). Persisted. */
  labelPrefix: string;
  /** The current theme (TRD section 46). */
  theme: Theme;

  load: () => Promise<void>;
  setReplacementTag: (tag: string) => void;
  setMode: (mode: RedactionMode) => void;
  setReplacementMode: (mode: ReplacementMode) => void;
  setCaseSensitiveDefault: (value: boolean) => void;
  setShowMatchEvidence: (value: boolean) => void;
  setOutputDirectory: (directory: string | null) => void;
  setOcrEnabled: (enabled: boolean) => void;
  setFormatOption: (key: BooleanFormatOption, value: boolean) => void;
  setLabelPrefix: (prefix: string) => void;
  setTheme: (theme: Theme) => void;
  save: (settings: Settings) => Promise<void>;
}

/**
 * Resolve a theme preference to the theme actually drawn: "system" follows the
 * OS dark-mode preference, anything else is taken as-is.
 *
 * The single source of truth for this rule: applyTheme and the Header quick
 * toggle both go through it, so they can never disagree.
 */
export function effectiveTheme(theme: Theme): "light" | "dark" {
  if (theme === "system") {
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  return theme;
}

/**
 * Apply the theme to the document element.
 */
function applyTheme(theme: Theme): void {
  document.documentElement.setAttribute("data-theme", effectiveTheme(theme));
}

/**
 * Set up a listener for system theme changes.
 * When the user's OS theme preference changes and the app is set to "system",
 * the effective theme should update automatically (TRD section 6.2.5).
 */
function setupSystemThemeListener(): void {
  const mediaQuery = window.matchMedia("(prefers-color-scheme: dark)");
  const handleChange = (): void => {
    const state = useSettingsStore.getState();
    if (state.theme === "system") {
      applyTheme("system");
    }
  };
  // Modern API
  if (mediaQuery.addEventListener) {
    mediaQuery.addEventListener("change", handleChange);
  } else if (mediaQuery.addListener) {
    // Legacy API (deprecated but still needed for older browsers)
    mediaQuery.addListener(handleChange);
  }
}

export const useSettingsStore = create<SettingsStore>((set, get) => ({
  settings: DEFAULT_SETTINGS,
  replacementTag: DEFAULT_SETTINGS.default_redaction_tag,
  mode: DEFAULT_SETTINGS.default_mode,
  caseSensitiveDefault: false,
  showMatchEvidence: false,
  outputDirectory: null,
  ocrEnabled: false,
  formatOptions: DEFAULT_FORMAT_OPTIONS,
  replacementMode: DEFAULT_REPLACEMENT_MODE,
  replacementModeExplicit: false,
  labelPrefix: DEFAULT_LABEL_PREFIX,
  theme: "system",

  load: async () => {
    try {
      const loaded = await settingsService.getApplicationSettings();
      // The stored preference is the single OCR switch (TRD section 46), and it
      // is both what the dialog shows and what every job sends.
      const ocrEnabled = loaded.settings.ocr_enabled;
      const storedFormatOptions = loaded.settings.format_options ?? DEFAULT_FORMAT_OPTIONS;
      // Only the three known values are accepted: a settings file written by
      // another version (or by hand) must fall back to `system` rather than
      // apply an unknown `data-theme` the stylesheets do not define.
      const storedTheme = loaded.settings.theme;
      const theme: Theme =
        storedTheme === "light" || storedTheme === "dark" || storedTheme === "system"
          ? storedTheme
          : "system";
      set({
        settings: loaded.settings,
        replacementTag: loaded.settings.default_redaction_tag,
        mode: loaded.settings.default_mode,
        ocrEnabled,
        outputDirectory: loaded.settings.default_output_directory ?? null,
        // A missing name means `fixed`, so a settings file written by an
        // earlier version keeps its behaviour (TRD section 46).
        replacementMode: replacementModeFromName(
          loaded.settings.default_replacement_mode ?? "fixed",
          loaded.settings.default_redaction_tag,
          loaded.settings.label_prefix ?? DEFAULT_LABEL_PREFIX,
        ),
        // A persisted mode that is not the factory default is an override, so
        // it is sent; the factory default is not, so a PDF keeps its blank.
        replacementModeExplicit: (loaded.settings.default_replacement_mode ?? "fixed") !== "fixed",
        // A missing value keeps the previous behaviour rather than flipping a
        // user's choice: the settings file predates both fields.
        caseSensitiveDefault: loaded.settings.case_sensitive_default ?? false,
        showMatchEvidence: loaded.settings.show_match_evidence ?? false,
        formatOptions: storedFormatOptions,
        labelPrefix: loaded.settings.label_prefix ?? DEFAULT_LABEL_PREFIX,
        theme,
      });
      applyTheme(theme);
      setupSystemThemeListener();
    } catch {
      // Defaults are usable, and the header already reports an unreachable
      // backend, so a failed settings load is not a second error.
      set({ settings: DEFAULT_SETTINGS });
      applyTheme("system");
      setupSystemThemeListener();
    }
  },

  setReplacementTag: (replacementTag) => set({ replacementTag }),

  setReplacementMode: (replacementMode) => {
    set({ replacementMode, replacementModeExplicit: true });
    // Persisted as a bare mode name, because the settings file has nowhere to
    // put a per-job tag or a fill character (TRD section 46).
    void get().save({
      ...get().settings,
      default_replacement_mode: replacementModeName(replacementMode),
    });
  },

  setMode: (mode) => {
    set({ mode });
    // Persist the choice so it survives a restart (PRD section 10.2).
    void get().save({ ...get().settings, default_mode: mode });
  },

  setShowMatchEvidence: (showMatchEvidence) => {
    set({ showMatchEvidence });
    void get().save({ ...get().settings, show_match_evidence: showMatchEvidence });
  },

  setCaseSensitiveDefault: (caseSensitiveDefault) => {
    set({ caseSensitiveDefault });
    // Persisted, or the editor's default resets on the next launch.
    void get().save({ ...get().settings, case_sensitive_default: caseSensitiveDefault });
  },

  setOutputDirectory: (outputDirectory) => {
    set({ outputDirectory });
    void get().save({ ...get().settings, default_output_directory: outputDirectory });
  },

  setOcrEnabled: (ocrEnabled) => {
    // One switch, stored once (TRD section 46). It used to be written into the
    // per-format options as well, and the two could disagree: the dialog showed
    // OCR on while the job sent `format_options.ocr_enabled: false`, so the
    // pictures were never read.
    set({ ocrEnabled });
    void get().save({ ...get().settings, ocr_enabled: ocrEnabled });
  },

  setLabelPrefix: (labelPrefix) => {
    const mode = get().replacementMode;
    set({
      labelPrefix,
      // The prefix lives inside the mode, so a labelled job carries the prefix
      // the user typed rather than always the backend's default.
      replacementMode: mode.kind === "labelled" ? { kind: "labelled", prefix: labelPrefix } : mode,
    });
    // Only a valid prefix is persisted; the backend would reject any other.
    if (isValidLabelPrefix(labelPrefix)) {
      void get().save({ ...get().settings, label_prefix: labelPrefix });
    }
  },

  setFormatOption: (key, value) => {
    const formatOptions = { ...get().formatOptions, [key]: value };
    set({ formatOptions });
    // These travel with every job, so an unpersisted change would silently
    // revert and the user would never know why a setting stopped applying.
    void get().save({ ...get().settings, format_options: formatOptions });
  },

  setTheme: (theme) => {
    set({ theme });
    applyTheme(theme);
    void get().save({ ...get().settings, theme });
  },

  save: async (settings) => {
    const app = useApplicationStore.getState();
    try {
      await settingsService.updateApplicationSettings(settings);
      set({ settings });
    } catch (error) {
      app.setError(error as Error);
    }
  },
}));
