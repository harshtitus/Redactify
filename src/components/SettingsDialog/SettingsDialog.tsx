/**
 * Application settings (UI spec section 7, PRD section 10.2).
 *
 * Everything here is a persisted preference: a value that changed only in
 * memory would look applied and then revert on the next launch. The six
 * per-format options in particular reach the engine with every job, so an
 * unpersisted change would silently stop applying.
 *
 * No password or key is collected here, and the `Settings` type has no field
 * that could hold one (PRD section 10.5).
 */

import { useState } from "react";

import * as documentService from "../../services/documentService";
import { useSettingsStore } from "../../stores/settingsStore";
import { FEATURES, isFeatureToggleable } from "../../types/features";
import type { Settings } from "../../types/recovery";
import type { BooleanFormatOption } from "../../types/redaction";
import type { RedactionMode } from "../../types/common";
import { useModalBehaviour } from "../dialogs/useModalBehaviour";

interface SettingsDialogProps {
  onClose: () => void;
}

/** The per-format options, with the copy shown beside each. */
const FORMAT_FIELDS: ReadonlyArray<{
  key: BooleanFormatOption;
  label: string;
  hint: string;
}> = [
  {
    key: "markdown_code",
    label: "Markdown: search code blocks",
    hint: "A fenced or inline code block is usually a deliberate sample, so it is skipped by default.",
  },
  {
    key: "markdown_urls",
    label: "Markdown: search links and URLs",
    hint: "A URL can carry a token or an identifier in its query string.",
  },
  {
    key: "markdown_front_matter",
    label: "Markdown: search front matter",
    hint: "A leading YAML block often holds author and contact details.",
  },
  {
    key: "json_keys",
    label: "JSON: search property names",
    hint: "Off by default, because a key names a field rather than holding a value.",
  },
  {
    key: "html_sanitize_scripts",
    label: "HTML: remove script and style bodies",
    hint: "Removes the element as well as scanning it, so the output cannot run it.",
  },
  {
    key: "html_sanitize_comments",
    label: "HTML: remove comments",
    hint: "A comment can carry a value that is invisible in the rendered page.",
  },
  {
    key: "pdf_ocr_all_pages",
    label: "PDF: run OCR on every page",
    hint: "Reads text inside logos, stamps and pictures on ordinary pages too. Slower on long documents.",
  },
];

/** Theme options for the selector. */
const THEME_OPTIONS: ReadonlyArray<{
  value: "light" | "dark" | "system";
  label: string;
  hint: string;
}> = [
  {
    value: "light",
    label: "Light",
    hint: "Always use the light colour scheme.",
  },
  {
    value: "dark",
    label: "Dark",
    hint: "Always use the dark colour scheme.",
  },
  {
    value: "system",
    label: "Use system setting",
    hint: "Follow the operating system preference.",
  },
];

