---
title: "Offline document redaction for Windows"
description: "Redactify removes names, emails, card numbers and other sensitive text from PDF, Word, Excel, PowerPoint, images and text files. Free, open source and fully offline."
---

# Redact documents offline, on your own PC

Redactify finds and removes sensitive information from your documents (names,
email addresses, phone and card numbers, account details, words you choose)
and writes a clean copy. Everything happens on your computer. Nothing is
uploaded, and the app makes no network connection at all.

[Download for Windows](https://github.com/harshtitus/Redactify/releases){ .md-button .md-button--primary }
[Your first redaction](get-started/first-redaction.md){ .md-button }

![Redactify window: rules on the left, the document preview in the middle, redaction settings on the right](assets/screenshot.png)

## What it does

- **Works on the files you have:** PDF, Word (DOCX), Excel (XLSX),
  PowerPoint (PPTX), text, CSV, JSON, Markdown, HTML and images (PNG, JPEG,
  TIFF, BMP, GIF). See [supported formats](reference/formats.md).
- **Finds what you tell it to:** your own words and phrases, regular
  expressions, ready-made presets for personal, financial, credential, legal
  and project information, and an Auto-Detect tab that suggests values to
  remove.
- **Shows the result before you save:** the [preview](guides/print-preview.md)
  shows the document as it will be exported, with each value replaced by its
  tag, such as `[RDT-NAME-0001]`.
- **Reads scanned pages:** text in images and scanned PDFs is read on your
  PC ([OCR](guides/images-and-ocr.md)).
- **Can be undone, if you choose:** a [reversible redaction](guides/reversible-redaction.md)
  keeps the removed values in a password-protected recovery file, so only you
  can put them back.
- **Checks its own work:** after every job the output is reopened and checked
  for anything the rules still match ([verification](guides/verify.md)).

## Why offline matters

Online redaction services need you to upload the very document you are trying
to protect. Redactify has no network code, no updater and no telemetry, so a
document never leaves your PC. Read the [privacy page](security/privacy.md)
for the details.

Redactify is free and open source under the MIT License.
