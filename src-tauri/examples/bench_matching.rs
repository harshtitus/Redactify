//! Time rule matching over a document's segments, with and without the
//! literal automaton, for growing reference lists.
//!
//! Usage (PowerShell, repo root):
//!   $env:REDACTIFY_IN = "$PWD\test.docx"
//!   cargo run --release --manifest-path src-tauri/Cargo.toml --example bench_matching
//!
//! It measures the matcher only; it writes no document. Three paths are timed:
//!   per-segment  every rule compiled for every segment, no automaton (the
//!                behaviour before the compiled rule set)
//!   compiled     every rule compiled once per job, no automaton
//!   automaton    compiled once, plain literals searched by one automaton
//! The reference values are synthetic (`Refname000123 Testperson`), so they
//! do not occur in the text: the time is the cost of looking for them. The
//! built-in presets are included as they are in a job. Only counts and times
//! are printed, never text. A path whose previous size took longer than the
//! budget is skipped and reported as skipped.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use redactify_lib::engine::matcher::{find_matches_compiled, CompiledRules};
use redactify_lib::engine::pipeline::CancelToken;
use redactify_lib::models::{MatchType, RedactionRule, RuleCategory};

const BUDGET: Duration = Duration::from_secs(120);

fn reference_rules(count: usize) -> Vec<RedactionRule> {
    (0..count)
        .map(|position| RedactionRule {
            id: format!("reference:bench:{position:08}"),
            name: "Reference value in bench".to_string(),
            pattern: format!("Refname{position:06} Testperson"),
            match_type: MatchType::Literal,
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            category: RuleCategory::Custom,
            label: Some("PERSON".to_string()),
            reference_list: Some("bench".to_string()),
            ..Default::default()
        })
        .collect()
}

fn run(texts: &[String], rules: &[RedactionRule], path: &str) -> (Duration, usize) {
    let cancel = CancelToken::new();
    let started = Instant::now();
    let mut spans = 0;
    match path {
        "per-segment" => {
            for text in texts {
                let set = CompiledRules::without_automaton(rules);
                spans += find_matches_compiled(text, &set, &cancel)
                    .expect("match")
                    .len();
            }
        }
        "compiled" => {
            let set = CompiledRules::without_automaton(rules);
            for text in texts {
                spans += find_matches_compiled(text, &set, &cancel)
                    .expect("match")
                    .len();
            }
        }
        _ => {
            let set = CompiledRules::new(rules);
            for text in texts {
                spans += find_matches_compiled(text, &set, &cancel)
                    .expect("match")
                    .len();
            }
        }
    }
    (started.elapsed(), spans)
}

fn main() {
    let input = PathBuf::from(std::env::var("REDACTIFY_IN").expect("set REDACTIFY_IN"));
    let mut adapter = redactify_lib::formats::select_adapter(&input).expect("adapter");
    adapter.open().expect("open");
    let texts: Vec<String> = adapter.segments().into_iter().map(|s| s.content).collect();
    let chars: usize = texts.iter().map(|t| t.chars().count()).sum();
    println!("segments={} chars={chars}", texts.len());

    let mut presets = Vec::new();
    for id in ["pii", "financial", "credential", "legal", "project"] {
        presets.extend(redactify_lib::presets::rules_for(id).expect("preset"));
    }
    println!("preset_rules={}", presets.len());

    let paths = ["per-segment", "compiled", "automaton"];
    let mut over_budget = [false; 3];
    for count in [0usize, 100, 1_000, 10_000, 100_000] {
        let mut rules = presets.clone();
        rules.extend(reference_rules(count));
        let mut results = Vec::new();
        for (index, path) in paths.iter().enumerate() {
            if over_budget[index] {
                results.push(format!("{path}=skipped"));
                continue;
            }
            let (elapsed, spans) = run(&texts, &rules, path);
            over_budget[index] = elapsed > BUDGET;
            results.push(format!("{path}={}ms spans={spans}", elapsed.as_millis()));
        }
        println!("reference_values={count:>6}  {}", results.join("  "));
    }
}
