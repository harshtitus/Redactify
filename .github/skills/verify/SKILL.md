---
name: verify
description: "Run the Redactify verification gate and report PASS or FAIL per check. Read-only: reports, never fixes."
disable-model-invocation: true
argument-hint: "optional: -Quick to skip the test suites"
---
Run the Redactify verification gate and report the result. Do not fix anything.

1. From the repo root, run `.\tools\verify_all.ps1`. If the user typed arguments
   after `/verify`, pass them through (`-Quick` skips the test suites).
2. Do not run the individual commands yourself. The script already runs them and
   prints one line per check plus up to 15 lines for each failure.
3. If the script cannot start (not recognised, execution policy, missing
   `.venv` or `cargo`), say which and stop. Do not work around it.

Reply in exactly this shape, and nothing else:

**Result:** PASS or FAIL

| Check | Status |
|---|---|
| (one row per line the script printed: py-syntax, cargo-check, tsc, cargo-test, pytest, protected-diff) | PASS / FAIL / CHANGED / SKIP / not run |

**Failures:** for each failing check, one line: the first error with `file:line`
if the output has one, copied exactly. Quote only the failing lines, never the
whole log.

**Next:** one line.
- Syntax, compile or type errors: name the file and line to fix.
- A failing test: name the test and say it needs diagnosing.
- `protected-diff CHANGED`: say which file; expected only if the user edited it.
- `protected-diff SKIP`: say the protected files are not being checked and why.
- All PASS: "gate is clean".

If a redaction output looks wrong (words not filtered, wrong tags, layout
shift), suggest switching to the Redactify Output Troubleshooter agent. Do not
start diagnosing it here.
