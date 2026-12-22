---
title: "Reversible redaction: undo it later with a password"
description: "Keep removed values in an encrypted recovery file, restore them, and let an AI tool work on a document without seeing the names and numbers inside."
---

# Undo a redaction and use AI tools

## Reversible redaction

Choose **Reversible + Encrypted Recovery**. Redactify writes the redacted
document and `<document>.rcpt`, a recovery file holding the removed values,
encrypted with your password (AES-256-GCM, key derived with Argon2id). The
password needs at least 12 characters. **Keep both files and the password:**
without them nobody can recover the values.

It works in every replacement mode and format except standalone images and
drawn boxes, which are irreversible only.

## Restore a document

Click **Document Restoration** and give the redacted document, its `.rcpt`
file, where to save the restored copy, and the password. The copy needs a new
name: the app refuses to save it over the redacted document or the `.rcpt`
file.

- An **unchanged** document is restored exactly.
- An **edited** document, redacted with **Labelled** tags, gets each value put
  back where its tag now is. Changed or ambiguous tags are shown for you to
  decide. Nothing is restored until you approve it.

In Word, PowerPoint and Excel files, painted-out images and cleared properties
come back too, unless the document changed them. The final message says what
was and was not restored.

## Let an AI tool work on it

1. Redact **reversibly** with **Labelled** tags. The tool will see
   `[RDT-NAME-0001]`, not the name.
2. Give the redacted copy to the AI tool yourself and ask it to keep the tags
   unchanged. Save its answer in the same format.
3. Restore that file as above.

Redactify never contacts an AI service. This works for DOCX, TXT, Markdown,
CSV, JSON, HTML, PPTX, XLSX and PDF, not images. In a PDF a restored value may
use a different font from its line.

Tags hide the values, not the context: surrounding facts may still identify
someone.
