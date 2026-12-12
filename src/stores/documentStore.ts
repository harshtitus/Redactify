/**
 * Document state (TRD section 7, `DocumentState`).
 *
 * `sourcePath` is the only document path the frontend holds. It is the value
 * the backend validated, and every later command passes it back rather than
 * constructing a new path.
 */

import { create } from "zustand";

import * as documentService from "../services/documentService";
import { useApplicationStore } from "./applicationStore";
import type { DocumentPreview } from "../types/document";

interface DocumentStore {
  sourcePath: string | null;
  fileName: string | null;
  fileType: string | null;
  pageCount: number;
  fileSize: number;
  warnings: string[];
  preview: DocumentPreview | null;
  /**
   * Whether the preview shows the open source document, whose detected values
   * the backend masks (DEV-28, D-87). The source preview is re-fetched when
   * the rules or the candidates change, so a new detection is hidden at once.
   */
  previewIsSource: boolean;
  /** Where the last redacted output was written, if any. */
  outputPath: string | null;

  open: (path: string) => Promise<void>;
  pick: () => Promise<void>;
  clear: () => Promise<void>;
  setOutputPath: (path: string | null) => void;
  /**
   * Load a preview.
   *
   * `null` previews the open document; a path previews that file, which is how
   * the redacted output replaces the source in the preview once a run has
   * completed.
   */
  loadPreview: (path: string | null) => Promise<void>;
}

/** The "no document open" state, used initially and by clear(). */
function emptyDocument() {
  return {
    sourcePath: null,
    fileName: null,
    fileType: null,
    pageCount: 0,
    fileSize: 0,
    warnings: [],
    preview: null,
    previewIsSource: false,
    outputPath: null,
  } satisfies Partial<DocumentStore>;
}

export const useDocumentStore = create<DocumentStore>((set, get) => ({
  ...emptyDocument(),

  open: async (path) => {
    const app = useApplicationStore.getState();
    try {
      const document = await documentService.openDocument(path);
      set({
        sourcePath: document.path,
        fileName: document.filename,
        fileType: document.file_type,
        pageCount: document.page_count,
        fileSize: document.file_size,
        warnings: document.warnings,
        outputPath: null,
      });
      app.setStatus("ready");
      app.clearError();
    } catch (error) {
      app.setError(error as Error);
      throw error;
    }
  },

  pick: async () => {
    const path = await documentService.pickDocument();
    if (path === null) return;
    await get().open(path);
  },

  clear: async () => {
    const app = useApplicationStore.getState();
    try {
      await documentService.closeDocument();
    } catch {
      // Closing is best-effort: the local state is cleared regardless, so the
      // user is never stuck with a document they asked to dismiss.
    }
    set(emptyDocument());
    app.setStatus("ready");
    app.clearError();
  },

  setOutputPath: (outputPath) => set({ outputPath }),

  loadPreview: async (path) => {
    try {
      set({
        preview: await documentService.getDocumentPreview(path),
        previewIsSource: path === null,
      });
    } catch {
      // A preview is a convenience; failing to fetch one is not an error the
      // user needs to see, and an empty preview is the honest result.
      set({ preview: null, previewIsSource: false });
    }
  },
}));
