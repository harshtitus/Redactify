/**
 * Rule editor (PRD section 9.4, FR-005).
 *
 * The text input, the case-sensitive checkbox, the Add button and the quick-add
 * preset buttons. A rule is validated in Rust before it is added, so an invalid
 * pattern never reaches the active set.
 */

import { useEffect, useRef, useState, type FormEvent } from "react";

import { useRuleStore } from "../../stores/ruleStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useDocumentStore } from "../../stores/documentStore";
import { suggestLabel } from "../../services/ruleService";
import {
  createRuleDraft,
  isValidLabel,
  labelDisclosesPattern,
  MAX_LABEL_LEN,
  QUICK_PRESETS,
} from "../../types/rules";

export function RuleEditor(): JSX.Element {
  const [pattern, setPattern] = useState("");
  // Seeded from the persisted preference rather than a hard-coded `false`, so
  // the setting in the settings dialog has an effect instead of being stored
  // and ignored.
  const caseSensitiveDefault = useSettingsStore((state) => state.caseSensitiveDefault);
  const [caseSensitive, setCaseSensitive] = useState(caseSensitiveDefault);
  const [label, setLabel] = useState("");
  // Whether the user has ever typed in the label field for the current rule.
  // Once set, a suggestion must never overwrite what they wrote, so auto-fill
  // is off until the rule is added and the form resets.
  const labelDirtyRef = useRef(false);
  const labelRef = useRef(label);
  const patternRef = useRef(pattern);

  const addRule = useRuleStore((state) => state.addRule);
  const togglePreset = useRuleStore((state) => state.togglePreset);
  const enabledPresets = useRuleStore((state) => state.enabledPresets);

  const labelIsValid = isValidLabel(label);
  const trimmedPattern = pattern.trim();
  // A label is written into the document, so one that reproduces the pattern
  // would print the value it is meant to hide.
  const labelLeaks = labelDisclosesPattern(label, trimmedPattern);
  const canSubmit = trimmedPattern !== "" && labelIsValid && !labelLeaks;

  // Keep the refs the suggestion callback reads in step with the latest state,
  // so a debounced call never overwrites what the user has since typed.
  useEffect(() => {
    labelRef.current = label;
    patternRef.current = pattern;
  }, [label, pattern]);

  // Auto-fill the label with a semantic suggestion while it is still empty and
  // the user has not typed one. The suggestion is only a starting value the
  // user can override; it is never applied over typed text or an existing
  // label. Debounced so pattern typing does not fire a request per keystroke.
  useEffect(() => {
    if (trimmedPattern === "") return;

    const timer = window.setTimeout(() => {
      if (labelRef.current !== "" || labelDirtyRef.current) return;
      // The document text, when a preview is loaded, helps the backend pick a
      // label; without one an empty context still gets a best-effort answer.
      const context = (useDocumentStore.getState().preview?.segments ?? [])
        .map((segment) => segment.content)
        .join("\n");
      suggestLabel(trimmedPattern, context)
        .then((suggestion) => {
          if (!suggestion) return;
          if (labelRef.current !== "" || labelDirtyRef.current) return;
          if (patternRef.current.trim() !== trimmedPattern) return;
          setLabel(suggestion);
        })
        .catch(() => {
          // A failed suggestion is nothing the user needs to hear about: the
          // field just stays empty and the engine keeps its fallback.
        });
    }, 300);
    return () => window.clearTimeout(timer);
  }, [trimmedPattern]);

  const submit = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    if (!canSubmit) return;
    const trimmedLabel = label.trim();
    await addRule(
      createRuleDraft(trimmedPattern, caseSensitive, trimmedLabel === "" ? null : trimmedLabel),
    );
    setPattern("");
    setLabel("");
    labelDirtyRef.current = false;
  };

  return (
    <form className="rules__add" onSubmit={(event) => void submit(event)}>
      <div className="rules__add-row">
        <label htmlFor="rule-pattern" className="visually-hidden">
          Word, phrase or regular expression to obscure
        </label>
        <input
          id="rule-pattern"
          type="text"
          value={pattern}
          placeholder="Word, phrase or regular expression"
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setPattern(event.target.value)}
        />
        <button type="submit" className="primary" disabled={!canSubmit}>
          Add
        </button>
      </div>

      <div className="rules__add-row">
        <label htmlFor="rule-case">
          <input
            id="rule-case"
            type="checkbox"
            className="switch"
            checked={caseSensitive}
            onChange={(event) => setCaseSensitive(event.target.checked)}
          />
          Case-sensitive
        </label>
      </div>

      <div className="rules__add-row">
        <label htmlFor="rule-label" className="rules__label-heading">
          Label (optional)
        </label>
        <input
          id="rule-label"
          type="text"
          value={label}
          placeholder="e.g. SSN"
          autoComplete="off"
          spellCheck={false}
          maxLength={MAX_LABEL_LEN}
          aria-invalid={!labelIsValid || labelLeaks}
          aria-describedby="rule-label-hint"
          onChange={(event) => {
            // Any edit here is the user's own label: auto-fill must never
            // overwrite it, even after they clear the field again.
            labelDirtyRef.current = true;
            setLabel(event.target.value);
          }}
        />
        {/*
          A label is written inside `[RDT-<label>-0001]`, so a `]` would
          end the tag early. The backend rejects the same characters; catching
          it here means the user is told before the rule is sent.

          The second check is not about syntax: a label that reproduces the
          pattern prints the secret in the document, which looks exactly like
          the redaction having failed.
        */}
        <span id="rule-label-hint" className="rules__hint">
          {labelLeaks
            ? "This label would print the value you are hiding. Use a word for the kind of value instead, such as SSN or ACCOUNT."
            : labelIsValid
              ? "Names what was removed, e.g. [RDT-SSN-0001]. Left empty, labelled mode uses ENTITY (D-100). Letters, digits and hyphens only."
              : "Use letters, digits and hyphens only, up to 32 characters."}
        </span>
      </div>

      <div className="rules__quick">
        <span className="rules__quick-label" id="quick-presets-label">
          Quick Add Presets:
        </span>
        {QUICK_PRESETS.map((preset) => {
          const active = enabledPresets.includes(preset.id);
          return (
            <button
              key={preset.id}
              type="button"
              aria-pressed={active}
              aria-describedby="quick-presets-label"
              onClick={() => void togglePreset(preset.id)}
            >
              {preset.label}
            </button>
          );
        })}
      </div>
    </form>
  );
}
