---
title: "Redact Word, Excel, PowerPoint and image files offline"
description: "The file types Redactify redacts offline, what it searches in each, and how Word documents, images and scanned pages are handled."
---

# Word, spreadsheets, images and other files

Each file keeps its own structure: a spreadsheet stays a spreadsheet, JSON
stays valid JSON. The type is recognised from the file's content, not just its
extension. PDFs have [their own page](redact-pdf.md). Some files
have [known faults](../reference/limitations.md#known-faults-in-the-current-version).

| File | What is searched |
|---|---|
| Word (`.docx`) | Document text; text in pictures via OCR |
| Excel (`.xlsx`) | Cell text and numbers in every sheet, hidden ones too, and comments |
| PowerPoint (`.pptx`) | Slide text, speaker notes and comments |
| CSV, TSV | Every cell; the first row is data, not a header |
| JSON | Text and number values (a matched number becomes a text tag); property names only if you turn that on |
| Text, Markdown, HTML | The document text |
| PNG, JPEG, TIFF, BMP, GIF | Text read by OCR |

## Word documents

Only the matched text changes; headings, tables, styles and images stay as they
were. Title, subject, author, keywords, description and last-modified-by are
blanked. Revision number, timestamps and page and word counts are kept.

## Images and scanned pages

OCR runs on your PC, is on by default and reads Latin-script text, including
small print on a full page. Each line is searched as a whole, so a value
written with spaces, such as `0400 000 000`, is found, and only its own words
are painted out. Images can only be redacted **irreversibly**. For anything OCR
can't read, such as a signature, use **Draw Boxes**. OCR can misread poor
scans, so check the preview. If you turn OCR off in **Settings**, the app warns
that text in images was not inspected.