export function SettingsDialog({ onClose }: SettingsDialogProps): JSX.Element {
  const modal = useModalBehaviour(onClose);
  const settings = useSettingsStore((state) => state.settings);
  const replacementTag = useSettingsStore((state) => state.replacementTag);
  const setReplacementTag = useSettingsStore((state) => state.setReplacementTag);
  const mode = useSettingsStore((state) => state.mode);
  const setMode = useSettingsStore((state) => state.setMode);
  const outputDirectory = useSettingsStore((state) => state.outputDirectory);
  const setOutputDirectory = useSettingsStore((state) => state.setOutputDirectory);
  const ocrEnabled = useSettingsStore((state) => state.ocrEnabled);
  const setOcrEnabled = useSettingsStore((state) => state.setOcrEnabled);
  const caseSensitiveDefault = useSettingsStore((state) => state.caseSensitiveDefault);
  const setCaseSensitiveDefault = useSettingsStore((state) => state.setCaseSensitiveDefault);
  const showMatchEvidence = useSettingsStore((state) => state.showMatchEvidence);
  const setShowMatchEvidence = useSettingsStore((state) => state.setShowMatchEvidence);
  const formatOptions = useSettingsStore((state) => state.formatOptions);
  const setFormatOption = useSettingsStore((state) => state.setFormatOption);
  const theme = useSettingsStore((state) => state.theme);
  const setTheme = useSettingsStore((state) => state.setTheme);

  // Residual-risk warnings (TRD 1.4 section 59.7): the toggle and the W1
  // threshold persist through the settings service like every other value.
  const residualEnabled = settings.residual_warnings_enabled ?? true;
  const residualThreshold = settings.residual_name_threshold ?? 2;
  const saveSettings = (patch: Partial<Settings>): void => {
    void useSettingsStore.getState().save({ ...useSettingsStore.getState().settings, ...patch });
  };

  const [tagDraft, setTagDraft] = useState(replacementTag);

  const tagIsUsable = tagDraft.trim() !== "";

  const commitTag = (): void => {
    if (tagIsUsable) setReplacementTag(tagDraft);
    else setTagDraft(replacementTag);
  };

  const browse = async (): Promise<void> => {
    const chosen = await documentService.pickOutputDirectory();
    if (chosen !== null) setOutputDirectory(chosen);
  };

  return (
    <div className="dialog-backdrop" role="presentation" onClick={onClose}>
      <div
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-title"
        ref={modal.ref}
        tabIndex={-1}
        onKeyDown={modal.onKeyDown}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="dialog__header" id="settings-title">
          Settings
        </div>

        <div className="dialog__body">
          <div className="field">
            <label htmlFor="settings-tag">Default replacement tag</label>
            <input
              id="settings-tag"
              type="text"
              value={tagDraft}
              autoComplete="off"
              spellCheck={false}
              aria-invalid={!tagIsUsable}
              onChange={(event) => setTagDraft(event.target.value)}
              onBlur={commitTag}
            />
            <span className="field__hint">
              {tagIsUsable
                ? "Written in place of each value when the fixed mode is used."
                : "A tag must not be empty; the previous value is kept."}
            </span>
          </div>

          <fieldset className="settings__modes">
            <legend>Theme</legend>
            {THEME_OPTIONS.map((option) => (
              <label
                key={option.value}
                className="settings__mode"
                htmlFor={`settings-theme-${option.value}`}
              >
                <input
                  id={`settings-theme-${option.value}`}
                  type="radio"
                  name="settings-theme"
                  checked={theme === option.value}
                  onChange={() => setTheme(option.value)}
                />
                <span>
                  <span className="settings__mode-label">{option.label}</span>
                  <span className="settings__mode-hint">{option.hint}</span>
                </span>
              </label>
            ))}
          </fieldset>

          <fieldset className="settings__modes">
            <legend>Redaction mode</legend>
            {(
              [
                {
                  value: "irreversible" as RedactionMode,
                  label: "Irreversible sanitisation",
                  hint: "Permanently removes the values. No recovery file is created.",
                },
                {
                  value: "reversible" as RedactionMode,
                  label: "Reversible with encrypted recovery",
                  hint: "Writes an encrypted container holding what is needed to restore the original. Labelled tags enable AI rehydration; fixed/blank tags: exact restore only.",
                },
              ] as const
            ).map((option) => (
              <label
                key={option.value}
                className="settings__mode"
                htmlFor={`settings-mode-${option.value}`}
              >
                <input
                  id={`settings-mode-${option.value}`}
                  type="radio"
                  name="settings-mode"
                  checked={mode === option.value}
                  onChange={() => setMode(option.value)}
                />
                <span>
                  <span className="settings__mode-label">{option.label}</span>
                  <span className="settings__mode-hint">{option.hint}</span>
                </span>
              </label>
            ))}
          </fieldset>

          <div className="field">
            <label htmlFor="settings-output">Default output folder</label>
            <div className="output-row">
              <input
                id="settings-output"
                className="field-input"
                type="text"
                readOnly
                value={outputDirectory ?? "Chosen with the save dialog"}
              />
              <button type="button" onClick={() => void browse()}>
                Browse
              </button>
            </div>
            <span className="field__hint">
              A suggested location only. Each job still asks for a destination, and the source file
              is never modified.
            </span>
          </div>

          <label className="settings__mode" htmlFor="settings-case">
            <input
              id="settings-case"
              type="checkbox"
              className="switch"
              checked={caseSensitiveDefault}
              onChange={(event) => setCaseSensitiveDefault(event.target.checked)}
            />
            <span>
              <span className="settings__mode-label">New rules are case-sensitive</span>
              <span className="settings__mode-hint">
                The starting value of the case-sensitive box in the rule editor.
              </span>
            </span>
          </label>

          <label className="settings__mode" htmlFor="settings-evidence">
            <input
              id="settings-evidence"
              type="checkbox"
              className="switch"
              checked={showMatchEvidence}
              onChange={(event) => setShowMatchEvidence(event.target.checked)}
            />
            <span>
              <span className="settings__mode-label">Show match evidence</span>
              <span className="settings__mode-hint">
                Adds an Evidence button to each match: the rule, any validator result and a short
                masked excerpt. Values are never shown.
              </span>
            </span>
          </label>

          <label className="settings__mode" htmlFor="settings-ocr">
            <input
              id="settings-ocr"
              type="checkbox"
              className="switch"
              checked={ocrEnabled}
              onChange={(event) => setOcrEnabled(event.target.checked)}
            />
            <span>
              <span className="settings__mode-label">Scan text inside images (OCR)</span>
              <span className="settings__mode-hint">
                No OCR engine is bundled with this build, so image text is reported as not inspected
                rather than as clean.
              </span>
            </span>
          </label>

          <label className="settings__mode" htmlFor="settings-residual">
            <input
              id="settings-residual"
              type="checkbox"
              className="switch"
              checked={residualEnabled}
              onChange={(event) =>
                saveSettings({ residual_warnings_enabled: event.target.checked })
              }
            />
            <span>
              <span className="settings__mode-label">Report residual-risk warnings</span>
              <span className="settings__mode-hint">
                Flags names the rules missed, dates next to redactions and low-confidence OCR text.
                Redactify reduces disclosure risk but cannot guarantee anonymity.
              </span>
            </span>
          </label>

          <div className="field">
            <label htmlFor="settings-residual-threshold">Name repetitions before a warning</label>
            <input
              id="settings-residual-threshold"
              type="number"
              min={1}
              max={100}
              value={residualThreshold}
              onChange={(event) => {
                const parsed = Number.parseInt(event.target.value, 10);
                if (!Number.isNaN(parsed) && parsed >= 1) {
                  saveSettings({ residual_name_threshold: Math.min(parsed, 100) });
                }
              }}
            />
            <span className="field__hint">
              A name-like value left unredacted must appear at least this many times before it is
              flagged.
            </span>
          </div>

          <fieldset className="settings__modes">
            <legend>What a search covers, by format</legend>
            {FORMAT_FIELDS.map((field) => (
              <label key={field.key} className="settings__mode" htmlFor={`settings-${field.key}`}>
                <input
                  id={`settings-${field.key}`}
                  type="checkbox"
                  className="switch"
                  checked={formatOptions[field.key]}
                  onChange={(event) => setFormatOption(field.key, event.target.checked)}
                />
                <span>
                  <span className="settings__mode-label">{field.label}</span>
                  <span className="settings__mode-hint">{field.hint}</span>
                </span>
              </label>
            ))}
          </fieldset>

          {/* Rendered from `FEATURES`: adding a feature is one entry in that list.
              A planned feature is shown disabled and says so, never as a switch
              that appears to work. */}
          <fieldset className="settings__modes" data-testid="optional-features">
            <legend>Optional features</legend>
            {FEATURES.map((feature) => {
              const toggleable = isFeatureToggleable(feature);
              const inputId = `settings-feature-${feature.id}`;
              const value =
                toggleable && feature.setting !== undefined
                  ? (settings as unknown as Record<string, unknown>)[feature.setting] === true
                  : false;
              return (
                <label key={feature.id} className="settings__mode" htmlFor={inputId}>
                  <input
                    id={inputId}
                    type="checkbox"
                    className="switch"
                    checked={value}
                    disabled={!toggleable}
                    onChange={(event) => {
                      if (feature.setting === undefined) return;
                      saveSettings({
                        [feature.setting]: event.target.checked,
                      } as Partial<Settings>);
                    }}
                  />
                  <span>
                    <span className="settings__mode-label">
                      {feature.label}
                      {feature.status === "planned" && (
                        <>
                          {" "}
                          <span className="badge badge--planned">Planned</span>
                        </>
                      )}
                    </span>
                    <span className="settings__mode-hint">{feature.description}</span>
                    <span className="settings__mode-hint">
                      {feature.status === "planned"
                        ? `Not available in this version. Recorded in ${feature.reference}.`
                        : `Recorded in ${feature.reference}.`}
                    </span>
                  </span>
                </label>
              );
            })}
          </fieldset>

          {settings.schema_version !== 1 && (
            <p className="notice notice--warning" role="status">
              This settings file has an unrecognised schema version. Changes may not be honoured.
            </p>
          )}

          <p className="field__hint">
            Settings are stored on this device only. They never contain a password, a key or any
            document value.
          </p>

          <div className="dialog__footer">
            <button type="button" className="primary" onClick={onClose}>
              Close
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
