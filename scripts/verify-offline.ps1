# Redactify — network-activity review (spec §3.1, THREAT_MODEL T-11).
#
# Verifies that the production frontend bundle introduces no network
# behaviour: no remote script/style/font sources, no CDN references and no
# HTTP client in the linked Rust code. Run from the repository root:
#
#   powershell -ExecutionPolicy RemoteSigned -File scripts/verify-offline.ps1

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$failures = @()

function Add-Failure([string]$message) { $script:failures += $message }

# 1. dist/ must exist (built frontend).
$dist = Join-Path $repo "dist"
if (-not (Test-Path $dist)) {
    Add-Failure "dist/ is missing; run `npm run build` first."
}

# 2. No remote URLs in the production bundle.
#
# Allowed exceptions are inert string constants shipped inside library code,
# not fetch targets: React's error-decoder URL (reactjs.org) and a zustand
# discussion link (github.com/pmndrs) appear inside error messages and are
# never requested at runtime. The CSP in tauri.conf.json additionally blocks
# every non-IPC connection.
if (Test-Path $dist) {
    $remotePattern = "https?://(?!ipc\.localhost|localhost|schema\.tauri\.app|www\.w3\.org|registry\.npmjs\.org|reactjs\.org|github\.com/pmndrs)"
    $hits = Get-ChildItem $dist -Recurse -Include *.js,*.html,*.css |
        Select-String -Pattern $remotePattern -AllMatches
    if ($hits) {
        Add-Failure ("Remote URL(s) found in dist/: " +
            (($hits | ForEach-Object { $_.Filename }) | Select-Object -Unique) -join ", ")
    }
}

# 3. The Tauri CSP must not widen connect-src beyond the IPC origins.
$conf = Get-Content (Join-Path $repo "src-tauri\tauri.conf.json") -Raw | ConvertFrom-Json
$csp = $conf.app.security.csp
if ($csp -notmatch "default-src 'self'") {
    Add-Failure "CSP does not pin default-src to 'self'."
}
$connectSrc = [regex]::Match($csp, "connect-src ([^;]+)").Groups[1].Value
foreach ($origin in ($connectSrc -split " ")) {
    if ($origin -notmatch "^(ipc:|http://ipc\.localhost|'self'|)$") {
        Add-Failure "CSP connect-src grants a remote origin: $origin"
    }
}
if ($csp -match "dangerousDisableAssetCspModification") {
    Add-Failure "CSP modification is disabled (dangerousDisableAssetCspModification)."
}

# 4. No HTTP client in the Rust dependency tree.
$cargoToml = Get-Content (Join-Path $repo "src-tauri\Cargo.toml") -Raw
foreach ($crate in @("reqwest", "ureq", "hyper ", "curl", "attohttpc")) {
    if ($cargoToml -match [regex]::Escape($crate)) {
        Add-Failure "Rust dependencies include an HTTP client: $crate"
    }
}
$requirements = Get-Content (Join-Path $repo "requirements.txt") -Raw
foreach ($pkg in @("requests", "httpx", "urllib3", "aiohttp")) {
    if ($requirements -match "(?m)^$pkg") {
        Add-Failure "Python dependencies include an HTTP client: $pkg"
    }
}

# 5. Capability config must not grant network or process access.
$caps = Get-Content (Join-Path $repo "src-tauri\capabilities\default.json") -Raw
foreach ($grant in @("http:", "shell:", "process:", "fs:")) {
    if ($caps -match [regex]::Escape($grant)) {
        Add-Failure "Capability config grants a network/process/filesystem permission: $grant"
    }
}

if ($failures.Count -gt 0) {
    Write-Host "OFFLINE VERIFICATION FAILED:" -ForegroundColor Red
    foreach ($failure in $failures) { Write-Host "  - $failure" -ForegroundColor Red }
    exit 1
}

Write-Host "OFFLINE VERIFICATION PASSED: no network behaviour found." -ForegroundColor Green
exit 0
