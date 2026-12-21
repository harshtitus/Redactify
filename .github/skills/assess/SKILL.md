---
name: assess
description: "Assess Redactify as a whole: security, usability and processing, with each finding reproduced and rated. Writes one report and changes nothing else."
disable-model-invocation: true
argument-hint: "optional: an area (security, UI, processing) or 'since <commit>'"
---
Assess the software and write one report. Fix nothing. `AGENTS.md` applies.

1. **Scope.** With `since <commit>`, cover the files changed since then
   (`git diff --stat <commit>`) and the open findings of the newest
   `docs/Reports/*_software_review_*.md`, if there is one. That folder is local
   only. Otherwise cover `src-tauri/`, `src/`, and `redactify/` with `tools/`.
2. **Security.** Check the claims in `docs/SECURITY_MODEL.md` and
   `tests/security_test_matrix.md` against the code.
3. **Usability.** Follow what a new user does: open, add rules, preview, redact,
   verify, restore. Check that what the screen shows is what the job does.
4. **Processing.** Run real jobs through the command path (`--example gui_job`,
   with `REDACTIFY_RESTORE_OUT` set) and compare the restored file with the source.
5. **Prove each finding.** Reproduce it, or cite a `file:line` you read this
   session. Never carry over an old finding without checking it again. Anything
   else goes under "not verified".
6. **Rate it** by likelihood and impact:

| Rating | Meaning |
|---|---|
| Critical | A likely case leaks a value or loses data, with no warning |
| High | A leak, data loss or unusable output in a less common case |
| Medium | Misleading or slow, with a workaround |
| Low | Cosmetic, or unlikely with little effect |

Read files over 50 KB by search and line ranges, not whole.

Write `docs/Reports/DDMMYYYY_software_review.md`: the request, the scope, then one
table per area (rating, finding, evidence, suggested fix), what was not verified,
and the sources. Reply with the count per rating and the three worst findings.
