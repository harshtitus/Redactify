---
title: "Redact a PDF offline"
description: "How Redactify removes text from a PDF itself rather than covering it, keeps the layout, and handles signatures, scans and metadata."
---

# Redact a PDF

Matched text is removed from the PDF itself, not just covered by a black box,
and the output is checked to confirm it.

## Text

Add rules and convert. PDFs use **Blank** replacement by default: each removed
character becomes a space, so the line stays where it was. You can choose a
[tag](rules-and-presets.md#replacement-tags) instead. A tag wider than its value
is shrunk and the line re-flowed; if the PDF's font cannot draw the tag, a
look-alike font is used. The verification report lists every line adjusted and
font substituted.

## Signatures, photos and anything else: draw a box

Click **Draw Boxes** and drag rectangles over the content. Text and image
pixels under a box are removed and a black rectangle drawn in their place.
Boxes work only in an irreversible job.

## Scanned pages

Text on scanned pages is read by OCR on your PC and painted out of the page
image. See [images and scanned pages](file-types.md#images-and-scanned-pages).

## Metadata

Matched values in the document information and bookmark titles are removed;
other fields such as author and dates are kept. Attached files and XMP metadata
are removed.

See [known limitations](../reference/limitations.md) for vector drawings, small
tags and fonts.
