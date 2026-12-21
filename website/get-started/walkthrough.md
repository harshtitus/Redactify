---
title: "Step-by-step guide: redact your first document"
description: "A complete walkthrough for first-time users of Redactify: open a document, choose the words to remove, pick a redaction mode and save a redacted copy you can safely share or give to an AI tool."
---

# Step-by-step guide

This guide takes you from opening Redactify to holding a redacted copy of your
document. No technical knowledge is needed, and nothing leaves your PC. Your
original file is never changed: Redactify always writes a new one.

The pictures use a made-up client file:

```text
Client file: Jane Citizen
Email: jane.citizen@example.com
Phone: 0400 000 000
Card: 4111 1111 1111 1111
Account note: Jane Citizen asked for the statement to be re-sent.
```

## Step 1: Open your document

Click **Open File** and choose your document. Its name, type and size appear
next to the button, and the document appears under **Document Preview**.

![The Redactify window after opening client-file.txt: the file name, type and size next to the Open File button, rules on the left, the document preview in the middle and the redaction settings on the right](../assets/walkthrough/1-open.png)

The left column says what to remove, the middle shows the document, and the
right column says how values are removed and checked. The buttons along the
bottom run each stage.

## Step 2: Tell Redactify what to remove

On the **Custom Rules** tab, type a word or phrase, for example a name, and
click **Add**. Repeat for each value. Each one becomes a **rule**.

![The Redaction Rules column with four custom rules added: the Custom Rules tab shows 4, and Active Rules shows 4 of 4](../assets/walkthrough/2-rules.png)

You can also:

- click a preset under **Quick Add Presets** (PII, Financial, Credentials,
  Legal, Project) to add a set of rules at once;
- tick values the **Auto-Detect** tab suggests;
- import a list, such as staff names, under **Reference lists**.

Give a rule a **label** such as `NAME` if readers should know what kind of
value was removed. Details: [rules, presets and tags](../guides/rules-and-presets.md).

## Step 3: Check what will be removed

Click **Analyse Document**. The **Matches** count shows how many values were
found, and each is shown as `•` in the preview. Nothing has changed yet.

![The Document Preview after Analyse Document: Matches shows 5, and the name, email, phone and card number are each shown as a row of dots](../assets/walkthrough/3-analyse.png)

Open **Matches by category** to see each match and the rule that found it. If
something is still readable, add a rule; if too much is hidden, remove the rule
or tick *Match whole words only*.

!!! warning "Only what your rules describe is removed"
    Text that no rule matches stays in the document. Read the preview for
    names or numbers you haven't covered.

## Step 4: Choose what replaces each value

Under **Replacement mode**, keep the labelled tag (`[RDT-NAME-0001]`, the
default and best for AI tools), or choose a fixed tag
(`[RDT]`) or blank spaces that keep the layout.
Then click **Redacted** above the preview to see the document exactly as it
will be saved.

![The Redacted preview: the name, email, phone and card number replaced by [RDT-ENTITY-0001] to [RDT-ENTITY-0004], and the second mention of the name also shown as [RDT-ENTITY-0001]](../assets/walkthrough/4-preview.png)

*Jane Citizen* is `[RDT-ENTITY-0001]` both times: the same value always gets
the same number.

## Step 5: Choose a redaction mode

Under **Redaction Mode**:

- **Irreversible Sanitisation** removes the values for good. Nobody can get
  them back.
- **Reversible + Encrypted Recovery** also writes a recovery file, locked with
  a password, so you can put the values back later.

![The Redaction Mode section with Reversible + Encrypted Recovery selected, and a note explaining the AI rehydration workflow](../assets/walkthrough/5-mode.png)

For Reversible, enter a password of at least 12 characters twice under
**Recovery & Password**.

![The Recovery & Password section with a password entered twice and its strength shown as strong](../assets/walkthrough/6-password.png)

!!! danger "Keep this password safe"
    The password is never stored and cannot be reset. Without it, nobody can
    recover the values.

## Step 6: Create the redacted document

Click **Convert File**, confirm if asked, and choose where to save. A green
message shows where the file was written. A reversible job also writes
`<name>.rcpt`, the recovery file: keep it with the password.

![The window after converting: a green message says the redacted output was written to client-file-redacted.txt, the preview shows the tags, and the bottom bar shows VERIFIED next to Export](../assets/walkthrough/7-done.png)

## Step 7: Check the result

Redactify reopens the new document and searches it with your rules. If nothing
they match remains, the bottom bar shows **VERIFIED**. If the check fails,
**Export** stays locked and the report says what remains: fix your rules and
convert again. See [preview and verify](../guides/preview-and-verify.md).

## Step 8: Use it

Open the file once in its usual program, then share it. To have an AI tool work
on it and put the real values back afterwards, follow
[undo a redaction and use AI tools](../guides/reversible-redaction.md).

## Quick reference

| Step | Where | What to do |
|---|---|---|
| 1 | **Open File** | Pick your document |
| 2 | **Redaction Rules** | Add words, presets, suggestions or a list |
| 3 | **Analyse Document** | Check the matches; fix rules |
| 4 | **Replacement mode**, **Redacted** | Choose tags; preview the result |
| 5 | **Redaction Mode** | Irreversible, or Reversible with a password |
| 6 | **Convert File** | Choose where to save |
| 7 | **VERIFIED** | Read the verification report |
