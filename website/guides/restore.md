---
title: "Restore a redacted document"
description: "Put the original values back into a document redacted with Redactify, using its encrypted recovery file and password, even after the document was edited."
---

# Restore a document

Click **Document Restoration** and give:

1. the redacted document,
2. its `.rcpt` recovery file,
3. where to save the restored copy, and
4. the recovery password.

If the redacted document is unchanged, it is restored exactly. If it was
edited since, for example by an AI tool, and it was redacted with
**Labelled** tags in a reversible job, Redactify puts each value back where its
tag now is. Tags that were changed or are ambiguous are shown to you to
decide. Nothing is restored until you approve it.

For Word, PowerPoint and Excel files, painted-out images and cleared document
properties are restored too, unless the document changed them. The message at
the end says what was and was not restored.
