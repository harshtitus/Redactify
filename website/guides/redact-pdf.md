---
title: "Redact a PDF offline"
description: "How to permanently remove text from a PDF without uploading it: rules, drawn boxes for signatures and photos, layout, fonts and what Redactify removes from PDF metadata."
---

# Redact a PDF offline

Redactify removes the matched text from the PDF itself. The text is gone from
the file, not just covered by a black box, and the output is checked to
confirm it.

## Text

Add rules for what you want removed, then convert. By default a PDF uses
**Blank** replacement: each removed character becomes a space, so the rest of
the line stays exactly where it was. You can choose a
[tag](replacement-tags.md) instead.

When a tag is wider than the value it replaces, Redactify shrinks the tag and
re-flows the line so text does not overlap. If the PDF's embedded font cannot
draw the tag, a look-alike font is used. The verification report lists every
line it adjusted and every font it substituted.

## Signatures, photos and anything else: draw a box

For content no rule can describe, click **Draw Boxes**, then drag rectangles
over it on the page. Text and image pixels under a box are removed and a black
rectangle is drawn in their place. Boxes work only in an irreversible job and
need a mouse. A vector drawing under a box is covered but stays in the file.

## Scanned pages

Text on scanned pages is read by OCR on your PC. See
[images and scanned PDFs](images-and-ocr.md).

## What else is cleaned

- Matched values in the document information and bookmark titles are removed.
  Other information fields, such as author and dates, are kept.
- Attached files and XMP metadata are removed from the output.

See the [known limitations](../reference/limitations.md) for the full list.
