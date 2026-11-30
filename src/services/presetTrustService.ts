/**
 * Preset trust pins (TRD 1.4 section 59.6; DEF-17 option A, D-129).
 *
 * A pin is the SHA-256 of one preset file the user chose to trust. It says
 * only "this exact file"; it does not say who made it.
 */

import { call } from "./tauriClient";

export interface PresetFileInfo {
  sha256: string;
  trusted: boolean;
}

export function inspectPresetFile(path: string): Promise<PresetFileInfo> {
  return call<PresetFileInfo>("inspect_preset_file", { path });
}

export function trustPresetFile(path: string): Promise<PresetFileInfo> {
  return call<PresetFileInfo>("trust_preset_file", { path });
}

export function untrustPresetHash(sha256: string): Promise<void> {
  return call<void>("untrust_preset_hash", { sha256 });
}
