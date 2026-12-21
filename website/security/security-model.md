---
title: "Security model"
description: "The security controls Redactify implements: offline operation, content-based format detection, encrypted recovery files and output verification."
---

# Security model

Documents and the app's own interface are treated as untrusted. All sensitive
processing happens in the Rust core, behind a command layer that validates
every request.

| Area | Controls |
|---|---|
| Interface | The webview gets no filesystem, shell, process or network permission; only open and save dialogs. The backend can open one folder, your preset word files, in File Explorer. A strict Content Security Policy is enforced. |
| Files | Every path is re-checked in Rust (no `..`, no NUL bytes). Access is not limited to the folder of the open document. A redaction never overwrites its input. Types are detected from content. Temporary files are removed. |
| Hostile input | 512 MB file limit; at most 8,192 archive members, each at most 256 MB decompressed; 100-megapixel image limit checked before decoding. Exceeding a limit refuses the file. |
| Cryptography | AES-256-GCM and Argon2id from maintained libraries, none hand-rolled. The tag is checked before any plaintext is read. Keys are zeroed after use; passwords are never stored or logged. |
| Confidentiality | No document text, matched values, passwords or keys in logs, errors or interface payloads. |
| Fail closed | A file that can't be parsed is an error, not a partial success. Unreadable output never verifies. Content that can't be inspected produces a warning. |

Each control, with the test that checks it, the threat model and the residual
risks: [`docs/SECURITY_MODEL.md`](https://github.com/harshtitus/Redactify/blob/main/docs/SECURITY_MODEL.md).
