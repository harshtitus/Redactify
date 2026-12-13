---
title: "Reversible redaction with an encrypted recovery file"
description: "Redact a document and keep an encrypted, password-protected recovery file (AES-256-GCM, Argon2id) so only you can restore the original values later."
---

# Reversible redaction

Choose **Reversible + Encrypted Recovery** to keep a way back. Redactify then
writes two files:

- the redacted document, and
- `<document>.rcpt`, a recovery file holding the removed values, encrypted
  with your password (AES-256-GCM, key derived with Argon2id).

The password must be at least 12 characters. **Keep both files and the
password.** Without them the values cannot be recovered by anyone, including
you.

Reversible redaction works in every [replacement mode](replacement-tags.md)
and every format except standalone images and drawn boxes, which are
irreversible only.

Choose **Irreversible Sanitisation** when nobody should ever get the values
back. No recovery file is written.

To put the values back, see [restore a document](restore.md). The file format
is documented in [recovery file format](../security/recovery-format.md).
