//! Requirement: TRD §54.6 (detection and reference data).
//!
//! Evaluation harness for candidate detection.
//!
//! A detector set that nobody measures drifts. This harness runs the detectors
//! over a small labelled corpus defined below and reports recall and precision
//! at three thresholds, so a change that trades away recall for a tidier list
//! is visible as a number rather than as an opinion.
//!
//! **Recall is the headline metric.** A missed sensitive value is a disclosure;
//! a spurious candidate is an unticked checkbox the user scrolls past. The
//! assertion at the bottom therefore guards recall, and precision is reported
//! for information.
//!
//! The corpus is synthetic and lives here rather than under `tests/fixtures/`:
//! every name, address and identifier is invented, and no value from `test.docx`
//! or `test.pdf` appears. Run with `--nocapture` to see the table:
//!
//! ```text
//! cargo test --manifest-path src-tauri/Cargo.toml --test candidates_eval -- --nocapture
//! ```

use redactify_lib::engine::candidates::{find_candidates, Candidate, CandidateOptions};

/// One synthetic document and the values a reviewer would call sensitive.
struct Document {
    name: &'static str,
    text: &'static str,
    /// Values the detectors are expected to find. The recall denominator.
    gold: &'static [&'static str],
    /// Values a reviewer would call sensitive that this detector set cannot
    /// find, because they need a named-entity model rather than a pattern.
    ///
    /// Recorded rather than omitted: a corpus that quietly dropped the values
    /// the detectors miss would report a recall of 1.0 and mean nothing. These
    /// are asserted to STILL be missed, so adding a model later fails the test
    /// and asks for the corpus to be updated instead of leaving a stale claim.
    known_miss: &'static [&'static str],
}

/// The thresholds the harness reports at.
const THRESHOLDS: [f32; 3] = [0.3, 0.5, 0.8];

/// Recall at 0.5 recorded on the first passing run.
///
/// The floor, not a target: a change that pushes recall at the default
/// threshold below this has lost sensitive values that the detectors used to
/// find, and that is a regression whatever else improved.
///
/// Measured on the first passing run as 13 of 15 gold values, i.e. 0.8667. The
/// two missed are `AB-1234` and `ISO9001`, both of which score 0.4 as shape-only
/// signals and so sit below the default threshold by design.
const RECALL_AT_0_5_FLOOR: f32 = 0.8666;

/// The labelled corpus.
///
/// Deliberately mixed. Some documents are the easy case for a shape detector
/// (an address, a card number); some need context (a name after an honorific, a
/// code name after a trigger); some need the acronym algorithm. Two documents
/// hold nothing sensitive at all, which is where precision is decided: a
/// detector that proposes ordinary prose shows up as a precision loss rather
/// than passing unnoticed.
const CORPUS: &[Document] = &[
    Document {
        name: "meeting minutes",
        text: "Sigrid Halvorsen opened the meeting. Contact: Sigrid Halvorsen. \
               Ring 0412 345 678 to confirm. The minutes went to \
               sigrid.halvorsen@example.org.",
        gold: &[
            "Sigrid Halvorsen",
            "0412 345 678",
            "sigrid.halvorsen@example.org",
        ],
        known_miss: &[],
    },
    Document {
        name: "programme note",
        text: "The Northern Rivers Alliance (NRA) will report on Project Kestrel. \
               The card on file is 4242 4242 4242 4242.",
        gold: &[
            "Northern Rivers Alliance",
            "NRA",
            "Kestrel",
            "4242 4242 4242 4242",
        ],
        known_miss: &[],
    },
    Document {
        name: "personnel annex",
        text: "Prof. Anneke Vos signed the annex. The credential was shared to \
               a.vos@example.org and to Bram Otten.",
        gold: &["Anneke Vos", "a.vos@example.org"],
        // A bare name in the middle of a sentence, with no honorific, no label
        // and no matching email local part to boost it. Nothing short of a
        // named-entity model finds this, and none is in scope.
        known_miss: &["Bram Otten"],
    },
    Document {
        name: "operations log",
        text: "Operation Bluefin begins Tuesday. Reference AB-1234 covers the \
               shipment, and ISO9001 applies.",
        gold: &["Bluefin", "AB-1234", "ISO9001"],
        known_miss: &[],
    },
    Document {
        name: "ordinary prose",
        text: "The report describes the total cost and the proposal. Meeting notes \
               follow. The team agreed the process was sound and the budget held.",
        gold: &[],
        known_miss: &[],
    },
    Document {
        name: "roster",
        text: "Dr Ivan Petrov met Ms Leila Haddad. Both signed the register. \
               Card 4242424242424241 was declined.",
        gold: &["Ivan Petrov", "Leila Haddad", "4242424242424241"],
        known_miss: &[],
    },
    Document {
        name: "heading only",
        text: "QUARTERLY SUMMARY\nThe ministry reported growth and the annex was \
               attached.",
        gold: &[],
        known_miss: &[],
    },
];

/// True when a candidate reports this gold value.
fn reports(candidates: &[Candidate], gold: &str) -> bool {
    candidates.iter().any(|candidate| {
        candidate.value.eq_ignore_ascii_case(gold)
            || candidate
                .variants
                .iter()
                .any(|variant| variant.eq_ignore_ascii_case(gold))
    })
}

