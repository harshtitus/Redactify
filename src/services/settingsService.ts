/** Settings service (PRD section 10.2, TRD section 46). */

import { call } from "./tauriClient";
import type { ApplicationSettings, Settings } from "../types/recovery";

/** Read the current settings and the configuration directory. */
export function getApplicationSettings(): Promise<ApplicationSettings> {
  return call<ApplicationSettings>("get_application_settings");
}

/** Persist settings. The backend rejects a value that would weaken a control. */
export function updateApplicationSettings(settings: Settings): Promise<void> {
  return call<void>("update_application_settings", { settings });
}
