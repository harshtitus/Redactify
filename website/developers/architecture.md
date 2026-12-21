---
title: "Architecture"
description: "How Redactify is built: Tauri shell, Rust redaction engine and format adapters, recovery containers and verification."
---

# Architecture

Design priorities, in order: **fidelity, maintainability, security, speed**.

```text
  React frontend (src/)
       |  typed Tauri IPC
  commands/       thin wrappers: payload <-> service, error mapping
       |
  service.rs      validation, permissions, typed results
       |
  engine/ (match, overlap, replace, pipeline)  formats/ (one adapter per format)  verification/
  crypto/ + recovery/  encrypted recovery files
```

- **One pipeline per job:** load, detect type, extract, match, resolve
  overlaps, apply, clean metadata, write, verify.
- **Adapters edit in place:** each format is rewritten in its own structure,
  never converted.
- **Verification is independent:** it reopens the written file and runs the
  rules again.
- **OCR:** the PP-OCRv6 tiny model finds text in an image and the `ocrs` model
  reads it. Both are bundled and run in `rten`, in the app's own process.
- **Two engines:** only the Rust crate and React frontend ship. The Python
  package in `redactify/` shares no code with it and serves as an independent
  check in the tests.
- **Secrets stay in Rust:** the frontend never sees original values, keys or
  decrypted recovery data.

Three workflows share this pipeline: irreversible redaction, reversible
redaction with a recovery file, and AI-assisted restoration (reconcile the
returned document's tags, then restore approved values).

The full document covers the service, the placeholder and reconciliation
models, the adapter contract, jobs and cancellation, operational flows and the
performance budget:
[`docs/ARCHITECTURE.md`](https://github.com/harshtitus/Redactify/blob/main/docs/ARCHITECTURE.md).
