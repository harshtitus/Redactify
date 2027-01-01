//! TRD 59.8: the app keeps a last good copy of the user's preset words in
//! `preset-words.json`. A broken `.txt` leaves that copy in use and says exactly
//! why; a missing `.txt` is recreated from it; an emptied one removes the words.
//! One test binary, one test: it points the process at a temporary
//! configuration directory. Synthetic words only.

use redactify_lib::commands::document::Session;
use redactify_lib::commands::rules::load_presets_impl;
use serde_json::Value;

fn pii() -> Value {
    let presets =
        load_presets_impl(&Session::with_folder(std::env::temp_dir())).expect("presets load");
    presets["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "pii")
        .unwrap()
        .clone()
}

fn patterns(preset: &Value) -> String {
    preset["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["id"].as_str().unwrap().contains(":extra-words-"))
        .map(|r| r["pattern"].as_str().unwrap().to_string())
        .collect()
}

fn problem(preset: &Value) -> String {
    preset["extra_words_problem"]
        .as_str()
        .expect("a warning")
        .to_string()
}

#[test]
fn the_last_good_copy_survives_a_broken_or_missing_file() {
    let config = tempfile::tempdir().expect("config");
    std::env::set_var("REDACTIFY_CONFIG_DIR", config.path());
    let txt = config.path().join("presets").join("pii.txt");
    let store = config.path().join("preset-words.json");
    let stored = || -> Value {
        serde_json::from_str(&std::fs::read_to_string(&store).expect("store")).expect("valid JSON")
    };

    pii();
    std::fs::write(&txt, "Zebrafox\nQuietharbour\n").unwrap();
    let good = pii();
    assert!(good["extra_words_problem"].is_null());
    assert_eq!(
        stored()["presets"]["pii"],
        serde_json::json!(["Zebrafox", "Quietharbour"])
    );

    // A broken line: the saved words stay in use and the warning is exact.
    std::fs::write(&txt, "# mine\nNewword\nbad\u{7}word\n").unwrap();
    let broken = pii();
    let warning = problem(&broken);
    for part in [
        "pii.txt",
        "line 3",
        "control character",
        "2 words saved earlier",
    ] {
        assert!(warning.contains(part), "{part}: {warning}");
    }
    assert!(
        !warning.contains("Newword") && !warning.contains("Zebrafox"),
        "no word is repeated"
    );
    assert_eq!(broken["extra_words"], 2);
    assert!(patterns(&broken).contains("Zebrafox") && !patterns(&broken).contains("Newword"));
    assert_eq!(
        stored()["presets"]["pii"].as_array().unwrap().len(),
        2,
        "the copy is not replaced"
    );

    std::fs::write(&txt, [b"ok\n".as_slice(), &[0xff, 0xfe]].concat()).unwrap();
    let warning = problem(&pii());
    assert!(
        warning.contains("line 2") && warning.contains("UTF-8"),
        "{warning}"
    );

    std::fs::write(&txt, format!("ok\n{}\n", "x".repeat(101))).unwrap();
    let warning = problem(&pii());
    assert!(
        warning.contains("line 2") && warning.contains("100 characters"),
        "{warning}"
    );

    // A missing file is recreated from the saved copy.
    std::fs::remove_file(&txt).unwrap();
    let restored = pii();
    assert_eq!(restored["extra_words"], 2);
    assert!(problem(&restored).contains("missing"));
    let text = std::fs::read_to_string(&txt).expect("recreated");
    assert!(text.contains("Zebrafox") && text.contains("Quietharbour"));
    assert!(
        pii()["extra_words_problem"].is_null(),
        "the recreated file reads cleanly"
    );

    // A fixed file replaces the saved copy; an emptied one removes the words.
    std::fs::write(&txt, "Onlyone\n").unwrap();
    assert_eq!(pii()["extra_words"], 1);
    assert_eq!(stored()["presets"]["pii"], serde_json::json!(["Onlyone"]));
    std::fs::write(&txt, "# nothing\n").unwrap();
    assert_eq!(pii()["extra_words"], 0);
    std::fs::remove_file(&txt).unwrap();
    let empty = pii();
    assert_eq!(empty["extra_words"], 0);
    assert!(
        empty["extra_words_problem"].is_null(),
        "nothing was lost, so nothing to warn about"
    );

    // A broken saved copy never stops the app.
    std::fs::write(&store, "{ not json").unwrap();
    std::fs::write(&txt, "Fresh\n").unwrap();
    assert_eq!(pii()["extra_words"], 1);
    assert_eq!(stored()["presets"]["pii"], serde_json::json!(["Fresh"]));
    std::fs::write(&store, "{ not json").unwrap();
    std::fs::write(&txt, "a\u{7}\n").unwrap();
    let nothing = pii();
    assert_eq!(nothing["extra_words"], 0);
    assert!(
        problem(&nothing).contains("no words saved earlier"),
        "{}",
        problem(&nothing)
    );

    std::env::remove_var("REDACTIFY_CONFIG_DIR");
}
