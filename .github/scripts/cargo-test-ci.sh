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
log="$(mktemp)"
if cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast -- --exact "${skips[@]}" 2>&1 | tee "$log"; then
  exit 0
fi
# Repeat the failures as one annotation, which can be read without opening the
# log. `%0A` is a line break in a workflow command.
failures="$(awk '/panicked at/ {left = 4} /^test .* FAILED/ || /^error/ || left-- > 0' "$log" |
  head -n 60 | tr -d '\r' | sed 's/%/%25/g' | awk '{printf "%s%%0A", $0}')"
echo "::error title=Rust tests failed::${failures}"
exit 1
