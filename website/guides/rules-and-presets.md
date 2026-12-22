---
title: "Find and remove names, emails and card numbers automatically"
description: "Tell Redactify what to remove with your own rules, presets, suggested values and reference lists, and choose what replaces each value."
---

# Rules, presets and tags

## Your own rules

Under **Custom Rules**, add a word, phrase or regular expression. Each rule has
*Case-sensitive* and *Match whole words only* settings and an optional
**label** (for example `Client name`) used in labelled tags. A short word that
also matches inside longer words (`the` in *other*) is flagged under the rule.

## Presets

Tick **PII**, **Financial**, **Credentials**, **Legal** or **Project** to add
its rules. You can save your own rule sets as presets, and import or export
them as files. Export the ones you want to keep: saved presets are
[not shown after a restart](../reference/limitations.md#known-faults-in-the-current-version)
in this version.

To add your own words to a built-in preset, click **Open folder** on the
*Presets* tab and edit the preset's text file (one entry per line, `#` for
comments). Save it, then click **Reload**. On Windows the folder is
`%APPDATA%\Redactify\presets\`. Limits are in
[settings and files](../reference/settings.md).

## Suggestions and lists

- **Auto-Detect** proposes values that look sensitive. Tick the ones you want.
- **Reference lists** import a TXT file (one value per line) or a CSV (first
  column), such as staff names. The list is held in memory for the open
  document only.

## Replacement tags

| Mode | What is written | Use it for |
|---|---|---|
| **Fixed** | `[RDT]` | Revealing nothing about what was removed |
| **Labelled** (default) | `[RDT-<LABEL>-0001]` | Readers or AI tools that need the kind of value, and that two mentions are the same |
| **Blank** | One space per character | Keeping the layout exactly. Shows how long each value was |

In labelled mode the same value always gets the same number. A rule without a
label uses `ENTITY`. The `RDT` prefix can be changed in Settings. Every mode
works with every format and with reversible redaction.
