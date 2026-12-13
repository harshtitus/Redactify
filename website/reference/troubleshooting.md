---
title: "Troubleshooting"
description: "Fixes for common Redactify problems: SmartScreen warnings, nothing matched, text in images not found, a PDF tag looks small, a restore that fails."
---

# Troubleshooting

**"Windows protected your PC" when installing.**
Choose **More info**, then **Run anyway**. The installer is not code-signed.

**Analyse finds nothing.**
Check that the rule is enabled, and its *Case-sensitive* and *Match whole
words only* settings. For a scanned document, check that OCR is on in
Settings.

**Convert is greyed out.**
The reason is shown under the buttons. A reversible job needs a recovery password of at least
12 characters, entered twice. Images and drawn boxes need Irreversible mode.

**A tag in a PDF looks very small.**
A long tag replacing a short value is shrunk to fit the line. Use
[Blank or a shorter tag](../guides/replacement-tags.md).

**Restore says the document was edited.**
That is expected after editing. A labelled reversible job can still put
values back; review each one when asked.

**Something else.**
Open an issue on [GitHub](https://github.com/harshtitus/Redactify/issues).
Never attach a real document.
