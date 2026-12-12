/**
 * The file type a save destination carries.
 *
 * The native save dialog does not append a type, and its filter always offers
 * "All files", so a user can name the output `myreport` and get a file nothing
 * can identify. Nothing downstream objects: `apply_redactions` picks its writer
 * from the *input* format, and `save_redacted_document` is a byte copy, so the
 * destination's own name is the only signal of what the file is.
 *
 * The check therefore lives here, in front of every save destination, so the
 * four call sites cannot drift apart:
 *
 * - a name with no type is refused before anything is written;
 * - a name whose type does not match the document is allowed only once the user
 *   has been told, because the bytes keep their real format either way.
 */

/** Why a chosen destination cannot be used as it stands. */
export type SavePathProblem =
  | { kind: "ok"; fileType: string }
  | { kind: "missing-type"; message: string }
  | { kind: "type-mismatch"; found: string; expected: string; message: string };

/** The file name part of a path, without its directories. */
function fileNameOf(path: string): string {
  return (path.split(/[\\/]/).pop() ?? "").trim();
}

/**
 * The lowercased file type a path carries, or `""` when it has none.
 *
 * A dot only counts when it separates a type from a name. A dot in a directory
 * (`C:\a.b\report`), a leading dot (`.gitignore`) and a trailing dot
 * (`report.`) all mean the name carries no type.
 */
export function fileTypeOf(path: string): string {
  const name = fileNameOf(path);
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

/**
 * `name` in the same folder as `documentPath`, so a save dialog opens there
 * rather than in whatever folder the system last used. Returns `name` alone
 * when the document path names no folder.
 */
export function besideDocument(documentPath: string, name: string): string {
  const end = Math.max(documentPath.lastIndexOf("/"), documentPath.lastIndexOf("\\"));
  return documentPath.slice(0, end + 1) + name;
}

/** Format names the backend reports that are not themselves file extensions,
 * or that cover several. The first entry is the fallback. */
const FAMILIES: Record<string, readonly string[]> = {
  image: ["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff"],
  markdown: ["md", "markdown"],
  csv: ["csv", "tsv"],
  html: ["html", "htm"],
  xlsx: ["xlsx", "xlsm"],
};

/**
 * The extension to suggest and expect when saving `documentPath`, whose format
 * the backend reports as `fileType`: the document's own extension when it names
 * that format, else the format's usual one.
 */
export function outputExtension(fileType: string, documentPath: string): string {
  const family = FAMILIES[fileType];
  if (family === undefined) return fileType;
  const own = fileTypeOf(documentPath);
  return family.includes(own) ? own : family[0]!;
}

/** A human-readable name for a file type, for use in a message. */
export function describeFileType(fileType: string): string {
  switch (fileType.toLowerCase()) {
    case "pdf":
      return "PDF document";
    case "docx":
      return "Word document";
    case "xlsx":
    case "xlsm":
      return "Excel workbook";
    case "pptx":
      return "PowerPoint presentation";
    case "rcpt":
    case "redactify":
      return "Redactify recovery file";
    case "txt":
      return "text file";
    case "csv":
      return "CSV file";
    case "tsv":
      return "TSV file";
    case "json":
      return "JSON file";
    case "md":
    case "markdown":
      return "Markdown file";
    case "html":
    case "htm":
      return "HTML file";
    case "png":
    case "jpg":
    case "jpeg":
    case "gif":
    case "bmp":
    case "tif":
    case "tiff":
      return "image";
    default:
      return `a .${fileType} file`;
  }
}

/**
 * Whether a chosen destination may be used, and what to tell the user if not.
 *
 * `expected` is the type the document itself is written in, with or without the
 * leading dot. An empty `expected` means the type is not known, and any type is
 * then accepted: refusing would block a legitimate save over a value the caller
 * could not determine.
 */
export function savePathProblem(chosen: string, expected: string): SavePathProblem {
  const want = expected.trim().replace(/^\./, "").toLowerCase();
  const found = fileTypeOf(chosen);

  if (found === "") {
    const example = want === "" ? "report.txt" : `report.${want}`;
    return {
      kind: "missing-type",
      message:
        `The file name "${fileNameOf(chosen)}" has no file type, so nothing ` +
        `would be able to open the saved file. Add one, for example "${example}".`,
    };
  }

  if (want !== "" && found !== want) {
    return {
      kind: "type-mismatch",
      found,
      expected: want,
      message:
        `"${fileNameOf(chosen)}" has the file type ".${found}", but this ` +
        `document is a ${describeFileType(want)}. The saved file will still ` +
        `contain ${describeFileType(want)} data.`,
    };
  }

  return { kind: "ok", fileType: found };
}
