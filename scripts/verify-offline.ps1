# Redactify: network-activity review (TRD 3.1, THREAT_MODEL T-11).
#
# Thin wrapper over tools/verify_offline.py, which the full gate also runs. Kept
# because the TRD and the security documents name this script. Run
# `npm run build` first; the check reads dist/.
#
#   powershell -ExecutionPolicy RemoteSigned -File scripts/verify-offline.ps1

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
Push-Location $repo
try {
    & .\.venv\Scripts\python.exe tools\verify_offline.py
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}
