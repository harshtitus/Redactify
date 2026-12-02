# Brief: a lightweight local model for DEF-16 (future release)

Status: proposal for owner review. No product code. Builds on
`docs/research/DEF16_local_model_spike.md` (D-117, D-131). Spec of record:
`docs/REDACTIFY_TRD_1_4.md` §59.2.3.

## 1. Goal

Add an optional, fully offline model that proposes sensitive-text candidates
the rule engine misses: names, organisations and places in running text. The
model proposes and the user decides (TRD §17.1). It never redacts by itself.

## 2. Recommendation

Use a **small encoder-only entity-recognition model** run through `rten`, the
ONNX runtime the app already ships for OCR. Offer it as an **optional pack**,
not in the base installer. Do **not** use a generative LLM.

| Option | Verdict | Why |
|---|---|---|
| Encoder NER via `rten` (`dslim/bert-base-NER`, MIT) | **Recommended** | Shown to load and run in the app's own runtime (D-131): 107 ms load, median 15.7 ms per sentence, 427 MB peak memory, 16 of 16 on a small easy synthetic set. No new native dependency. |
| Smaller encoder (a distilled NER model, a small GLiNER checkpoint, INT8 quantisation) | **Evaluate first** | May cut the 431 MB size. Sizes, licences and accuracy are **not verified**; each needs its model card read and the D-131 load test repeated. |
| Generative LLM through a llama.cpp-style runtime | **Reject** | Adds a native runtime and gigabytes of weights; output is non-deterministic and hard to bound to character spans; conflicts with §17.1. |
| Python sidecar | **Reject** | The Python engine is not shipped (D-3, TRD §73). |

## 3. Constraints (non-negotiable)

- Runs offline from local files; no download at run time, no network, no telemetry (§54.6, §76.21).
- Licence permits redistribution in a closed build: MIT or Apache-2.0 on the model card only. Record the licence file's hash with the model. CC-BY-NC models are excluded (the spike excluded `piiranha-v1`).
- Output is a `Candidate` in the existing `scan_candidates` path (D-86): value stays in the backend, carries a confidence band, starts unticked unless the score is high.
- No value is logged. No model output reaches a log, a recovery file or an event.
- Verification stays independent of the model. A model miss is never reported as verified.

## 4. Owner decisions needed (not taken here)

1. **Distribution:** bundle in the installer (about 431 MB unquantised), or ship as an optional pack. The app makes no network calls, so a pack would have to be sideloaded by the user.
2. **Settings:** persisting an "AI-assisted word filtering" switch needs a new settings-file field (TRD §46, for example `enabled_features`). The Settings screen already lists the feature as Planned and disabled.
3. **Languages:** the candidate model is English only. Decide whether English-only is acceptable for the first release of the feature.
4. **Default state:** off by default is recommended; confirm.

## 5. Work plan

| Phase | Output | Exit test |
|---|---|---|
| A. Model selection | Table of 2 to 3 permissively licensed encoders with size, licence file hash, and rten load result | Each loads in rten 0.26; licence recorded |
| B. Evaluation set | Synthetic labelled set (no real personal data), several hundred sentences, per-label precision and recall against current rules plus candidate detection | Model improves recall on names without cutting precision below an agreed floor (owner sets it) |
| C. Production tokenizer | WordPiece tokenizer in Rust matching the reference tokenizer, with token-to-character offset mapping | Offsets reproduce the source text exactly on a golden set |
| D. Long text | Windowing for the 512-token limit, with overlap and span de-duplication | Spans across a window edge are found once |
| E. Integration | Model output becomes `Candidate`s through `scan_candidates`; frontend unchanged apart from the Settings switch | Existing candidate-review tests pass unchanged; new tests cover model off, on and missing |
| F. Packaging | Pack format, hash check on load, clear error if absent | App behaves identically with the pack removed |

Each phase is one change, verified before the next (AGENTS.md rule 5).

## 6. Risks

- **Accuracy on real documents is unknown.** The D-131 set was 8 sentences, English, capitalised, well formed. Phase B is the gate; do not build further without it.
- **Size and memory:** about 431 MB on disk and about 430 MB while loaded. Load the model lazily and release it after the scan.
- **Slower laptops:** the D-131 timings came from a Ryzen 9 9950X. Re-measure on a typical laptop before promising latency.
- **False confidence:** a user may read "AI checked" as "safe". Candidates must stay unticked below the threshold and the UI must say the model can miss values.
- **Scope creep:** the model finds names and places, not identifiers or amounts. Rules and presets remain the primary method.

## 7. Acceptance criteria for a first release of the feature

- Off by default; with it off, no model file is read and behaviour is unchanged.
- Works with no network and the pack removed or present.
- Every model candidate is reviewable and unticked unless high confidence.
- No candidate value appears in any log or event.
- Licence and hash of the shipped model are recorded.
- TRD §59.2.3 and §46 updated by the owner before the settings field is added.

## 8. Sources

- `docs/research/DEF16_local_model_spike.md`, including the D-131 experiment results.
- `docs/IMPLEMENTATION_DECISIONS.md` D-117 and D-131.
- Model cards and licences as cited in the spike (checked 2026-11-30). Smaller-model figures in this brief were **not** looked up and are marked unverified above.
