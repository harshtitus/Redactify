---
title: "Preview and verify"
description: "See a document exactly as Redactify will export it, and read the verification report that checks the output against your rules."
---

# Preview and verify

## Before you save: the preview

Switch the document preview between **Original** and **Redacted**.

![Redactify's Redacted preview: a client file in which the name, email, phone and card number are replaced by labelled tags such as [RDT-ENTITY-0001]; the name keeps the same number both times it appears](../assets/print-preview.png)

- **Redacted** is the export itself, built from a temporary copy that is
  deleted straight away. It updates when you change a rule, setting or box.
- **Original** shows PDF and image pages as pictures, Word documents with their
  layout, and other formats as text with each match shown as `•`.

The Word view is a close likeness, not Word's exact layout. Search works in the
text views.

## After you save: verification

Every job reopens its output and runs your rules again. The report lists what
was replaced, whether any match remains, and warnings such as adjusted lines,
substituted fonts and content the format could not inspect. A job that leaves a
match is reported and **Export** stays locked. Run **Verify Redaction** again at
any time.

Names a file format requires, such as built-in style names, are not counted as
remaining matches.

!!! note
    Verification only looks for what your rules describe. Read the preview for
    anything else.
