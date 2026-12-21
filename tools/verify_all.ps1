<#
.SYNOPSIS
    One-command Redactify verification gate. One line per check with the time it
    took, details only for a failure, the total time last, exit code 1 if anything
    failed.

.PARAMETER Quick
    Skip the frontend build, the offline check, cargo test, pytest, the PDF
    output check and the UI end-to-end tests.
    Everything else (syntax, cargo check, tsc, vitest, linters, OCR engine,
    quality gates, coverage audit, protected diff) still runs.

.PARAMETER SkipQualityGates
    Skip the test quality gates (test-suite spec §20) and the coverage audit.

.PARAMETER Verbose
    Show each command and its full output, and save it all to
    out_review\verify_all_<time>.log.

.NOTES
    Read-only: runs checks, edits nothing. Safe to run from any directory; it
    changes to the repo root first.
#>
param([switch]$Quick, [switch]$SkipQualityGates, [switch]$Verbose)

$ErrorActionPreference = 'Continue'
$script:total = [Diagnostics.Stopwatch]::StartNew()
$repoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $repoRoot

$py = Join-Path $repoRoot '.venv\Scripts\python.exe'
$manifest = 'src-tauri/Cargo.toml'
$script:failed = $false
$script:warned = $false
$script:log = $null
if ($Verbose) {
    $logPath = Join-Path $repoRoot ('out_review\verify_all_{0:yyyyMMdd_HHmmss}.log' -f (Get-Date))
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $logPath) | Out-Null
    $script:log = New-Object IO.StreamWriter($logPath, $false, (New-Object Text.UTF8Encoding($false)))
    $script:log.AutoFlush = $true
}

# A duration as "4.2s", or "3m 07s" from a minute up.
function Format-Elapsed {
    param([TimeSpan]$Time)
    # Rounded first, so 59.97s reads "1m 00s", never "60.0s".
    if ([math]::Round($Time.TotalSeconds, 1) -lt 60) { return '{0:F1}s' -f $Time.TotalSeconds }
    $seconds = [int][math]::Round($Time.TotalSeconds)
    return '{0}m {1:00}s' -f [math]::Floor($seconds / 60), ($seconds % 60)
}

# Print a line, and log it in a -Verbose run.
function Write-Line {
    param([string]$Line)
    Write-Host $Line
    if ($script:log) { $script:log.WriteLine($Line) }
}

function Invoke-Check {
    param(
        [string]$Name,
        [string]$Exe,
        [string[]]$CmdArgs,
        [switch]$ShowTail   # test runners print their summary last
    )
    $timer = [Diagnostics.Stopwatch]::StartNew()
    if ($script:log) {
        # One line per test instead of the quiet summary.
        $CmdArgs = @($CmdArgs | Where-Object { $_ -ne '-q' } | ForEach-Object { $_ -replace '^--reporter=basic$', '--reporter=verbose' })
        if ($CmdArgs -contains 'pytest') { $CmdArgs += '-v' }
        Write-Line ''
        Write-Line "${Name}: $Exe $($CmdArgs -join ' ')"
    }
    try {
        # "$_" turns stderr ErrorRecords into plain text; piping them straight to
        # Out-String adds "NativeCommandError / At line:" noise on PowerShell 5.1.
        $lines = @(& $Exe @CmdArgs 2>&1 | ForEach-Object {
            if ($script:log) { Write-Line "    $_" }
            "$_"
        })
        $code = $LASTEXITCODE
        if ($null -eq $code) { $code = 1 }
    } catch {
        $lines = @($_.Exception.Message)
        $code = 127
    }

    $status = if ($code -eq 0) { 'PASS' } else { 'FAIL' }
    Write-Line ('{0,-18} {1} (exit {2})  {3}' -f $Name, $status, $code, (Format-Elapsed $timer.Elapsed))
    if ($code -ne 0) { $script:failed = $true }
    # A -Verbose run has already shown every line.
    if ($code -ne 0 -and (-not $script:log -or $code -eq 127)) {
        $useful = @($lines | Where-Object { $_.Trim() -and $_ -ne 'System.Management.Automation.RemoteException' })
        $shown = if ($ShowTail) { $useful | Select-Object -Last 15 } else { $useful | Select-Object -First 15 }
        $shown | ForEach-Object { Write-Line ('    ' + $_) }
    }
}

# Syntax and type checks
Invoke-Check 'py-syntax'   $py   @('tools/check_syntax.py')
Invoke-Check 'cargo-check' 'cargo' @('check', '--manifest-path', $manifest, '--message-format=short', '-q')
Invoke-Check 'tsc'         'npx' @('tsc', '--noEmit', '--pretty', 'false')
# The frontend suite was previously invisible to this gate: tsc type-checks
# src/ but runs no tests, so 35 failing vitest cases still printed RESULT: PASS.
Invoke-Check 'vitest'      'npx' @('vitest', 'run', '--reporter=basic') -ShowTail

# Static analysis and formatting (TRD §2.1: Clippy, ESLint, Rustfmt + Prettier).
# Nothing ran these before, so drift accumulated unseen. Clippy treats a warning
# as a failure; the format checks report and never rewrite.
Invoke-Check 'clippy'      'cargo' @('clippy', '--manifest-path', $manifest, '-q', '--', '-D', 'warnings')
Invoke-Check 'rustfmt'     'cargo' @('fmt', '--manifest-path', $manifest, '--check')
Invoke-Check 'eslint'      'npx' @('eslint', '.')
Invoke-Check 'prettier'    'npx' @('prettier', '--check', '.')

