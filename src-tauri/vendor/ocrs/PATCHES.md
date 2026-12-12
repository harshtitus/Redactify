# Redactify patches to ocrs 0.13.1

Upstream: https://github.com/robertknight/ocrs (crate `ocrs` 0.13.1 on crates.io).
Licence: `MIT OR Apache-2.0` (from the crate manifest). The crates.io package
ships no licence files; the licence terms are those of the upstream repository.

Why: upstream `TextChar` is `{ char, rect }`, so the recognition model's
confidence is discarded. Redactify needs a per-word score for TRD section 33
(high >= 0.90, medium >= 0.75, low < 0.75). Decision D-41.

What changed (every change is marked `REDACTIFY PATCH` in the source):

1. `src/text_items.rs`: `TextChar` gains `pub confidence: f32`; the `TextItem`
   trait gains `fn confidence(&self) -> f32` (mean of its characters'
   confidence); one unit test.
2. `src/recognition.rs`: `LineRecResult` gains `step_probs`, computed from the
   log-probability matrix the CTC decoder already receives
   (`exp(input_seq[[step.pos, step.label]])`), and stored on each `TextChar`.
3. `src/recognition.rs`: the import `use core::f32;` is removed, because it made
   `f32::NEG_INFINITY` name a constant that Rust 1.100 deprecates. Same value.

Nothing else is modified. No new dependency, no network use, no model change.
To upgrade `ocrs`: re-copy the new version, re-apply the edits above, and
run the ocrs unit tests and Redactify's `formats::ocr` tests.

## Licence files (2026-12-03)

The crates.io package of ocrs 0.13.1 ships no licence text, which MIT and
Apache-2.0 both require with redistributed source. `LICENSE-MIT.txt` and
`LICENSE-APACHE.txt` are copied unchanged from
https://github.com/robertknight/ocrs (branch `main`).
