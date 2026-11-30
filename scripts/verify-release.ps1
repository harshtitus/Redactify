# Redactify — release verification (spec §42 build verification loop).
#
# Runs the full frontend + Rust verification suite used before a release:
# builds, tests, lint, formatting, offline review. Run from the repository
# root:
#
#   powershell -ExecutionPolicy RemoteSigned -File scripts/verify-release.ps1

$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$failed = $false

function Run-Step([string]$name, [scriptblock]$command) {
    Write-Host ""
    Write-Host "=== $name ===" -ForegroundColor Cyan
    & $command
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $name (exit $LASTEXITCODE)" -ForegroundColor Red
        $script:failed = $true
    } else {
        Write-Host "PASSED: $name" -ForegroundColor Green
    }
}

Push-Location $repo
try {
    Run-Step "Frontend build" { npm run build }
    Run-Step "Frontend tests"  { npm test }
    Run-Step "Frontend lint"   { npm run lint }
    Run-Step "Frontend format" { npm run format:check }

    Set-Location (Join-Path $repo "src-tauri")
    Run-Step "Rust tests"      { cargo test }
    Run-Step "Rust clippy"     { cargo clippy --all-targets -- -D warnings }
    Run-Step "Rust format"     { cargo fmt -- --check }
    Run-Step "Rust e2e probes" { cargo test -- --ignored }
    Set-Location $repo

    Run-Step "Offline review"  { powershell -ExecutionPolicy RemoteSigned -File (Join-Path $PSScriptRoot "verify-offline.ps1") }
} finally {
    Pop-Location
}

Write-Host ""
if ($failed) {
    Write-Host "RELEASE VERIFICATION FAILED — see the failed steps above." -ForegroundColor Red
    exit 1
}
Write-Host "RELEASE VERIFICATION PASSED." -ForegroundColor Green
exit 0
