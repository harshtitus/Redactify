---
title: "Contributing"
description: "How to contribute to Redactify: the rules for changes, tests and the verification gate."
---

# Contributing

Issues and pull requests are welcome on
[GitHub](https://github.com/harshtitus/Redactify).

- Run `.\tools\verify_all.ps1` before proposing a change.
- Do not weaken or skip a test to make it pass.
- Claim only what you ran.
- Never attach a real document to an issue.

[`AGENTS.md`](https://github.com/harshtitus/Redactify/blob/main/AGENTS.md) holds the full rules, including the files that
must not be edited. They apply to people and AI coding agents alike.

## Editing this website

The pages are Markdown files in `website/`, built with
[Zensical](https://zensical.org). To preview:

```powershell
pip install -r requirements-docs.txt
zensical serve
```
