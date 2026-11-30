/** Candidate detection service (brief Task 4/5). */

import { call } from "./tauriClient";
import type { Candidate, CandidateOptions } from "../types/candidates";

/**
 * Ask the engine which values in the open document are worth hiding.
 *
 * The command takes no path: the backend reads the currently open document from
 * its own session, so the frontend cannot point a scan at a file the user never
 * opened. The result is a list of values and the evidence for them, held in
 * memory by the caller and never written anywhere.
 */
export function scanCandidates(options: CandidateOptions): Promise<Candidate[]> {
  return call<Candidate[]>("scan_candidates", { options });
}
