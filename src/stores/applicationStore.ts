/**
 * Application-level state (TRD section 7, `ApplicationState`).
 *
 * Holds the status shown in the header, the active job and the last error. The
 * status is driven by what the backend actually did, never assumed: the header
 * must not claim readiness while the engine is unreachable (PRD section 9.2).
 */

import { create } from "zustand";

import { bridgeAvailable, IpcError } from "../services/tauriClient";
import type { AppError, ApplicationStatus } from "../types/common";

interface ApplicationStore {
  status: ApplicationStatus;
  currentJobId: string | null;
  error: AppError | null;

  setStatus: (status: ApplicationStatus) => void;
  setJob: (jobId: string | null) => void;
  setError: (error: AppError | Error | null) => void;
  clearError: () => void;
  /** Probe the bridge and set the initial status honestly. */
  initialise: () => void;
}

function toAppError(error: AppError | Error): AppError {
  if (error instanceof IpcError) return error.toAppError();
  // A caller that already speaks the wire shape keeps its code: a frontend
  // guard such as MISSING_FILE_TYPE names a condition the user can act on, and
  // flattening it to UI_ERROR threw that away.
  if (!(error instanceof Error)) return error;
  return { code: "UI_ERROR", message: error.message };
}

export const useApplicationStore = create<ApplicationStore>((set) => ({
  status: "idle",
  currentJobId: null,
  error: null,

  setStatus: (status) => set({ status }),
  setJob: (currentJobId) => set({ currentJobId }),
  setError: (error) =>
    set({
      error: error === null ? null : toAppError(error),
      status: error === null ? "ready" : "error",
    }),
  clearError: () => set({ error: null }),

  initialise: () =>
    set({
      // `unavailable` is a real state, not an error: the app is running but the
      // backend cannot be reached, which is what happens in a browser.
      status: bridgeAvailable() ? "ready" : "unavailable",
    }),
}));
