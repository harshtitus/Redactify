/**
 * The redaction request the export and the print preview both send, so the
 * preview shows what the export would write (D-150).
 */

import { DEFAULT_LABEL_PREFIX, type RedactionRequest } from "../types/redaction";
import { useSettingsStore } from "../stores/settingsStore";

export function buildRedactionRequest(
  sourcePath: string,
  outputPath: string,
  password: string | null,
): RedactionRequest {
  const settings = useSettingsStore.getState();
  const reversible = settings.mode !== "irreversible";
  const request: RedactionRequest = {
    document_id: sourcePath,
    mode: settings.mode,
    replacement_tag: settings.replacementTag,
    output_path: outputPath,
    // Sent only for a reversible job. An irreversible run writes no
    // container, so it has no use for the value and must not receive one.
    password: reversible ? password : null,
    format_options: settings.formatOptions,
    ocr_enabled: settings.ocrEnabled,
    // Residual-risk warnings travel with the job (TRD 1.4 section 59.7);
    // the settings decide whether they run and how sensitive W1 is.
    residual_warnings_enabled: settings.settings.residual_warnings_enabled ?? true,
    residual_name_threshold: settings.settings.residual_name_threshold ?? 2,
  };
  // Sent only when the user chose a mode. With no mode the backend applies
  // the format-aware default, so a PDF keeps its layout-preserving blank
  // (TRD section 51c).
  if (settings.replacementModeExplicit) {
    request.replacement_mode = settings.replacementMode;
  }
  // The placeholder format travels with the job; the backend validates it
  // and never trusts the interface to decide what a valid identifier is.
  // The prefix is the one the labelled mode carries -- the user's
  // `default_label_prefix` (TRD 1.4 sections 40.2 and 56) -- so the tag
  // the panel shows and the tag the document gets cannot disagree.
  if (reversible && settings.replacementMode.kind === "labelled") {
    request.placeholder_config = {
      prefix: settings.replacementMode.prefix ?? DEFAULT_LABEL_PREFIX,
      separator: "-",
      sequence_width: 4,
      categories: {},
    };
  }
  return request;
}
