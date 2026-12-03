#!/usr/bin/env bash
# Run every Rust test except those listed in .github/ci-skipped-tests.txt.
set -euo pipefail

skips=()
while IFS= read -r line || [ -n "$line" ]; do
  line="${line%$'\r'}"
  case "$line" in '' | '#'*) continue ;; esac
  skips+=(--skip "$line")
done < .github/ci-skipped-tests.txt

echo "Skipping $((${#skips[@]} / 2)) test(s) that need uncommitted reference documents."
cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast -- --exact "${skips[@]}"
