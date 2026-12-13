---
title: "Rules, presets and reference lists"
description: "Tell Redactify what to remove: words, phrases and regular expressions, built-in presets for personal and financial data, your own preset words, Auto-Detect and imported name lists."
---

# Rules, presets and lists

## Your own rules

Under **Custom Rules**, add a word, a phrase or a regular expression. Each rule
has its own *Case-sensitive* and *Match whole words only* settings and an
optional **label** (for example `Client name`) that appears in
[labelled tags](replacement-tags.md).

A plain word that also matches inside other words (`the` in *other*) says so
under the rule, with examples, and offers *Match whole words only*.

## Presets

Tick a built-in preset to add its rules: **PII** (personal information),
**Financial**, **Credentials**, **Legal** and **Project**. You can save your own
rule sets as presets, and import or export them as files.

**Add your own words to a preset.** The *Presets* tab shows a folder,
`%APPDATA%\Redactify\presets\`, with one text file per preset (`pii.txt`,
`financial.txt`, and so on). Write one word or phrase per line; lines starting
with `#` are ignored. Click **Reload** after editing. See
[settings and files](../reference/settings.md) for the limits.

## Auto-Detect

The **Auto-Detect** tab proposes likely sensitive values, such as structured
identifiers, value shapes and contextual cues. Select the ones you want and
they become rules.

## Reference lists

Import a TXT file (one value per line) or a CSV file (first column) of values,
such as staff names, to redact in the open document. The list is held in
memory for that document only and never saved.
