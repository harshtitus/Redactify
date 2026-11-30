# Redactify — regenerate the deterministic test fixtures (spec §37).
#
# Thin wrapper over tools/generate_fixtures.py, which generates the synthetic
# regression corpus under tests/fixtures/ deterministically. Run from the
# repository root:
#
#   powershell -ExecutionPolicy RemoteSigned -File scripts/generate-test-documents.ps1
#   # verify the manifest afterwards:
#   .\.venv\Scripts\python.exe tools\generate_fixtures.py --check

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
Push-Location $repo
try {
    & .\.venv\Scripts\python.exe tools\generate_fixtures.py @args
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}
