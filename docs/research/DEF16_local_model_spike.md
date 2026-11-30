# DEF-16 research spike: a local model for contextual classification

Status: research only (D-D = A, confirmed by D-117). No product code. Date: 2026-11-30.

## Question

Could Redactify add a model that runs on the user's machine and proposes
sensitive-text candidates the rule engine misses, such as names and
organisations in running text (TRD §59.2.3)? Any such model must keep the
product's guarantees:
- nothing leaves the machine (§54.6, §76.21);
- the model proposes and the user decides (§17.1);
- no value is logged.

## Constraints a candidate must meet

| Constraint | Source |
|---|---|
| Runs fully offline from files bundled with the app, with no download at first use | §54.6, AGENTS.md |
| Licence allows redistribution inside a commercial or closed build | owner |
| Runs in Rust inside the Tauri backend, not a Python sidecar (the Python engine is not shipped, D-3) | §3, §73 |
| Its output is a candidate, shown unticked below a threshold, never a redaction by itself | §17.1 |
| Install size and latency are acceptable on an ordinary laptop | product |

## Candidates found

| Model | What it detects | Licence (as published) | ONNX available | Notes |
|---|---|---|---|---|
| `dslim/bert-base-NER` | person, organisation, location, misc (CoNLL-2003) | MIT | Yes: `onnx/model.onnx` in the repo (about 431 MB), plus Optimum and Protect AI conversions | English only; general NER, not PII-specific |
| `urchade/gliner_multi_pii-v1` (GLiNER) | zero-shot entity types, including PII labels | Apache-2.0 for the PII model; the earlier GLiNER v0/v1 checkpoints are CC-BY-NC-4.0 | Community ONNX exports exist; licence fields must be checked per export | Multilingual; the label set is chosen at run time; span decoding is more complex than token classification |
| `iiiorg/piiranha-v1-detect-personal-information` | 17 PII types, 6 languages | CC-BY-NC-ND-4.0 on the model card (some articles say MIT; the model card is authoritative) | — | **Excluded:** non-commercial and no-derivatives |

## Runtime

The app already ships `rten`, the Rust ONNX runtime behind the vendored `ocrs`
OCR (§35). Reusing it would add no new native dependency. Open points that
were not verified:
- **Operators:** rten says it supports most ONNX operators. A BERT export may
  need operators or `int64` inputs that rten converts to `i32`. That has to be
  tested by loading the model, and was not.
- **Speed:** rten is less optimised than ONNX Runtime. The `ort` crate (ONNX
  Runtime) is the alternative, but it adds a large native library to every
  installer.
- **Tokenizer:** BERT needs a WordPiece tokenizer in Rust (for example the
  `tokenizers` crate), plus a map from tokens back to character offsets so
  that each candidate's span lands on the source text.

## Fit with the product

- A model output becomes a `Candidate` in the existing review path (`scan_candidates`, D-86). Its value stays in the backend, it carries a confidence band, and it starts unticked unless the score is high. Nothing new reaches the frontend.
- The model files would add 100–450 MB to the installer, unless the model ships as an optional download. That would need a separate decision, because the app makes no network calls.
- Evaluation needs a synthetic labelled set (no real personal data), scored for precision and recall per label against the current rules plus candidate detection. Without that, a model can't be shown to help.

## Recommendation

1. Keep DEF-16 deferred for release 1.
2. If it is taken up, run the experiment first:
   - load the MIT `bert-base-NER` ONNX file in `rten` in a throwaway example;
   - measure the operators it needs, its load time, its throughput and its memory use;
   - score it on a synthetic set.

   Only then decide between bundling it, offering it as an optional pack, or dropping it.
3. Use only models whose model card gives a permissive licence (MIT or Apache-2.0), and record the licence file's hash with the bundled model.

## Sources

- [dslim/bert-base-NER](https://huggingface.co/dslim/bert-base-NER/tree/main/onnx), [Optimum ONNX conversion](https://huggingface.co/optimum/bert-base-NER), [Protect AI ONNX conversion](https://huggingface.co/protectai/bert-base-NER-onnx/blob/main/README.md)
- [GLiNER introduction (model licences)](https://urchade.github.io/GLiNER/intro.html), [Presidio GLiNER sample](https://microsoft.github.io/presidio/samples/python/gliner), [gliner2 PII ONNX export](https://huggingface.co/DanKau/gliner2-pii-onnx)
- [piiranha-v1 model card](https://huggingface.co/iiiorg/piiranha-v1-detect-personal-information)
- [rten on docs.rs](https://docs.rs/crate/rten), [ort on docs.rs](https://docs.rs/crate/ort)

The licences come from the model cards as published on 2026-11-30. Nothing was downloaded or run.

## Experiment result (2026-11-30, D-131)

Run with the owner's approval of the one-off download. The model is
`dslim/bert-base-NER` `onnx/model.onnx` (MIT, from the model card), SHA-256
`963039B81EEC5B33E23D84826CCDF1E8F8ADA776F320E692113034CFAE384617`, 431 MB. It is
kept in `out_review/def16/`, which git ignores, and was never added to the
application. The harness is a separate throwaway crate (`out_review/def16/exp`, rten 0.26.0,
the version the app already ships, release build). It has a minimal
WordPiece tokenizer written for the spike.

| Measure | Result |
|---|---|
| Load in rten (`onnx_format`) | Loaded; every operator supported. Inputs `input_ids`, `attention_mask` and `token_type_ids` accepted as `i32` |
| Load time | 107 ms |
| Latency per sentence (8 to 15 words) | median 15.7 ms, max 17.8 ms |
| Peak working set | 427 MB |
| Synthetic set (8 sentences, 16 labelled person, organisation and place entities, one sentence with none) | 16 of 16 found, 0 false positives |

The numbers come from one run on one machine, an AMD Ryzen 9 9950X (16 cores), a fast desktop CPU, so an ordinary laptop will be slower. The synthetic set is small,
English and easy (capitalised, well-formed names), so it shows that the model runs.
It is **not** evidence of accuracy on real documents. The model is English only
(CoNLL-2003). It finds person, organisation, location and miscellaneous names,
not identifiers or amounts.

### What this changes

- Feasibility is shown: the existing runtime can run the model offline with no
  new native dependency, at a speed that suits candidate review.
- Shipping it would add about 431 MB to the installer and about 430 MB of
  memory while loaded. A production tokenizer must match BERT's exactly. Its
  output would enter candidate review as `person`, `organisation` or `place`
  candidates, never pre-ticked by default.
- Still open before any build decision: a larger synthetic and real-world
  evaluation, behaviour on long segments (the model's 512-token limit means
  text must be windowed), non-English text, and whether the size is acceptable
  or the model should be an optional pack.
