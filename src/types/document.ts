/** Document types, mirroring `src-tauri/src/commands/document.rs`. */

/** An open document's metadata (PRD FR-003). */
export interface OpenDocument {
  path: string;
  filename: string;
  file_type: string;
  file_size: number;
  segment_count: number;
  page_count: number;
  warnings: string[];
}

/** One preview segment.
 *
 * `content` is the segment's text as the document holds it. Before a redaction
 * that is the source text, so the user can see what *would* be removed; after
 * one it is the output, whose text already has the tags in place of the values.
 *
 * It is held in memory for the life of the session and is never written to
 * `localStorage`, `sessionStorage` or IndexedDB (PRD section 10.5).
 */
export interface PreviewSegment {
  segment_id: string;
  segment_type: string;
  /** 1-based position of this segment, so the UI can group by page. */
  page: number;
  content: string;
}

export interface DocumentPreview {
  filename: string;
  segments: PreviewSegment[];
}

/** Extensions the application accepts (PRD section 5.1, TRD section 22). */
export const SUPPORTED_EXTENSIONS = [
  "pdf",
  "txt",
  "csv",
  "tsv",
  "json",
  "md",
  "markdown",
  "docx",
  "xlsx",
  "xlsm",
  "pptx",
  "html",
  "htm",
  "tif",
  "tiff",
  "jpg",
  "jpeg",
  "png",
  "bmp",
  "gif",
] as const;

/** The `name` filter for the native file picker. */
export const FILE_FILTER_NAME = "Documents";

/** Extensions without the leading dot, as the dialog plugin expects. */
export const FILE_FILTER_EXTENSIONS: string[] = [...SUPPORTED_EXTENSIONS];

/** Human-readable file size. */
export function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}
