---
title: "Redact spreadsheets, CSV, PowerPoint and text files"
description: "Redact Excel (XLSX), CSV, PowerPoint (PPTX), JSON, Markdown, HTML and plain text files offline with Redactify, keeping each file's structure."
---

# Spreadsheets, CSV and other files

Each format keeps its own structure: a spreadsheet stays a spreadsheet, a JSON
file stays valid JSON.

| File | What is searched |
|---|---|
| Excel (`.xlsx`) | Cell text in every sheet |
| CSV, TSV | Every cell. The first row is treated as data, not a header |
| PowerPoint (`.pptx`) | Slide text |
| JSON | String values; property names only if you turn that on |
| Markdown, HTML, text | The document text |

The preview shows these files as text. **Redacted** shows each value replaced
by its tag.

Details, and what each format can and cannot inspect, are in
[supported formats](../reference/formats.md).
