# Planning brief: build what the Redactify TRD describes and the software lacks

**For:** an LLM coding agent. Plan first; implement only items the owner has approved.

## Context
Redactify is an offline redaction desktop app (Rust/Tauri backend in `src-tauri/`, React/TS in `src/`, unshipped Python reference engine in `redactify/`). The spec of record is `docs/REDACTIFY_TRD_1_4.md`; read its "About this document" first. Decisions are in `docs/IMPLEMENTATION_DECISIONS.md` (latest: D-136). The work below is the register in TRD 72.1. As of 2026-11-30 no other unimplemented requirement is known, but the TRD has **not** been audited clause by clause against the code (task 0).

## Rules (from `AGENTS.md`, which you must read)
- Never edit protected files (TRD, `AGENTS.md`, `tests/fixtures/**`, `Archive/` and the rest of its list) without owner approval. Propose TRD wording and wait.
- Owner decisions are not yours: list options in five lines and stop. Do not weaken or skip tests; list any expectation change as old -> new -> reason and get approval.
- One change at a time; revert what does not work. Never commit, push or branch unless asked.
- Reproduce through the command path (`service::apply_redactions`), not `run_pipeline`. Check outputs with a reader independent of the app.
- No network use in the product. Synthetic test data only. Values must not reach the frontend or any log.
- Windows PowerShell; keep each file's line endings; no BOM. Gate: `.\tools\verify_all.ps1`. Claim only what you ran.
- Keep output short: counts and failing lines, never whole files or logs.

## For each approved item
1. Cite the TRD section; read the code. 2. Write a failing test. 3. Implement the smallest change. 4. Run the gate. 5. Add a D-n row. 6. Propose TRD edits: state the behaviour in the body and remove the 72.1 row.

## Task 0 (no approval needed, read-only)
Audit TRD sections 1-71 requirement by requirement. For each "must"/"shall": met (code and test), met but untested, not met, or unclear. Report only the last three, with file references. Do not fix.

## Work items (each needs an owner decision before code)
| Id | Build | Acceptance evidence | Decide first / blockers |
|---|---|---|---|
| DEF-1 | Dates in schedule context; XLSX project-register import (59.5) | Dates without context never proposed; XLSX import limits tested | Keyword list and window defaults |
| DEF-2 | `detection/` label-context and proximity rules, named validators (3.3.1, 59.2.3) | False-positive budget measured on a synthetic set | Check `Archive/` (D-110) before writing; reuse is the owner's call |
| DEF-5 | Rule `context` rules; match by `reference_list` name (13.0.2) | Command-path tests; `context` no longer refused | Needs DEF-2 design |
| DEF-6 | Better person-name detection; amount counter-examples; attributed quotations (59.3, 59.4) | `$1,250,000 project cost` proposed, `3 milestones` not | Rules or model (see DEF-16); never pre-ticked |
| DEF-9 | Operational log: codes and counts only (66) | Test that no document value reaches the log | Owner previously chose to keep deferred (D-125) |
| DEF-7 | OCR preprocessing (34) | A real read that fails without it | D-122 measured no gain; needs a failing scanned sample |
| DEF-4 | `analyse_evidence` (10.1) | Deterministic, local | Research item only (D-D) |
| DEF-13 | Split a shared tag into two entities (40.4) | Round trip | Needs a recovery-format change (format 4) |
| DEF-15 | PDF and image rehydration; original-pixel restore (37.5, 43.4) | Round trip with independent reader | Feasibility spike first; storing pixels grows the container |
| DEF-16 | Local model (59.2.3) | Larger evaluation, windowing past 512 tokens | See `docs/research/DEF16_local_model_spike.md`; installer size |
| DEF-17 | Signed rule packs (59.6) | Tampered and unknown-key packs refused | No signing approach agreed |
| DEF-18 | Tag position per entry (43.3) | Literal-tag source restores correctly | Format 4 only; format 3 is frozen |
| DEF-19, DEF-11 | Audit checkpoint; `audit/1`, `marker/1`, format 1-3 manifest; independent cryptographic review (48.5) | Rollback detected; review recorded | The review needs a human reviewer. The format 4 writer stays off until both are done |

## Suggested order
Task 0; then DEF-2 with DEF-5; DEF-1; DEF-6; then DEF-19 before DEF-11, DEF-13 and DEF-18 (format 4). Leave DEF-4, 7, 9, 15, 16 and 17 until the owner asks.

## Deliverable of your first reply
A plan: audit findings, the items you recommend, the decisions you need (five lines each), and the tests you will write. No code.
