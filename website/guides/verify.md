---
title: "Check that a redaction worked"
description: "How Redactify verifies every redacted document: it reopens the output, re-runs your rules, and reports residual matches, layout changes and content it could not inspect."
---

# Check a redaction

After every job, Redactify reopens the output and runs your rules again. The
verification report lists:

- what was replaced,
- whether any match remains (a job that leaves one is reported, not hidden),
- warnings: lines whose layout was adjusted, fonts that were substituted,
  and content the format could not inspect.

You can run **Verify Redaction** again at any time on the output.

Names that a file format itself requires, such as part names and built-in style
names, are not counted as remaining matches.

!!! note
    Verification can only look for what your rules describe. Read the
    [preview](print-preview.md) for anything else.
