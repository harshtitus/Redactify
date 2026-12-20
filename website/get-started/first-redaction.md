---
title: "Your first redaction"
description: "A step-by-step guide to redacting a document with Redactify: open a file, choose what to remove, preview the result, save the redacted copy and check it."
---

# Your first redaction

New to Redactify? The [step-by-step guide](walkthrough.md) walks through
every step with pictures. This page is the short version.

Everything below happens offline, on your PC.

1. **Open a document.** Click **Open File** and choose a file. Redactify
   shows its type, size and page count.
2. **Choose what to remove.** Type a word, phrase or regular expression under
   **Custom Rules** and click **Add**, or tick a preset such as *PII* or
   *Financial*. The **Auto-Detect** tab suggests values you may want to
   remove. See [rules, presets and lists](../guides/rules-and-presets.md).
3. **Check the matches.** Click **Analyse Document**. The match list shows
   each value found and the rule that found it. Nothing has been changed yet,
   so this is the time to fix a rule that matches too much.
4. **Preview the result.** In the document preview, choose **Redacted** to
   see the document as it will be saved. See
   [preview before you export](../guides/print-preview.md).
5. **Choose the mode.** *Irreversible Sanitisation* removes the values for
   good. *Reversible* also writes an encrypted recovery file so you can
   restore them later. See [reversible redaction](../guides/reversible-redaction.md).
6. **Convert.** Click **Convert File** and choose where to save the redacted
   copy. Your original file is never changed.
7. **Read the verification report.** Redactify reopens the output and checks
   that no rule still matches. See [check a redaction](../guides/verify.md).

!!! warning "Redaction finds what your rules describe"
    Verification proves that nothing your rules match is left. It cannot find
    sensitive information that no rule describes, so read the preview.
