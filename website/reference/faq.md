---
title: "Frequently asked questions"
description: "Answers about Redactify: is it free, does it upload documents, does it work offline, can redaction be undone, which formats it supports."
---

# Frequently asked questions

**Is Redactify free?**
Yes. It is open source under the MIT License.

**Does it upload my documents?**
No. Redactify has no network code, no updater and no telemetry. See
[privacy](../security/privacy.md).

**Does it need the internet?**
No, not to install and not to run.

**Is the text really removed, or just covered?**
Removed. The matched text is taken out of the file and replaced with a tag or
spaces, and the output is checked to confirm it. Only drawn boxes over vector
drawings in a PDF cover instead of remove.

**Can I undo a redaction?**
Only if you chose [reversible redaction](../guides/reversible-redaction.md)
and kept the recovery file and its password.

**Which files can it redact?**
PDF, Word, Excel, PowerPoint, text, CSV, JSON, Markdown, HTML and images. See
[supported formats](formats.md).

**Does it work on Mac or Linux?**
The app is built and tested on Windows 10 and 11 only.

**Why does Windows warn me when I install it?**
The installer is not code-signed. See [install](../get-started/install.md).
