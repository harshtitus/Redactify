//! Redactify desktop entry point.
//!
//! The binary does nothing except start the Tauri runtime and register the
//! command surface. All processing lives in the library so it can be unit
//! tested with `cargo test` without a windowing environment.

// Release builds abort on panic rather than unwinding (see Cargo.toml), which
// keeps a malformed document from leaving a partially unwound state. That makes
// this attribute meaningful only in release.
#![cfg_attr(not(debug_assertions), deny(warnings))]
// Without this Windows builds a console-subsystem executable and opens a
// terminal beside the app. Debug builds keep the console for log output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    redactify_lib::run()
}