# OCR is required: a missing Tesseract FAILS the gate
# instead of letting pytest skip the OCR tests. REDACTIFY_OCR_BIN wins; else the
# default Windows install path is used. Set for this process only, so the pytest
# run below uses the same binary. Probed through the engine's own configuration.
if (-not $env:REDACTIFY_OCR_BIN) {
    $defaultOcr = 'C:\Program Files\Tesseract-OCR\tesseract.exe'
    if (Test-Path $defaultOcr) { $env:REDACTIFY_OCR_BIN = $defaultOcr }
}
Invoke-Check 'ocr-engine'  $py   @('-c', 'import pytesseract; from redactify.formats.image_format import configure_tesseract; configure_tesseract(); print(pytesseract.get_tesseract_version())')

# Test quality gates (test-suite spec §20): Gates 1 (traceability) and 7 (no
# weakening) fail the check; the others are reported (owner decision 2026-12-19).
if (-not $SkipQualityGates) {
    Invoke-Check 'quality-gates' $py @('tools/verify_quality_gates.py') -ShowTail
    # Audit test coverage against the TRD §62 testing table
    Invoke-Check 'audit-cov'   $py @('tools/audit_test_coverage.py') -ShowTail
}

if (-not $Quick) {
    # Build first so the offline check reads the current bundle (D-162).
    Invoke-Check 'frontend-build' 'npm' @('run', 'build') -ShowTail
    Invoke-Check 'offline'    $py     @('tools/verify_offline.py')
    Invoke-Check 'cargo-test' 'cargo' @('test', '--manifest-path', $manifest, '-q') -ShowTail
    Invoke-Check 'pytest'     $py     @('-m', 'pytest', '-q') -ShowTail
    # Redacts the reference test.pdf and measures the result with independent PDF
    # readers. Written to out_review so it never replaces a test-1.pdf in the root.
    $previousOut = $env:REDACTIFY_OUT
    $env:REDACTIFY_OUT = Join-Path $repoRoot 'out_review\verify_redactify\test-1.pdf'
    Invoke-Check 'verify-pdf' $py     @('tools/verify_redactify.py') -ShowTail
    $env:REDACTIFY_OUT = $previousOut
    # UI end-to-end tests (DEF-12, D-115): Playwright in Chromium against the
    # dev server with a fake backend. Skipped, and said so, when the browser
    # has not been downloaded (`npx playwright install chromium`).
    $pwBrowsers = Join-Path $env:LOCALAPPDATA 'ms-playwright'
    if (Get-ChildItem -Path $pwBrowsers -Filter 'chromium*' -Directory -ErrorAction SilentlyContinue) {
        Invoke-Check 'ui-e2e'     'npx'   @('playwright', 'test') -ShowTail
    } else {
        Write-Line ('{0,-18} SKIP (Playwright Chromium not installed; run: npx playwright install chromium)' -f 'ui-e2e')
    }
}

# Protected paths must be untouched. CHANGED is expected only if YOU edited one.
# Needs a git repository with at least one commit; without one it cannot check,
# and says so instead of failing.
#
# The list itself lives in tools/verify_all.py. An unreadable or empty list fails
# the gate: git would otherwise compare against nothing and report it clean.
$timer = [Diagnostics.Stopwatch]::StartNew()
$protected = @(& $py -B -c "import sys; sys.path.insert(0, 'tools'); import verify_all; print('\n'.join(verify_all.protected_paths()))")
if ($LASTEXITCODE -ne 0 -or $protected.Count -eq 0) {
    Write-Line "protected-diff FAIL (cannot read the protected list from tools/verify_all.py)  $(Format-Elapsed $timer.Elapsed)"
    Write-Line 'RESULT: FAIL'
    Write-Line "Total time: $(Format-Elapsed $script:total.Elapsed)"
    if ($script:log) { $script:log.Dispose() }
    exit 1
}
& git rev-parse --is-inside-work-tree *> $null
$inRepo = ($LASTEXITCODE -eq 0)
$hasCommit = $false
if ($inRepo) {
    & git rev-parse --verify HEAD *> $null
    $hasCommit = ($LASTEXITCODE -eq 0)
}
if (-not $inRepo) {
    Write-Line "protected-diff SKIP (not a git repository: protected files are NOT being checked)  $(Format-Elapsed $timer.Elapsed)"
    $script:warned = $true
} elseif (-not $hasCommit) {
    Write-Line "protected-diff SKIP (no commits yet: nothing to compare against)  $(Format-Elapsed $timer.Elapsed)"
    $script:warned = $true
} else {
    $gitLines = @(& git diff HEAD --stat -- @protected 2>&1 | ForEach-Object { "$_" } |
        Where-Object { $_ -ne 'System.Management.Automation.RemoteException' })
    $gitCode = $LASTEXITCODE
    if ($gitCode -ne 0) {
        Write-Line ('protected-diff FAIL (git exit {0})  {1}' -f $gitCode, (Format-Elapsed $timer.Elapsed))
        $gitLines | Select-Object -First 5 | ForEach-Object { Write-Line ('    ' + $_) }
        $script:failed = $true
    } elseif (@($gitLines | Where-Object { $_.Trim() }).Count -gt 0) {
        Write-Line "protected-diff CHANGED  $(Format-Elapsed $timer.Elapsed)"
        $gitLines | ForEach-Object { Write-Line ('    ' + $_) }
        $script:failed = $true
    } else {
        Write-Line "protected-diff clean  $(Format-Elapsed $timer.Elapsed)"
    }
}

$result = if ($script:failed) { 'RESULT: FAIL' } elseif ($script:warned) { 'RESULT: PASS (with warnings)' } else { 'RESULT: PASS' }
Write-Line $result
Write-Line "Total time: $(Format-Elapsed $script:total.Elapsed)"
if ($script:log) {
    Write-Line "Full output: $logPath"
    $script:log.Dispose()
}
if ($script:failed) { exit 1 }
exit 0
