---
title: "FAQ and troubleshooting"
description: "Answers to common questions about Redactify, and fixes for common problems."
---

# FAQ and troubleshooting

## Questions

**Is it free?** Yes, open source under the MIT License.

**Does it upload my documents or need the internet?** No. It has no network
code, no updater and no telemetry, to install or to run. See
[privacy](../security/privacy.md).

**Is the text really removed, or just covered?** Removed, and the output is
checked to confirm it. Only a drawn box over a vector drawing in a PDF covers
instead of removing.

**Can I undo a redaction?** Only a [reversible](../guides/reversible-redaction.md)
one, with its recovery file and password.

**Mac or Linux?** It is built and tested on Windows 10 and 11 only.

## Problems

**"Windows protected your PC" when installing.** The installer is not
code-signed. See [install](../get-started/install.md#3-install).

**Analyse finds nothing.** Check that the rule is enabled, and its
*Case-sensitive* and *Match whole words only* settings. For a scan, check that
OCR is on in Settings.

**The report says matches remain, but I can't see any.** The PII preset also
matches plain numbers inside a PDF's fonts and an Office file's internal parts,
so the check can fail on a clean document. Read the preview, and reopen the
output to check it. If the document contains pictures, treat this as a **real
failure** and look at every picture: the black boxes can be on the wrong words.

**Convert is greyed out.** The reason is shown under the buttons. A reversible
job needs a password of at least 12 characters, entered twice. Images and drawn
boxes need Irreversible mode.

**A tag in a PDF looks very small.** A long tag on a short value is shrunk to
fit. Use a shorter [tag](../guides/rules-and-presets.md#replacement-tags).

**Restore says the document was edited.** Expected after editing. A labelled
reversible job can still put values back; review each one when asked.

**Something else.** Open an issue on
[GitHub](https://github.com/harshtitus/Redactify/issues). Never attach a real
document.
