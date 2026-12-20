---
title: "Recovery file format"
description: "How a Redactify .rcpt recovery file is laid out and encrypted."
---

# Recovery file format

A `.rcpt` file is a short binary header followed by an encrypted payload.
Nothing in it is readable without the password.

| Part | Content |
|---|---|
| Header | Magic `REDACTIFY`, format version, Argon2id parameters, 16-byte random salt, 12-byte random nonce, payload length |
| Payload | AES-256-GCM ciphertext of the removed values and where they went, plus a 16-byte authentication tag |

- **Key:** Argon2id from the password. The parameters are stored in the
  header, so a later release can strengthen them and still open older files.
- **Integrity:** the authentication tag is checked before anything is
  decrypted. A wrong password or a changed file is refused.
- **Versions:** the app writes payload format 3 and reads formats 1 to 4. An
  unsupported version is refused, not guessed at.

Byte-level layout, payload fields, validation order and error codes:
[`docs/RECOVERY_FORMAT.md`](https://github.com/harshtitus/Redactify/blob/main/docs/RECOVERY_FORMAT.md).
