---
title: "Replacement tags: fixed, labelled or blank"
description: "Choose what Redactify writes in place of removed text: a fixed tag such as [RDT], a numbered labelled tag such as [RDT-NAME-0001], or blank spaces."
---

# Replacement tags

Choose what is written in place of each removed value, under **Replacement
mode**:

| Mode | What is written | Good for |
|---|---|---|
| **Fixed** | `[RDT]` (you can change it) | Revealing nothing about what was removed. The default |
| **Labelled** | `[RDT-<LABEL>-0001]` | Readers who need to know the kind of value, and that two mentions are the same value |
| **Blank** | Spaces, one per character | Keeping the layout exactly. The default for PDFs |

In labelled mode the same value always gets the same number, so
`[RDT-NAME-0001]` in two places means the same person. The label comes from
the rule's label; a rule without one uses a generic label. The `RDT` prefix
can be changed in Settings.

Every mode works with every format and with
[reversible redaction](reversible-redaction.md).
