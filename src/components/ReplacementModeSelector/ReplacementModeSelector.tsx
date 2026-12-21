/**
 * Replacement mode selector (TRD section 51.1).
 *
 * The settings panel offers the three modes the TRD names. The choice persists
 * as `default_replacement_mode`, so it survives a restart.
 */

import { useSettingsStore } from "../../stores/settingsStore";
import {
  DEFAULT_LABEL_PREFIX,
  exampleLabelledTag,
  isValidLabelPrefix,
  replacementModeFromName,
  type ReplacementModeName,
} from "../../types/redaction";

/** The three modes, in the order the TRD lists them. */
const MODES: ReadonlyArray<{
  name: ReplacementModeName;
  label: string;
  hint: string;
}> = [
  {
    name: "fixed",
    label: "Replace with a fixed tag",
    hint: "Every match becomes the same tag, [RDT] by default. Reveals nothing about what was removed.",
  },
  {
    name: "labelled",
    label: "Replace with a label naming the kind of value",
    hint: "A match becomes [RDT-SSN-0001]: the kind of value, numbered so repeats of one value share a number. Your own rules without a label use ENTITY. Reveals the kind of value but not the value.",
  },
  {
    name: "blank",
    label: "Blank out, preserving length",
    hint: "Each matched character becomes a space, so the layout is unchanged. Shows how long the removed text was, which can help someone guess it.",
  },
];

export function ReplacementModeSelector(): JSX.Element {
  const replacementMode = useSettingsStore((state) => state.replacementMode);
  const replacementTag = useSettingsStore((state) => state.replacementTag);
  const setReplacementMode = useSettingsStore((state) => state.setReplacementMode);
  const labelPrefix = useSettingsStore((state) => state.labelPrefix);
  const setLabelPrefix = useSettingsStore((state) => state.setLabelPrefix);
  const prefixIsValid = isValidLabelPrefix(labelPrefix);

  return (
    <fieldset className="settings__modes">
      <legend>Replacement mode</legend>

      {MODES.map((mode) => (
        <label key={mode.name} htmlFor={`mode-${mode.name}`} className="settings__mode">
          <input
            id={`mode-${mode.name}`}
            type="radio"
            name="replacement-mode"
            checked={replacementMode.kind === mode.name}
            onChange={() =>
              setReplacementMode(replacementModeFromName(mode.name, replacementTag, labelPrefix))
            }
          />
          <span className="settings__mode-label">{mode.label}</span>
          <span className="settings__mode-hint">{mode.hint}</span>
        </label>
      ))}

      {/*
        Shown next to the choice it describes, so a user can see what a labelled
        tag will look like before running a job rather than after.
      */}
      {replacementMode.kind === "labelled" && (
        <label htmlFor="label-prefix" className="settings__prefix">
          Tag prefix
          <input
            id="label-prefix"
            type="text"
            value={labelPrefix}
            maxLength={32}
            aria-invalid={!prefixIsValid}
            aria-describedby="label-prefix-hint"
            onChange={(event) => setLabelPrefix(event.target.value)}
          />
          <span id="label-prefix-hint" className="settings__mode-hint">
            {prefixIsValid
              ? "Letters, digits and hyphens. Leave empty to write just the label and number."
              : "Use only letters, digits and hyphens (at most 32)."}
          </span>
        </label>
      )}

      <p className="settings__mode-example">
        A labelled tag looks like{" "}
        <code>
          {exampleLabelledTag(prefixIsValid ? labelPrefix : DEFAULT_LABEL_PREFIX, "SSN", "0001")}
        </code>
        .
      </p>
    </fieldset>
  );
}
