//! Tauri build script.
//!
//! Generates the capability schema and embeds the window icon. It performs no
//! network access and downloads nothing at build time.

fn main() {
    tauri_build::build();
}
