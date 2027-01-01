/** Document service: opening, closing and analysing documents (PRD FR-001..FR-004). */

import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";

import { savePathProblem } from "./savePath";
import { call } from "./tauriClient";
import {
  FILE_FILTER_EXTENSIONS,
  FILE_FILTER_NAME,
  type DocumentPreview,
  type OpenDocument,
  type PreviewSegment,
} from "../types/document";
import type { RedactionRequest } from "../types/redaction";
import type { PagePreview } from "./regionService";

/**
 * Show the native file picker and return the chosen path, or `null` if the user
 * cancelled.
 *
 * The picker runs in Rust through the dialog plugin. The frontend never reads
 * the filesystem itself, and the path it receives is validated again in Rust
 * before anything is opened (PRD SEC-029).
 */
export async function pickDocument(): Promise<string | null> {
  // D-179: every path must lie in a folder the user chose, and none is
  // accepted until one is. Rust shows the folder picker itself, so the
  // interface cannot name a folder of its own.
  const folder = (await getWorkFolder()) ?? (await chooseWorkFolder());
  if (folder === null) return null;
  const selected = await openDialog({
    multiple: false,
    directory: false,
    defaultPath: folder,
    title: "Open a document to redact",
    filters: [
      { name: FILE_FILTER_NAME, extensions: FILE_FILTER_EXTENSIONS },
      { name: "All files", extensions: ["*"] },
    ],
  });

  if (selected === null) return null;
  return Array.isArray(selected) ? (selected[0] ?? null) : selected;
}

/** The folder the user chose this session (D-179), or `null`. */
export async function getWorkFolder(): Promise<string | null> {
  return call<string | null>("get_work_folder");
}

/**
 * Ask the user to choose the folder every file must lie in (D-179). Returns
 * the folder, or `null` if they cancelled, which keeps the previous choice.
 */
export async function chooseWorkFolder(): Promise<string | null> {
  return call<string | null>("choose_work_folder");
}

/**
 * What the user chose in the native save dialog, and whether it can be used.
 *
 * `missing-type` and `type-mismatch` both carry the path the user typed, so a
 * caller that decides to proceed anyway (a confirmed mismatch) does not have to
 * open the dialog again.
 */
export type SaveChoice =
  | { kind: "chosen"; path: string }
  | { kind: "cancelled" }
  | { kind: "missing-type"; path: string; message: string }
  | {
      kind: "type-mismatch";
      path: string;
      found: string;
      expected: string;
      message: string;
    };

/**
 * Show the native save dialog and check the file type the user typed.
 *
 * The dialog does not append a type, and it always offers "All files", so the
 * name that comes back is checked here — once, for every save destination in
 * the application, so the call sites cannot drift apart. `expected` is the type
 * the document itself is written in, without the leading dot; an empty value
 * means the type is not known and any type is accepted.
 *
 * A name with no type is `missing-type`: the caller must not write to it. A
 * name whose type does not match is `type-mismatch`: the bytes keep their real
 * format either way, so that is the caller's to confirm with the user.
 */
export async function chooseSaveLocation(
  defaultPath: string,
  expected: string,
): Promise<SaveChoice> {
  const selected = await saveDialog({
    title: "Save the redacted document",
    defaultPath,
    filters: [{ name: FILE_FILTER_NAME, extensions: expected === "" ? ["*"] : [expected, "*"] }],
  });

  if (selected === null) return { kind: "cancelled" };

  const problem = savePathProblem(selected, expected);
  if (problem.kind === "missing-type") {
    return { kind: "missing-type", path: selected, message: problem.message };
  }
  if (problem.kind === "type-mismatch") {
    return {
      kind: "type-mismatch",
      path: selected,
      found: problem.found,
      expected: problem.expected,
      message: problem.message,
    };
  }
  return { kind: "chosen", path: selected };
}

/**
 * Show the native folder picker and return the chosen directory, or `null`.
 *
 * Used by the output-location field so a user can name a default folder for
 * redacted output. The path is only ever passed back to Rust, which validates
 * it again before anything is written (PRD SEC-029).
 */
export async function pickOutputDirectory(): Promise<string | null> {
  const selected = await openDialog({
    multiple: false,
    directory: true,
    title: "Choose a folder for redacted output",
  });

  if (selected === null) return null;
  return Array.isArray(selected) ? (selected[0] ?? null) : selected;
}

/** Open a document and return its metadata. */
export function openDocument(path: string): Promise<OpenDocument> {
  return call<OpenDocument>("open_document", { path });
}

/** Release the current document. Recovery files are not deleted (PRD FR-002). */
export function closeDocument(): Promise<void> {
  return call<void>("close_document");
}

/** Re-read a document's metadata without opening a session. */
export function analyseDocument(path: string): Promise<OpenDocument> {
  return call<OpenDocument>("analyse_document", { path });
}

/**
 * Return the preview segments.
 *
 * `path` selects what is previewed: `null` is the document currently open, and
 * a path re-opens that file. The redacted output is previewed by passing its
 * path, which is what stops the original text being displayed once it has been
 * redacted away.
 */
export function getDocumentPreview(path: string | null = null): Promise<DocumentPreview> {
  return call<DocumentPreview>("get_document_preview", { path });
}

/**
 * The open Word document's bytes, base64 (D-150). Carries every value in the
 * file: asked for only while Original is shown, and kept nowhere else.
 */
export function readOriginalDocx(): Promise<string> {
  return call<string>("read_original_docx");
}

/** The finished document, as the export would write it (D-150). */
export interface RedactedPreview {
  /** Which build this is; pages are drawn only from this build. */
  generation: number;
  /** `pages`: draw with `renderRedactedPage`. */
  kind: "pages" | "docx" | "text";
  docx_base64: string | null;
  segments: PreviewSegment[];
}

/** Redact into a private folder and hold the result for viewing. */
export function buildRedactedPreview(request: RedactionRequest): Promise<RedactedPreview> {
  return call<RedactedPreview>("build_redacted_preview", { request });
}

/** One page of the held redacted result. */
export function renderRedactedPage(
  generation: number,
  page: number,
  maxWidthPx: number,
): Promise<PagePreview> {
  return call<PagePreview>("render_redacted_page", { generation, page, maxWidthPx });
}