/// Recall and precision over the whole corpus at one threshold.
///
/// Recall counts gold values that no candidate reported. Precision counts
/// candidates that match no gold value in their document. A document with no
/// candidates and no gold values contributes nothing to either, which is the
/// honest reading: it was not a test of either.
fn measure(threshold: f32) -> (f32, f32, usize, usize) {
    let mut found_gold = 0usize;
    let mut total_gold = 0usize;
    let mut true_positives = 0usize;
    let mut proposed = 0usize;

    for document in CORPUS {
        let candidates = find_candidates(
            &[document.text],
            &CandidateOptions {
                min_score: threshold,
                ..CandidateOptions::default()
            },
        );

        total_gold += document.gold.len();
        proposed += candidates.len();

        for gold in document.gold {
            if reports(&candidates, gold) {
                found_gold += 1;
            }
        }
        for candidate in &candidates {
            if document
                .gold
                .iter()
                .any(|gold| reports(std::slice::from_ref(candidate), gold))
            {
                true_positives += 1;
            }
        }
    }

    let recall = if total_gold == 0 {
        1.0
    } else {
        found_gold as f32 / total_gold as f32
    };
    let precision = if proposed == 0 {
        1.0
    } else {
        true_positives as f32 / proposed as f32
    };

    (recall, precision, found_gold, total_gold)
}

#[test]
fn candidate_detection_recall_and_precision() {
    let mut measured = Vec::new();

    println!();
    println!(
        "{:<8} {:<10} {:<11} {:<20}",
        "min", "recall", "precision", "gold found"
    );
    for threshold in THRESHOLDS {
        let (recall, precision, found, total) = measure(threshold);
        println!(
            "{:<8.2} {:<10.3} {:<11.3} {:<20}",
            threshold,
            recall,
            precision,
            format!("{found}/{total}")
        );
        measured.push((threshold, recall, precision));
    }
    println!();

    // `THRESHOLDS` is ascending, so recall must be non-increasing across it: a
    // lower threshold can only add candidates, never remove one. A rise as the
    // threshold rises would mean the sort or the truncation is keeping a
    // candidate that a stricter scan had dropped.
    for pair in measured.windows(2) {
        let (lower_threshold, stricter) = (pair[0], pair[1]);
        assert!(
            stricter.1 <= lower_threshold.1,
            "recall rose from {} at {} to {} at {}, which no filter can do",
            lower_threshold.1,
            lower_threshold.0,
            stricter.1,
            stricter.0
        );
    }

    let recall_at_default = measured
        .iter()
        .find(|(threshold, _, _)| (*threshold - 0.5).abs() < f32::EPSILON)
        .map(|(_, recall, _)| *recall)
        .expect("0.5 is one of the reported thresholds");

    assert!(
        recall_at_default >= RECALL_AT_0_5_FLOOR,
        "recall at 0.5 is {recall_at_default}, below the recorded floor of \
         {RECALL_AT_0_5_FLOOR}: the detectors have lost sensitive values they \
         used to find"
    );
}

#[test]
fn every_gold_value_is_found_at_the_lowest_threshold_or_named() {
    // At 0.3 the detectors should find essentially everything the corpus calls
    // sensitive. A gold value missed even here is a detector gap, not a
    // threshold choice, so this names it.
    let mut missed = Vec::new();

    for document in CORPUS {
        let candidates = find_candidates(
            &[document.text],
            &CandidateOptions {
                min_score: 0.3,
                ..CandidateOptions::default()
            },
        );
        for gold in document.gold {
            if !reports(&candidates, gold) {
                missed.push(format!("{}: {gold}", document.name));
            }
        }
    }

    assert!(missed.is_empty(), "detectors found nothing for: {missed:?}");
}

#[test]
fn the_documented_misses_are_still_missed() {
    // Pins the limitation instead of hiding it. If a detector is added that
    // finds these, this fails and asks for the value to move into `gold`, so
    // the recorded recall cannot quietly understate what the engine does.
    let mut found = Vec::new();

    for document in CORPUS {
        let candidates = find_candidates(
            &[document.text],
            &CandidateOptions {
                min_score: 0.3,
                ..CandidateOptions::default()
            },
        );
        for miss in document.known_miss {
            if reports(&candidates, miss) {
                found.push(format!("{}: {miss}", document.name));
            }
        }
    }

    assert!(
        found.is_empty(),
        "these were recorded as undetectable but are now found: {found:?} — \
         move them from `known_miss` to `gold` and raise the floor"
    );
}

#[test]
fn ordinary_prose_produces_no_confident_candidates() {
    // The precision guard. A detector that fires on plain English would make
    // the review list useless, and this is the document that would show it.
    let ordinary = CORPUS
        .iter()
        .find(|document| document.name == "ordinary prose")
        .expect("the corpus holds the prose document");

    let candidates = find_candidates(&[ordinary.text], &CandidateOptions::default());
    let values: Vec<&str> = candidates
        .iter()
        .map(|candidate| candidate.value.as_str())
        .collect();

    assert!(
        candidates.is_empty(),
        "ordinary prose must not be proposed at the default threshold; got {values:?}"
    );
}
