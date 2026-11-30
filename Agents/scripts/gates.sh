#!/usr/bin/env bash
# Standing gates. Must pass before every commit. Protected: do not edit.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== protected files unchanged";  sha256sum -c PROTECTED.sha256 --quiet
echo "== fixtures integrity";         (cd tests/fixtures && sha256sum -c CHECKSUMS.sha256 --quiet)
echo "== fixtures match oracle";      python3 tests/fixtures/reference_oracle.py --check

echo "== no stub macros"
if grep -rnE 'todo!\(|unimplemented!\(' crates src-tauri/src 2>/dev/null; then
  echo "FAIL: todo!/unimplemented! found (AGENTS.md rule 2)"; exit 1
fi
echo "== no ignored tests"
if grep -rnE '#\[ignore' crates src-tauri/src 2>/dev/null; then
  echo "FAIL: #[ignore] found (AGENTS.md section 4)"; exit 1
fi

if [ -f Cargo.toml ]; then
  echo "== rust fmt";    cargo fmt --all -- --check
  echo "== rust clippy"; cargo clippy --workspace --all-targets -- -D warnings
  echo "== rust test";   cargo test --workspace
fi
if [ -f package.json ]; then
  echo "== frontend";    npm run lint && npm run typecheck && npm test
fi
echo "ALL GATES PASSED"
