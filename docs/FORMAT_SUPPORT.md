# Redactify — Format Support

Detection is by **content signature**, never by extension alone (PRD §5.2). The registry in
`src-tauri/src/formats/mod.rs` inspects the file's leading bytes, then cross-checks the declared
extension before choosing an adapter.

## Supported formats

| Format | Extensions | Adapter | Signature | Notes |
|---|---|---|---|---|
| Plain text | `.txt` | `text::TextAdapter` | None required (text fallback) | Binary content in a `.txt` is rejected |
| CSV / TSV | `.csv`, `.tsv` | `csv_format::CsvAdapter` | None required | First row is data, not a header; unterminated quotes are rejected |
| JSON | `.json` | `json_format::JsonAdapter` | None required | Invalid JSON is rejected; property names are searched only when `json_keys` is enabled |
| Markdown | `.md`, `.markdown` | `markdown::MarkdownAdapter` | None required | Code, URLs and front matter are opt-in via `FormatOptions` |
| HTML | `.html`, `.htm` | `html::HtmlAdapter` | None required | Parsed with `html5ever` (a real parser, never regex); script/comment sanitisation is opt-in |
| PDF | `.pdf` | `pdf::PdfAdapter` | `%PDF-` | Text, scanned and mixed PDFs are distinguished; matched bytes are rewritten in place. Text is read through each font's own codes, literal or hex, simple or composite (D-168; see "PDF text" below). Drawn regions (D-143): text and image pixels under a box are removed and a black rectangle is drawn; then every page with a box is replaced by a 200 dpi picture of itself, so drawings and images under a box are gone from the file and the page's text can no longer be selected or searched (D-181). PDFium is required; without it the job fails. The visible area is the crop box (by reference or reversed too) clipped to the media box (F7, F44) |
| DOCX | `.docx` | `docx::DocxAdapter` | `PK\x03\x04` + `word/document.xml` | OOXML ZIP is validated by `[Content_Types].xml` before parsing |
| XLSX | `.xlsx` | `xlsx::XlsxAdapter` | `PK\x03\x04` + `xl/workbook.xml` | Same OOXML validation |
| PPTX | `.pptx` | `pptx::PptxAdapter` | `PK\x03\x04` + `ppt/presentation.xml` | Same OOXML validation |
| PNG | `.png` | `image::ImageAdapter` | `\x89PNG\r\n\x1a\n` | Pixel-level redaction; metadata removed under sanitisation. Drawn regions (D-143) paint the pixels inside each box black |
| JPEG | `.jpg`, `.jpeg` | `image::ImageAdapter` | `\xff\xd8\xff` | Same |
| TIFF | `.tif`, `.tiff` | `image::ImageAdapter` | `II*\x00` / `MM\x00*` | Same |
| BMP | `.bmp` | `image::ImageAdapter` | `BM` | Same |
| GIF | `.gif` | `image::ImageAdapter` | `GIF87a` / `GIF89a` | Same |
| Scanned PDF (OCR) | `.pdf` | `pdf::PdfAdapter` + OCR feature | `%PDF-` | Bundled `ocrs` engine, Cargo feature `ocr`, **on by default**; matched words are painted out of the page images (TRD 1.4 §29) |

Known faults in some formats are listed in [STATUS.md](STATUS.md), "Known faults".

## Manual region redaction (D-143)

Draw-a-box redaction is available for PDF and the standalone image formats only, in Irreversible Sanitisation only. A region on any other format, or in a reversible job, is refused before anything is written. Regions are fractions of the page (origin top left) and are held in memory for the open document. In a PDF, text whose glyph box meets a region and raster pixels inside it are removed and an opaque rectangle is drawn over the region. A vector drawing under a region is covered but its path data stays in the file; the verification report names each such page. A drawn region finds nothing the user did not draw. Status: specified by D-143; the TRD amendment is a draft (`docs/Reports/12122026_TRD_MANUAL_REGIONS_AMENDMENT.md`).

## PDF text (D-168)

A PDF string holds font codes, not characters. The adapter turns them into text through the font's
`/ToUnicode` map or its `/Encoding`, so text printed by browsers and word processors as hex
(`<002F…>`) is searched, replaced, restored and re-checked like any other. Ligatures are read as their letters,
and non-breaking spaces and hyphens as the plain ones.

Not read, and what the user sees:

| Case | Result |
|---|---|
| A composite font with no `/ToUnicode` map | The report names the pages; no rule was applied to those characters |
| A composite font whose codes are not two bytes wide | Codes are read as pairs, so its text is unreadable or wrong |
| A form XObject (a drawing the page places with `Do`) that cannot be read or draws itself | The report names the pages. Other forms are searched like page text (D-170) |
| Text inside an image on an ordinary text page (a logo, stamp or picture covering under half the page) | Not read unless **PDF: run OCR on every page** is on in Settings; a warning names the pages, and verification still passes (D-180) |
| Text in a tiling pattern | Not searched |
| `/ActualText`, `/Alt` and `/E` strings in marked content and property lists | Removed on save (D-182); not searched |

