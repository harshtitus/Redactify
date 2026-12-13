---
title: "Redact a Word document"
description: "How to remove names and other sensitive text from a Word (DOCX) document offline, with its layout kept, and what happens to document properties and images."
---

# Redact a Word document

Redactify edits the Word file (DOCX) directly, so headings, tables, styles and
images stay as they were. Only the matched text changes.

1. Open the `.docx` file.
2. Add your rules or tick a preset.
3. Choose **Redacted** in the preview to see the pages with tags in place.
   The Word view is a close likeness: fonts and page breaks can differ from
   Word's own print preview.
4. Convert and keep the new file.

**Document properties.** Title, subject, author, keywords, description and
last-modified-by are blanked. Revision number, timestamps and page and word
counts are kept.

**Text in images.** Text inside pictures is read with OCR and, where it
matches a rule, painted out.

**Undo later.** A [reversible](reversible-redaction.md) job lets you restore
the original values, and pixel-redacted images and cleared properties go back
too unless the document changed them since.
