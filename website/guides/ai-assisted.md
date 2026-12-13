---
title: "Use an AI tool on a document without exposing personal data"
description: "Redact a document before giving it to ChatGPT, Claude or another AI tool, then put the original names and values back into the edited result, offline."
---

# Use an AI tool safely

You may want an AI tool to summarise or rewrite a document without giving it
the names and numbers inside. Redactify makes that a round trip:

1. Redact the document **reversibly** with **Labelled** tags. The AI tool sees
   `[RDT-NAME-0001]` instead of the name.
2. Take the redacted copy to the AI tool yourself, and bring back its edited
   version.
3. [Restore](restore.md) the edited version with the recovery file. Each tag
   becomes its original value again, after you approve it.

Redactify never contacts an AI service. You decide what to send and where.

Supported for DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX, XLSX and PDF. Images
cannot be restored. In a PDF, a restored value may be drawn in a different font
from its line.