## Extension/content cross-check rules

The registry enforces these rules (all tested):

1. **Structured extension requires its own signature.** A `.pdf`, `.png`, `.jpg`, `.gif`, `.bmp`,
   `.tif`, `.docx`, `.xlsx`, `.xlsm` or `.pptx` extension whose content does not carry the
   corresponding signature is rejected with `INVALID_DOCUMENT`. Extensions are never trusted alone.
   A file that carries a *different* recognised signature (for example PDF bytes named `.docx`)
   is opened by its signature, with a warning (TRD 1.4 §61, D-97).
2. **A ZIP that is not OOXML is refused.** If `[Content_Types].xml` is missing, the archive is a
   lookalike and is rejected with `UNSUPPORTED_FILE_TYPE` — never parsed as text.
3. **Unknown extension + recognised signature = accepted.** A genuine PDF named `.dat` opens.
4. **Unknown extension + no signature = rejected** with `UNSUPPORTED_FILE_TYPE`.
5. **A structured extension that fails its parser is a `CorruptedDocument`.** There is no text
   fallback: claiming sanitisation after a parse failure would be a false success (spec §49).
6. **A 0-byte file is accepted as an empty TXT**, and rejected for binary extensions.

## Per-format options (`FormatOptions`)

These travel with the redaction job and change what a search covers:

| Field | Format | Meaning |
|---|---|---|
| `markdown_code` | Markdown | Search inside fenced and inline code |
| `markdown_urls` | Markdown | Search link and image targets, and bare URLs |
| `markdown_front_matter` | Markdown | Search a leading YAML front-matter block |
| `json_keys` | JSON | Search property names as well as string values |
| `html_sanitize_scripts` | HTML | Remove script and style elements as well as scanning them |
| `html_sanitize_comments` | HTML | Remove comments as well as scanning them |

Defaults are conservative: a format's structures are scanned, but content the user has
deliberately placed in a code block, a URL target or a front-matter block is left alone until the
corresponding option is enabled.

## Adapter contract

Every adapter implements the same trait (`formats::traits::DocumentAdapter`) so the engine never
needs to know which format it is working on:

```text
open() / segments() / location_for_offset()
replace_segment() / replace_segment_tagged() / restore_segment()
sanitize_metadata() / finalise_for_output() / save()
unsupported_content() / metadata_fields() / raw_container_bytes() / verification_warnings()
```

Detection is `formats::detect_format` / `select_adapter_with`; verification is a separate stage (TRD 1.4 §11).

Every adapter explicitly reports:

- supported structures (via `segments()`);
- unsupported content (via `unsupported_content()`);
- skipped content and verification limitations (in its warnings).

## OCR

OCR is a locally bundled engine behind the `ocr` feature flag. It is **on by default** (`default = ["ocr"]` in `Cargo.toml`) because with it off the application cannot inspect an image at all and every document holding one is reported as not fully sanitised. The engine is pure Rust (`ocrs` + `rten`, with the PP-OCRv6 tiny model finding the text, D-171), needs no system library or separate install, and never phones home. The pipeline is:

```text
Image decode → pre-processing (rotation/scale/contrast/noise) → OCR
→ text + bounding boxes → rule matching → pixel-level image redaction
```

**Status (TRD 1.4 §34, §35):** pre-processing (rotation/scale/contrast/noise) is not implemented (DEF-7); the image is only scaled down for the text detector (long side 1280 pixels). Pages tilted by about 5 degrees or more are read poorly. A transparent image is composited onto white before it is read, as a viewer shows it (F29). Confidence bands (High ≥ 0.90, Medium ≥ 0.75, Low < 0.75) are implemented: the vendored, patched `ocrs` reports per-word scores (D-41).

## Rehydration support (TRD 1.4 §37.5)

Exact restoration is supported for the text, Office and PDF formats. Standalone images cannot be restored, so a reversible job on one is refused (D-141); a reversible job that paints a scanned PDF page keeps the whole original in the encrypted recovery file and exact restore writes it back (D-142). Rehydration of a document returned from an external system is supported for **DOCX, TXT, Markdown, CSV (and TSV), JSON, HTML, PPTX, XLSX and PDF** only (D-E, widened by D-116, D-128 and D-138); every other format is refused with `REHYDRATION_FORMAT_NOT_SUPPORTED`. A reversible DOCX, PPTX or XLSX job also restores original images and document-property parts (`original_parts`, TRD 1.4 §43.4); rehydration does not restore the painted pixels of PDF scans (DEF-15).

**As built (D-143):** the removal uses PDFium character boxes (estimated boxes as fallback), so text touching a box edge may also go. Removed characters become width-matched spaces. Hex-string and composite-font text is removed the same way (D-168). A NOTICE is added for every PDF page with a box. Drawing is mouse-only.
