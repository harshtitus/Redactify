//! Export the built-in preset definitions to `presets/*.json`.
//!
//! Decision D-08 in `docs/IMPLEMENTATION_DECISIONS.md`: the compiled tables in
//! `presets.rs` are the one source of truth, and the JSON files under
//! `presets/` are generated from them so the definitions can be imported by
//! other tooling without a second hand-maintained copy. Run with:
//!
//! ```text
//! cargo run --example export_presets
//! ```
//!
//! `src-tauri/tests/presets_data.rs` guards the files against drift.

use redactify_lib::presets::PRESETS;

use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let presets_dir = manifest
        .parent()
        .expect("manifest has a parent")
        .join("presets");
    fs::create_dir_all(&presets_dir).expect("create presets dir");

    for preset in PRESETS {
        let rules = redactify_lib::presets::rules_for(preset.id).expect("preset materialises");
        let document = serde_json::json!({
            "schema_version": 1,
            "id": preset.id,
            "name": preset.name,
            "description": preset.description,
            "rules": rules,
        });
        let pretty = serde_json::to_string_pretty(&document).expect("serialise preset");
        let path = presets_dir.join(format!("{}.json", preset.id));
        fs::write(&path, pretty + "\n").expect("write preset file");
        println!("wrote {}", path.display());
    }
}
