---
title: "Known limitations"
description: "What Redactify cannot do: content no rule describes, PDF layout and font changes, metadata kept, drawn-box limits and platform support."
---

# Known limitations

## Known faults in the current version

Found in a review on 22 December 2026 and not fixed yet. Check these by eye
before you share a file.

- **JSON.** Numbers are not searched, so a card number stored as a number is
  left in place. Check numbers yourself.
- **CSV.** A file whose rows have different numbers of columns is refused when it
  is saved.
- **Large tables are slow.** Twice as many matches in a CSV or Excel file take
  about four times as long.
- **A picture that OCR fails to read** is treated as having no text, with no
  warning. Look at every picture yourself.
- **Deleting a saved preset** does not turn its rules off. Check the rule list
  afterwards.
- **A damaged saved-presets file** is replaced the next time you save a preset.
- **A failed save** can delete an older file with the same name. Save to a new
  name.

## Limits by design

- **Redaction finds what the rules match.** Verification confirms no rule still
  matches the output. It cannot find sensitive data no rule describes.
- **Drawn boxes** work for PDF and images, in irreversible jobs only. Vector
  drawings under a box stay in the file, covered. Text touching a box edge may
  be removed with it. Boxes are not saved between sessions.
- **Images** can only be redacted irreversibly. A reversible job that paints a
  value out of a scanned PDF page keeps an encrypted copy of the whole original
  page in the recovery file, so that file can be large; a job whose recovery
  file would exceed 256 MiB is refused.
- **PDF layout.** A tag wider than the value it replaces is shrunk and the line
  re-flowed. Long tags on short values can come out small.
- **PDF value length.** On a line that filled the full text width, the space
  left at the end, or a shrunken tag, can hint at how long the removed value
  was. Painted boxes on scans and Blank mode show it directly.
- **PDF text that cannot be read.** A few PDFs use fonts that don't say which
  characters they draw. Redactify can't search that text, and the report names
  the pages. Text used as a repeating fill pattern isn't searched.
- **PDF fonts.** If the embedded font cannot draw a tag, a look-alike font that
  is not embedded is used.
- **PDF metadata.** Matched values in document information and bookmarks are
  removed; other fields such as author and dates are kept.
- **Word metadata.** Revision number, timestamps and page and word counts are
  kept.
- **Word preview** is a close likeness, not Word's exact layout.
- **OCR** reads Latin-script text only, and can misread poor scans. Scan pages
  straight: a visibly tilted page is read less well.
- **Platform.** The app is built and tested on Windows only.
