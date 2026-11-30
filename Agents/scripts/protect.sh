#!/usr/bin/env bash
# HUMAN-ONLY: regenerate PROTECTED.sha256 after you intentionally change a protected file.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd tests/fixtures && python3 reference_oracle.py)
sha256sum AGENTS.md docs/REDACTIFY_TRD.md docs/V1_SCOPE.md docs/MILESTONES.md \
  config/default-presets.json scripts/gates.sh tests/fixtures/CHECKSUMS.sha256 > PROTECTED.sha256
echo "PROTECTED.sha256 updated"
