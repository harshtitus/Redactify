---
title: "Step-by-step guide: redact your first document"
description: "A complete walkthrough for first-time users of Redactify: open a document, choose the words to remove, pick a redaction mode and save a redacted copy you can safely share or give to an AI tool."
---

# Step-by-step guide

This guide takes you from opening Redactify for the first time to holding a
redacted copy of your document: one with the names, numbers and other details
you chose taken out, ready to share or to give to an AI tool.

You don't need any technical knowledge. Everything happens on your own PC:
Redactify never uploads anything and works without an internet connection.

The pictures use a made-up client file:

```text
Client file: Jane Citizen
Email: jane.citizen@example.com
Phone: 0400 000 000
Card: 4111 1111 1111 1111
Account note: Jane Citizen asked for the statement to be re-sent.
```

## Before you start

- [Install Redactify](install.md) if you haven't yet.
- Have the document you want to redact somewhere on your PC. Redactify
  works with PDF, Word, Excel, PowerPoint, text, CSV, JSON, Markdown, HTML and
  image files ([full list](../reference/formats.md)).
- Your original file is never changed. Redactify always writes a **new** file.

## Step 1: Open your document

Click **Open File** at the top left and choose your document.

Its name, type, size and page count appear next to the button. The document
itself appears in the middle of the window, under **Document Preview**.

![The Redactify window after opening client-file.txt: the file name, type and size next to the Open File button, rules on the left, the document preview in the middle and the redaction settings on the right](../assets/walkthrough/1-open.png)

The window has three columns:

| Column | What it is for |
|---|---|
| **Redaction Rules** (left) | Telling Redactify what to remove |
| **Document Preview** (middle) | Seeing your document, before and after |
| **Redaction & Verification** (right) | Choosing how values are removed and checked |

The buttons along the bottom run each stage.

## Step 2: Tell Redactify what to remove

You can do this in several ways, and you can combine them.

### Type the words yourself

In **Redaction Rules**, on the **Custom Rules** tab:

1. Type a word or phrase into the box, for example a person's name.
2. Click **Add**.
3. Repeat for each word, name or number you want removed.

Each one becomes a **rule**. The counter shows how many rules you have and how
many are switched on.

![The Redaction Rules column with four custom rules added: the Custom Rules tab shows 4, and Active Rules shows 4 of 4](../assets/walkthrough/2-rules.png)

Useful options:

- **Case-sensitive**: off by default, so `jane` also matches `Jane`.
- **Label (optional)**: a short name for what the rule removes, such as
  `NAME` or `CARD`. It appears in labelled tags (step 4), so a reader can tell
  what kind of thing was removed. Without a label the tag says `ENTITY`.
- If a short word also matches inside longer words (`the` inside *other*),
  Redactify warns you under the rule and offers **Match whole words only**.

### Use a ready-made filter (preset)

Under **Quick Add Presets**, click a preset to add a whole set of rules at once:

| Preset | Finds things like |
|---|---|
| **PII** | Email addresses, phone numbers, tax file and business numbers, social security numbers |
| **Financial** | Card numbers, IBAN and SWIFT codes, BSBs, invoice numbers, currency amounts |
| **Credentials** | Passwords, private keys, access tokens and API keys |
| **Legal** | Case and docket numbers, court names, citations, privilege markers |
| **Project** | Project names and codes |

You can add your own words to each preset; see
[rules, presets and lists](../guides/rules-and-presets.md).

### Let Redactify suggest values

The **Auto-Detect** tab scans the document and suggests values that look
sensitive, such as identifiers and number patterns. Tick the ones you want and
they become rules.

### Import a list

Under **Reference lists**, import a text file with one value per line (or a CSV
file, using its first column), for example a list of staff names. The list is
used for this document only and is never saved.

## Step 3: Check what will be removed

Click **Analyse Document** at the bottom left.

Redactify searches the document with your rules. The **Matches** count shows
how many values it found, and each one is hidden as `•` in the preview.
Nothing has been changed yet.

![The Document Preview after Analyse Document: Matches shows 5, and the name, email, phone and card number are each shown as a row of dots](../assets/walkthrough/3-analyse.png)

Open **Matches by category** under the preview to see each match and the rule
that found it. This is the moment to fix a rule that finds too much or too
little:

- Something you wanted removed is still readable? Add a rule for it.
- Too much is hidden? Remove the rule (or tick *Match whole words only*).

!!! warning "Only what your rules describe is removed"
    Text that no rule matches stays in the document. Read through the preview
    for names or numbers you haven't covered.

## Step 4: Choose what goes in place of each value

In the right-hand column, under **Replacement mode**, choose what is written
where each value used to be:

| Choice | What appears in the document | Pick it when |
|---|---|---|
| **Replace with a fixed tag** | `[RDT]` everywhere | You want to reveal nothing at all about what was removed |
| **Replace with a label naming the kind of value** | `[RDT-ENTITY-0001]`, `[RDT-NAME-0002]`… | The reader, or an AI tool, needs to know what kind of thing was there and that two mentions are the same. **Best for AI use** |
| **Blank out, preserving length** | Spaces | The layout must not move at all, such as on a form |

