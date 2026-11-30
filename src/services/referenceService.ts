/**
 * Reference lists (TRD 1.4 sections 10.1 and 59.6; DEF-3, D-115).
 *
 * The values stay in the backend, scoped to the open document. The frontend
 * only ever holds a list's name, label and count.
 */

import { open as openDialog } from "@tauri-apps/plugin-dialog";

import { call } from "./tauriClient";

export interface ReferenceListSummary {
  name: string;
  label: string;
  count: number;
}

/** Pick a `.txt` (one value per line) or `.csv` (first column) file. */
export async function pickReferenceFile(): Promise<string | null> {
  const selected = await openDialog({
    multiple: false,
    directory: false,
    title: "Import a reference list",
    filters: [{ name: "Reference list (TXT or CSV)", extensions: ["txt", "csv"] }],
  });
  if (selected === null) return null;
  return Array.isArray(selected) ? (selected[0] ?? null) : selected;
}

export function importReferenceList(path: string, label: string): Promise<ReferenceListSummary> {
  return call<ReferenceListSummary>("import_reference_list", { request: { path, label } });
}

export function clearReferenceList(name: string): Promise<ReferenceListSummary[]> {
  return call<ReferenceListSummary[]>("clear_reference_list", { name });
}

export function listReferenceLists(): Promise<ReferenceListSummary[]> {
  return call<ReferenceListSummary[]>("list_reference_lists");
}
