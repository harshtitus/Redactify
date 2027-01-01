---
title: "Redact a PDF offline, without uploading it"
description: "How Redactify removes text from a PDF itself rather than covering it, keeps the layout, and handles signatures, scans and metadata."
---

# Redact a PDF

Matched text is removed from the PDF itself, not just covered by a black box,
and the output is checked to confirm it.

## Text

Add rules and convert. Each value is replaced by the
[tag](rules-and-presets.md#replacement-tags) selected under **Replacement
mode**, and the rest of the line closes up around it, so the gap does not show
how long the value was. If the PDF's font cannot draw the tag, a look-alike font
is used. The verification report lists every line adjusted and font substituted.

!!! warning "Some lines can still hint at the length"
    A line that filled the full text width ends early after a long value is
    removed, or gets a smaller tag after a short one. Boxes painted over scanned
    text are the size of the text, and **Blank** keeps the exact length.

## Signatures, photos and anything else: draw a box

Click **Draw Boxes** and drag rectangles over the content. Text and image
pixels under a box are removed and a black rectangle drawn in their place.
Every page with a box is then saved as a picture of itself, so drawings and
images under a box are gone from the file too. Boxes work only in an
irreversible job.

!!! note "A page with a box becomes a picture"
    Its text can no longer be selected, searched or copied, and its links and
    comments are removed. Pages without a box are not changed.

## Scanned pages

Text on scanned pages is read by OCR on your PC and painted out of the page
image. A logo, stamp or picture on an ordinary text page is not read by
default: the verification report names those pages. To read them too, turn on
**PDF: run OCR on every page** in **Settings**; it is slower on long documents.
See [images and scanned pages](file-types.md#images-and-scanned-pages).

## Metadata

Matched values in the document information and bookmark titles are removed;
other fields such as author and dates are kept. Attached files and XMP metadata
are removed.

See [known limitations](../reference/limitations.md) for drawn boxes, small
tags and fonts.
