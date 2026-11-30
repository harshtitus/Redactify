/**
 * Job progress from the backend (TRD 1.4 sections 21 and 23; DEF-8, D-123).
 *
 * The backend emits `job-progress` with a job's id, operation, state and two
 * counts (segments done, segments total). No document content travels here.
 */

import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

import { bridgeAvailable } from "./tauriClient";

export type JobState = "running" | "completed" | "failed" | "cancelled";

export interface JobStatus {
  job_id: string;
  operation: "scan" | "redact" | "verify" | "restore";
  state: JobState;
  done: number;
  total: number;
}

/** Subscribe to progress events; returns the unsubscribe function. */
export async function onJobProgress(handler: (status: JobStatus) => void): Promise<() => void> {
  if (!bridgeAvailable()) return () => undefined;
  // Progress is optional: if the event bus cannot be reached, the bar stays
  // indeterminate instead of failing the job.
  try {
    return await listen<JobStatus>("job-progress", (event) => handler(event.payload));
  } catch {
    return () => undefined;
  }
}

/** The latest progress of `jobId`, or null while none has arrived. */
export function useJobProgress(jobId: string | null): JobStatus | null {
  const [status, setStatus] = useState<JobStatus | null>(null);
  useEffect(() => {
    setStatus(null);
    if (jobId === null) return undefined;
    let stop: (() => void) | null = null;
    let live = true;
    void onJobProgress((next) => {
      if (live && next.job_id === jobId) setStatus(next);
    }).then((unsubscribe) => {
      if (live) stop = unsubscribe;
      else unsubscribe();
    });
    return () => {
      live = false;
      stop?.();
    };
  }, [jobId]);
  return status;
}

/** Whole percent done, or null when the total is not known yet. */
export function percentDone(status: JobStatus | null): number | null {
  if (status === null || status.total <= 0) return null;
  return Math.min(100, Math.floor((status.done * 100) / status.total));
}