Now click **Redacted** above the preview. It shows your document exactly as it
will be saved, with each value already replaced:

![The Redacted preview: the name, email, phone and card number replaced by [RDT-ENTITY-0001] to [RDT-ENTITY-0004], and the second mention of the name also shown as [RDT-ENTITY-0001]](../assets/walkthrough/4-preview.png)

Notice that *Jane Citizen* is `[RDT-ENTITY-0001]` both times. The same value
always gets the same number, so the document still makes sense.

Click **Original** to switch back. Nothing has been saved yet.

## Step 5: Choose a redaction mode

At the top of the right-hand column, under **Redaction Mode**, choose one:

**Irreversible Sanitisation**
: The values are removed for good. No copy of them is kept anywhere. Choose
  this when nobody, including you, should ever get them back.

**Reversible + Encrypted Recovery**
: The values are removed from the document, and a separate **recovery file**
  keeps them, locked with a password you choose. Only someone with that file
  *and* the password can put them back. Choose this when you will need the
  original values later, for example to restore names into a document an AI
  tool has rewritten.

![The Redaction Mode section with Reversible + Encrypted Recovery selected, and a note explaining the AI rehydration workflow](../assets/walkthrough/5-mode.png)

### If you chose Reversible: set a password

Scroll down the right-hand column to **Recovery & Password**, type a password
of at least 12 characters, and type it again to confirm.

![The Recovery & Password section with a password entered twice and its strength shown as strong](../assets/walkthrough/6-password.png)

!!! danger "Keep this password safe"
    The password is never stored and cannot be reset. If you lose it, the
    original values cannot be recovered by anyone.

## Step 6: Create the redacted document

Click **Convert File** at the bottom.

1. If you chose *Irreversible*, Redactify asks you to confirm that the values
   will be removed permanently. Click **Continue**.
2. A save window opens with a suggested name that includes `.redacted`.
   Choose a folder and a name, and click **Save**. Cancelling here cancels the
   job; nothing is written.

Redactify writes the new document. A green message under the preview shows
where it was saved.

![The window after converting: a green message says the redacted output was written to client-file-redacted.txt, the preview shows the tags, and the bottom bar shows VERIFIED next to Export](../assets/walkthrough/7-done.png)

If you chose *Reversible*, a second file is written next to it, with the same
name plus `.rcpt`. That is the recovery file. Keep it with the password.

## Step 7: Check the result

Straight after converting, Redactify opens the new document again and searches
it with all your rules. If nothing they match is left, the bottom bar shows
**VERIFIED**.

The **Verification** section in the right-hand column lists what was checked
and any warnings. For example, a PDF line whose spacing had to be adjusted.
You can run the check again at any time with **Verify Redaction**.

If the check fails, **Export** stays locked and the report says what remains.
Fix your rules and convert again.

## Step 8: Use your redacted document

The file you saved in step 6 is your redacted document. Open it in its usual
program to read it through once more, then use it as you need:

- **Share it** by email or upload it, as you would any file.
- **Export** saves another copy of the verified document somewhere else.
- **Save Recovery File** (reversible only) writes another copy of the recovery
  file to a place you choose, with its own password. Useful for a backup.

### Giving it to an AI tool

If you chose **Reversible** with **labelled tags**:

1. Give the redacted document to the AI tool yourself (for example, paste or
   upload it into ChatGPT or Claude). The tool sees `[RDT-ENTITY-0001]`, not
   *Jane Citizen*. Redactify never contacts any AI service.
2. Ask the tool for what you need, such as a summary, a rewrite or a translation.
   Ask it to keep the tags exactly as they are.
3. Save the tool's answer as a file in the same format.
4. In Redactify, click **Document Restoration**, choose that file, your
   `.rcpt` recovery file, where to save the result, and enter your password.
5. Review each value Redactify proposes to put back, and approve it.

You get the AI tool's work with the real names and numbers back in place,
and the AI tool never saw them. More detail:
[use an AI tool safely](../guides/ai-assisted.md) and
[restore a document](../guides/restore.md).

## Quick reference

| Step | Where | What to do |
|---|---|---|
| 1 | **Open File** | Pick your document |
| 2 | **Redaction Rules** | Add words, presets, Auto-Detect values or a list |
| 3 | **Analyse Document** | Check the matches; fix rules |
| 4 | **Replacement mode**, **Redacted** | Choose tags; preview the result |
| 5 | **Redaction Mode** | Irreversible, or Reversible with a password |
| 6 | **Convert File** | Confirm, choose where to save |
| 7 | **VERIFIED** | Check the verification report |
| 8 | Your new file | Share it, export it, or give it to an AI tool |

## Next

- Guides for each kind of file: [PDF](../guides/redact-pdf.md),
  [Word](../guides/redact-word.md), [spreadsheets and others](../guides/other-formats.md),
  [images and scans](../guides/images-and-ocr.md).
- Something not working? See [troubleshooting](../reference/troubleshooting.md).
