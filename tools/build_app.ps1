# Build the Redactify desktop app and record the outcome to a log file.
#
# `tauri build` produces the standalone binary that embeds the frontend. A plain
# `cargo build` does not: it emits a dev-mode binary wired to the Vite dev
# server (localhost:1420), which shows "can't reach this page" unless that
# server happens to be running.
#
# Output is redirected to a file because an interactive terminal replays its
# scrollback, which makes the live build progress unreadable.
#
# Development aid only: not part of the application or its test suite.
#
# Works invoked (`.\tools\build_app.ps1`) or dot-sourced (`. .\tools\build_app.ps1`).

# Parse arguments manually to handle typos/unknown args gracefully
# (CmdletBinding would throw on unknown named parameters before script runs)
$Quick = $false
$Clean = $false
$Force = $false
$KeepLog = $false
$SkipExtensionTerminalCheck = $false
$Help = $false
$UnknownArguments = @()

# Known parameter names (lowercase for case-insensitive matching)
$knownParams = @('quick', 'clean', 'force', 'keeplog', 'skipextensionterminalcheck', 'help')

foreach ($arg in $args) {
    if ($arg -match '^-(.+)$') {
        $paramName = $matches[1].ToLower()
        if ($knownParams -contains $paramName) {
            Set-Variable -Name $paramName -Value $true -Scope 0
        }
        else {
            $UnknownArguments += $arg
        }
    }
    else {
        $UnknownArguments += $arg
    }
}

$ErrorActionPreference = 'Stop'
# A stopwatch, not the wall clock: a clock change must not alter a duration.
$script:clock = [Diagnostics.Stopwatch]::StartNew()

# ---------------------------------------------------------------------------
# Show help and exit if requested.
# ---------------------------------------------------------------------------
function Show-Help {
    Write-Output @'
Redactify Build Script
======================

Builds the Redactify desktop application (Tauri + Rust + React/TypeScript).

USAGE:
    .\tools\build_app.ps1                               # Build with installers, run tests (default)
    .\tools\build_app.ps1 -Quick                        # Build executable only (no bundle, no tests)
    .\tools\build_app.ps1 -Clean                        # Clean release artifacts, then full build
    .\tools\build_app.ps1 -Clean -Quick                 # Clean, then build executable only
    .\tools\build_app.ps1 -Force                        # Force recompile of application crate
    .\tools\build_app.ps1 -KeepLog                      # Keep full build log (don't trim)
    .\tools\build_app.ps1 -SkipExtensionTerminalCheck   # Suppress VS Code extension warning
    .\tools\build_app.ps1 -Help                         # Show this help

PARAMETERS:
    -Quick                      Skip MSI/NSIS installers and test suite.
                                Produces only src-tauri/target/release/redactify.exe

    -Clean                      Delete src-tauri/target/release before building.
                                Useful for a completely fresh build.

    -Force                      Touch src/lib.rs to force the application crate
                                to recompile even if frontend sources appear unchanged.

    -KeepLog                    Don't trim .build.log to the last run; append instead.

    -SkipExtensionTerminalCheck Don't warn when running in the PowerShell Extension
                                terminal (which blocks the VS Code language server).

    -Help                       Show this help message and exit.

DEFAULT BEHAVIOR (no flags):
    1. Preflight checks (Tauri CLI, Cargo.toml)
    2. Stop any running Redactify instances
    3. Decide whether crate must recompile
    4. Prepare build (clean logs)
    5. Build with `tauri build` (produces MSI + NSIS installers)
    6. Run test suites: cargo test + pytest
    7. Collect build log
    8. Verify binary (size, timestamp, frontend freshness)
    9. List installers
   10. Show log tail

EXAMPLES:
    # Standard development build with tests
    .\tools\build_app.ps1

    # Quick iteration build (no installers, no tests)
    .\tools\build_app.ps1 -Quick

    # Clean build for CI/release
    .\tools\build_app.ps1 -Clean

    # Force rebuild + keep full log
    .\tools\build_app.ps1 -Force -KeepLog

OUTPUT FILES:
    Executable:     src-tauri/target/release/redactify.exe
    MSI Installer:  src-tauri/target/release/bundle/msi/Redactify_*.msi
    NSIS Installer: src-tauri/target/release/bundle/nsis/Redactify_*-setup.exe
    Build Log:      .build.log (in repo root)

EXIT CODES:
    0   Success
    1   Build or test failure
    127 Command not found / execution error
'@
}

# ---------------------------------------------------------------------------
# Show help and exit if requested.
# ---------------------------------------------------------------------------
# Show help if requested or if unknown arguments were provided (typo/misspelling)
# ---------------------------------------------------------------------------
if ($Help -or $UnknownArguments.Count -gt 0) {
    if ($UnknownArguments.Count -gt 0) {
        Write-Output "WARNING: Unrecognized argument(s): $($UnknownArguments -join ', ')"
        Write-Output "Showing help instead:`n"
    }
    Show-Help
    exit 0
}

# Each phase's name and start, for the time it took and the closing summary.
$script:phases = New-Object System.Collections.ArrayList

# A duration as "4.2s", or "3m 07s" from a minute up.
function Format-Elapsed {
    param([TimeSpan]$Time)
    # Rounded first, so 59.97s reads "1m 00s", never "60.0s".
    if ([math]::Round($Time.TotalSeconds, 1) -lt 60) { return '{0:F1}s' -f $Time.TotalSeconds }
    $seconds = [int][math]::Round($Time.TotalSeconds)
    return '{0}m {1:00}s' -f [math]::Floor($seconds / 60), ($seconds % 60)
}

function Write-Step {
    param([string]$Message)
    Write-Output "    $Message"
}

# Record and print how long the running phase took.
function Complete-Phase {
    if ($script:phases.Count -eq 0) { return }
    $phase = $script:phases[$script:phases.Count - 1]
    $phase.Took = $script:clock.Elapsed - $phase.Started
    Write-Step "took $(Format-Elapsed $phase.Took)"
}

# ---------------------------------------------------------------------------
# Stop the script, reporting a status, the time each step took and the total.
#
# `$global:LASTEXITCODE` is set first because a dot-sourced script's own `exit`
# does not reach the caller's `$LASTEXITCODE`: the caller would see 0 after a
# failure.
# ---------------------------------------------------------------------------
function Stop-With {
    param([int]$Code)
    Write-Output ''
    Complete-Phase
    if ($script:phases.Count -gt 0) {
        Write-Output ''
        Write-Output 'Time per step:'
        foreach ($phase in $script:phases) {
            Write-Output ('  {0,8}  {1}' -f (Format-Elapsed $phase.Took), $phase.Name)
        }
    }
    Write-Output "Total time: $(Format-Elapsed $script:clock.Elapsed)"
    $global:LASTEXITCODE = $Code
    exit $Code
}

# An unexpected error still ends with the time taken.
trap {
    Write-Output ''
    Write-Output "FAILED: $_"
    Stop-With -Code 1
}

# ---------------------------------------------------------------------------
# Resolve this script's own directory.
#
# Never done in a `param` default: this is an advanced script, and PowerShell
# 5.1 binds an advanced script's parameters BEFORE assigning `$PSScriptRoot`
# when the script is dot-sourced. A default of "$PSScriptRoot\..\src-tauri\..."
# therefore became `\..\src-tauri\...` and the script reported no binary while
# one existed. Verified: with [CmdletBinding()], a dot-sourced `param` default
# of "$PSScriptRoot\child.txt" yields `\child.txt`, while the body still sees
# the correct `$PSScriptRoot`.
# ---------------------------------------------------------------------------
$scriptDirectory = @(
    $PSScriptRoot,
    $(if ($MyInvocation.MyCommand.Path) { Split-Path -Parent $MyInvocation.MyCommand.Path }),
    $(if ($PSCommandPath) { Split-Path -Parent $PSCommandPath })
) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) } | Select-Object -First 1

if ([string]::IsNullOrWhiteSpace($scriptDirectory)) {
    Write-Output 'FAILED: the directory this script lives in could not be determined.'
    Write-Output '  Run it by path, for example:  .\tools\build_app.ps1'
    Stop-With -Code 1
}
$scriptDirectory = (Resolve-Path $scriptDirectory).Path

$repoRoot = Split-Path -Parent $scriptDirectory
$logPath = Join-Path $repoRoot '.build.log'
$stderrLogPath = Join-Path $repoRoot '.build.stderr.log'
$binaryPath = Join-Path $repoRoot 'src-tauri\target\release\redactify.exe'
$crateRoot = Join-Path $repoRoot 'src-tauri'
$libRs = Join-Path $crateRoot 'src\lib.rs'

$script:exitCode = 1

# ---------------------------------------------------------------------------
# Step reporting.
#
# A build takes over a minute, so a silent run looks like a hang. Every phase
# prints a numbered banner with the elapsed time, so a reader can see where the
# run is and how far it has to go. `Write-Step` prints an indented detail line
# under the banner it belongs to.
# ---------------------------------------------------------------------------
$script:stepNumber = 0

# Default: build with installers and run tests (-Bundle -RunTests)
# -Quick: build only (no bundle, no tests)
# -Clean: adds a clean step before building
$script:bundle = -not $Quick
$script:runTests = -not $Quick

# Base phases: preflight, stop instance, decide recompile, prepare, build, collect log,
# check binary, copy binary, build log = 9
# +1 for bundle (installers), +2 for tests, +1 for clean
$script:stepTotal = 9
if ($script:bundle) { $script:stepTotal++ }
if ($script:runTests) { $script:stepTotal += 2 }
if ($Clean) { $script:stepTotal++ }

# ---------------------------------------------------------------------------
# Warn when this is the PowerShell Extension terminal.
#
# That terminal IS the PowerShell Editor Services session, so while a command
# runs in it the language server cannot answer the editor. A build takes about
# a minute and a half here, which is long enough for VS Code to give up and
# report
#
#     connect ETIMEDOUT \\.\pipe\PSES_<id>
#
# while the extension log records
#
#     The Extension Terminal is currently busy, please wait for your task to finish!
#
# A warning rather than a refusal: the build still works, it just makes the
# editor unresponsive for its duration. `-SkipExtensionTerminalCheck` silences it.
# ---------------------------------------------------------------------------
function Test-InExtensionTerminal {
    try {
        return ($Host.UI.RawUI.WindowTitle -like '*PowerShell Extension*')
    }
    catch {
        # No console host to ask, which happens when output is redirected.
        return $false
    }
}

if (-not $SkipExtensionTerminalCheck -and (Test-InExtensionTerminal)) {
    Write-Output 'NOTE: this looks like the PowerShell Extension terminal.'
    Write-Output '      That terminal is the editor''s language server, so a long'
    Write-Output '      command here makes VS Code report "connect ETIMEDOUT".'
    Write-Output '      Run this in a normal integrated terminal instead (the + button).'
    Write-Output ''
}

function Write-Phase {
    param([string]$Message)
    Complete-Phase
    $now = $script:clock.Elapsed
    $script:stepNumber++
    [void]$script:phases.Add(@{ Name = $Message; Started = $now; Took = [TimeSpan]::Zero })
    $elapsed = Format-Elapsed $now
    Write-Output ''
    Write-Output ("=== [{0}/{1}] {2}  (+{3}) ===" -f $script:stepNumber, $script:stepTotal, $Message, $elapsed)
}

function Write-Failure {
    param([string]$Message, [string[]]$Remedy = @())
    Write-Output ''
    Write-Output "FAILED: $Message"
    foreach ($line in $Remedy) {
        Write-Output "  $line"
    }
}

# Read a log file as UTF-8.
#
# `Get-Content` without `-Encoding` uses the ANSI code page, which turns the
# tick and box-drawing characters vite prints (`✓`, `│`) into mojibake
# (`âœ“`, `â”‚`). The log is UTF-8, so it is read as UTF-8.
function Read-LogText {
    param([string]$Path)
    if (-not (Test-Path $Path)) { return '' }
    return [System.IO.File]::ReadAllText($Path, [System.Text.Encoding]::UTF8)
}

# Read a file another process still holds open for writing.
#
# `File.ReadAllText` opens with `FileShare.Read`, which denies the writer and
# throws "being used by another process" while the build is running. This opens
# with `FileShare.ReadWrite` so the log can be read mid-write.
function Read-SharedText {
    param([string]$Path)
    try {
        $stream = [System.IO.File]::Open(
            $Path,
            [System.IO.FileMode]::Open,
            [System.IO.FileAccess]::Read,
            [System.IO.FileShare]::ReadWrite)
    }
    catch {
        return ''
    }
    try {
        $reader = New-Object System.IO.StreamReader($stream, [System.Text.Encoding]::UTF8)
        return $reader.ReadToEnd()
    }
    finally {
        $stream.Dispose()
    }
}

# Print the last few lines of a log.
#
# The log carries characters a non-UTF-8 Windows console cannot render, so the
# console code page is raised for this write and restored afterwards. Without
# it a successful build reads as a wall of `âœ“`, which looks like a failure.
# The log file itself is never altered.
function Show-LogTail {
    param([string]$Path, [int]$Lines = 25)

    $text = Read-LogText -Path $Path
    if ([string]::IsNullOrEmpty($text)) { return }

    $tail = @($text -split "`r?`n") | Select-Object -Last $Lines

    $previous = $null
    try {
        $previous = [Console]::OutputEncoding
        [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
    }
    catch {
        # No console to configure (output is redirected). The write below still
        # works; it uses whatever encoding is already in force.
        $previous = $null
    }

    try {
        foreach ($line in $tail) { Write-Output $line }
    }
    finally {
        if ($null -ne $previous) {
            try { [Console]::OutputEncoding = $previous }
            catch { }
        }
    }
}

# ---------------------------------------------------------------------------
# Preflight
#
# Each check here replaces a failure that otherwise appears later as an
# unrelated error: a missing Tauri CLI surfaces as `npx` trying to reach the
# network, and a running instance surfaces as an access-denied error from the
# linker.
# ---------------------------------------------------------------------------

Write-Phase 'Preflight: toolchain and manifest'

$tauriCli = Join-Path $repoRoot 'node_modules\@tauri-apps\cli\tauri.js'
if (-not (Test-Path $tauriCli)) {
    Write-Failure 'the Tauri CLI is not installed.' @(
        'Run npm install in the repository root, then try again.',
        'The build must not reach the network, so npx is not used to fetch it.'
    )
    Stop-With -Code 1
}

if (-not (Test-Path (Join-Path $crateRoot 'Cargo.toml'))) {
    Write-Failure "no Cargo manifest at $crateRoot."
    Stop-With -Code 1
}

# ---------------------------------------------------------------------------
# Clean release artifacts if requested
# ---------------------------------------------------------------------------
if ($Clean) {
    Write-Phase 'Cleaning release artifacts'
    $releaseDir = Join-Path $crateRoot 'target\release'
    if (Test-Path $releaseDir) {
        Write-Step "Removing $releaseDir"
        Remove-Item -Path $releaseDir -Recurse -Force -ErrorAction Stop
        Write-Step 'Release artifacts removed'
    }
    else {
        Write-Step 'No release artifacts to clean'
    }
}

# A running instance holds the output file open, which makes the linker fail
# with "Access is denied. (os error 5)" — a message that points at the linker
# rather than at the real cause.

Write-Phase 'Stopping any running instance'
$running = @(Get-Process -Name 'redactify' -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) {
    Write-Step "stopping $($running.Count) running instance(s) so the output file can be replaced"
    foreach ($process in $running) {
        try {
            Stop-Process -Id $process.Id -Force -ErrorAction Stop
        }
        catch {
            Write-Failure "could not stop process $($process.Id)." @(
                'Close the Redactify window by hand and try again.'
            )
            Stop-With -Code 1
        }
    }
}

# ---------------------------------------------------------------------------
# Decide whether the application crate must be recompiled
#
# `generate_context!` embeds `dist/` into the binary at compile time, and
# `tauri-build` emits `cargo:rerun-if-changed` for the Tauri configuration
# files, resources and sidecars — but NOT for the frontend assets. So a
# frontend-only change leaves cargo with nothing to do and the rebuilt binary
# silently carries the previous interface.
#
# The newest mtime of the frontend inputs is therefore compared against the
# binary: if any input is newer, the embedded copy is stale and the crate is
# touched to force it to recompile.
# ---------------------------------------------------------------------------

function Get-FrontendInputs {
    $paths = @(
        (Join-Path $repoRoot 'src'),
        (Join-Path $repoRoot 'index.html'),
        (Join-Path $repoRoot 'vite.config.ts'),
        (Join-Path $repoRoot 'tsconfig.json'),
        (Join-Path $repoRoot 'package.json')
    )

    foreach ($path in $paths) {
        if (-not (Test-Path $path)) { continue }
        if (Test-Path $path -PathType Container) {
            Get-ChildItem -Path $path -Recurse -File -ErrorAction SilentlyContinue
        }
        else {
            Get-Item $path
        }
    }
}

# Cargo already tracks the frontend, so nothing here forces a recompile.
#
# `generate_context!` embeds `dist/` with `include_bytes!`, so rustc records the
# asset files in the crate's dep-info and cargo compares their mtimes. That is
# visible in the build's own output:
#
#   Select-String dist src-tauri/target/release/redactify.d
#   -> ../dist/assets/index-*.css  ../dist/assets/index-*.js  ../dist/index.html
#
# `beforeBuildCommand` rewrites `dist/` on every run, so the crate recompiles
# whenever the frontend is rebuilt.
#
# `-Force` is kept as the fallback for a fingerprint that has gone wrong — a
# deleted `dist/`, a clock that moved backwards, a restored target directory —
# which is the one case the automatic tracking cannot see.
Write-Phase 'Deciding whether the crate must recompile'
if ($Force) {
    Write-Step 'forcing the application crate to recompile (-Force)'
    # The timestamp is the signal cargo reads; the content is irrelevant.
    (Get-Item $libRs).LastWriteTime = Get-Date
}
else {
    Write-Step 'cargo tracks the embedded dist, so the crate recompiles when the frontend is rebuilt'
}

# ---------------------------------------------------------------------------
# Build
# ---------------------------------------------------------------------------

Write-Phase 'Preparing the build'

if (-not $KeepLog) {
    Remove-Item $logPath, $stderrLogPath -ErrorAction SilentlyContinue
}

# Locate the Tauri CLI launcher. `npx` on Windows is `npx.cmd`, and going
# through it keeps the version pinned by package-lock.json.
$npx = (Get-Command 'npx.cmd' -ErrorAction SilentlyContinue).Source
if (-not $npx) {
    $npx = (Get-Command 'npx' -ErrorAction SilentlyContinue).Source
}
if (-not $npx) {
    Write-Failure 'npx was not found on PATH.' @('Install Node.js, then try again.')
    Stop-With -Code 1
}

Push-Location $repoRoot
    $arguments = @('tauri', 'build')
    if (-not $script:bundle) {
        # Skip the MSI/NSIS installers; we only want the executable.
        $arguments += '--no-bundle'
    }

    # The build is run through `cmd.exe`, with the shell doing the redirection.
    #
    # Two PowerShell 5.1 traps decide this shape, both measured:
    #
    # * `& npx ... *>` aborts on the FIRST line the build writes to stderr.
    #   PowerShell turns a native command's stderr into an ErrorRecord, and with
    #   `$ErrorActionPreference = 'Stop'` that record is terminating. `tauri
    #   build` writes all its progress to stderr, so the build never compiled.
    # * `Start-Process -PassThru` without `-Wait` reports a NULL `ExitCode`
    #   (measured: `cmd /c exit 0` -> `ExitCode=` empty), which the null check
    #   below would turn into a false failure.
    #
    # `[System.Diagnostics.Process]::Start` gives a process whose `ExitCode` is
    # valid, and letting `cmd.exe` do the redirection keeps the build's stderr
    # in a file and out of PowerShell's error stream.
    Write-Phase 'Building (tauri build) - the slow step'
    Write-Step "$npx $($arguments -join ' ')"
    if ($script:bundle) {
        # tauri.conf.json uses webviewInstallMode=offlineInstaller, so the installers
        # need the ~295 MB WebView2 runtime and tauri prints no progress while it
        # downloads. A cached copy under %LOCALAPPDATA%\tauri did not stop the
        # "Downloading" line in a measured run, so no cache check is made here.
        Write-Step 'NOTE: the installer steps may download the ~295 MB WebView2 runtime ("Downloading https://go.microsoft.com/..."). The output can go quiet for several minutes; it is not hung. A network timeout there fails the build ("timeout: global"). Use -Quick to skip installers.'
    }
    try {
        $startInfo = New-Object System.Diagnostics.ProcessStartInfo
        $startInfo.FileName = 'cmd.exe'
        $startInfo.Arguments = '/c ""{0}" {1} > "{2}" 2> "{3}""' -f `
            $npx, ($arguments -join ' '), $logPath, $stderrLogPath
        $startInfo.UseShellExecute = $false
        $startInfo.WorkingDirectory = $repoRoot
        $build = [System.Diagnostics.Process]::Start($startInfo)

        # Print the build's own output as it arrives, so the slow step shows
        # where it is instead of looking hung.
        $printed = @{}
        foreach ($path in @($logPath, $stderrLogPath)) { $printed[$path] = 0 }
        while (-not $build.HasExited) {
            Start-Sleep -Milliseconds 500
            foreach ($path in @($logPath, $stderrLogPath)) {
                $lines = @((Read-SharedText -Path $path) -split "`r?`n")
                # The final element is a partial line (or an empty trailing
                # element), so only complete lines are printed.
                for ($index = $printed[$path]; $index -lt $lines.Count - 1; $index++) {
                    if (-not [string]::IsNullOrWhiteSpace($lines[$index])) {
                        Write-Step $lines[$index]
                    }
                }
                $printed[$path] = [Math]::Max($printed[$path], $lines.Count - 1)
            }
        }
        $build.WaitForExit()
        $code = $build.ExitCode
                }
    catch {
        # A missing executable or a thrown terminating error leaves no exit
        # code. Treating that as 0 would report a failed build as a success.
        $code = 1
        Add-Content -Path $logPath -Value $_ -ErrorAction SilentlyContinue
    }
                finally {
                    Pop-Location
                }

    # `exit $null` exits with 0, so a null code must be normalised.
    if ($null -eq $code) { $code = 1 }
    $script:exitCode = [int]$code

    # ---------------------------------------------------------------------------
    # Run test suites if requested
    # ---------------------------------------------------------------------------
    if ($script:runTests -and $script:exitCode -eq 0) {
        Write-Phase 'Running cargo test'

        $py = Join-Path $repoRoot '.venv\Scripts\python.exe'
        $manifest = 'src-tauri/Cargo.toml'

        # Temporarily lower error action so stderr from test runners doesn't
        # become a terminating error under $ErrorActionPreference = 'Stop'.
        $prevEAP = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'

        # Cargo test
        $timer = [Diagnostics.Stopwatch]::StartNew()
        try {
            $cargoTestLines = @(& cargo test --manifest-path $manifest 2>&1 | ForEach-Object { "$_" })
            $cargoTestCode = $LASTEXITCODE
            if ($null -eq $cargoTestCode) { $cargoTestCode = 1 }
        } catch {
            $cargoTestLines = @($_.Exception.Message)
            $cargoTestCode = 127
        }
        finally {
            $ErrorActionPreference = $prevEAP
        }

        $cargoTestStatus = if ($cargoTestCode -eq 0) { 'PASS' } else { 'FAIL' }
        Write-Output "cargo test   $cargoTestStatus (exit $cargoTestCode)  $(Format-Elapsed $timer.Elapsed)"
        if ($cargoTestCode -ne 0) {
            $script:exitCode = 1
            $cargoTestLines | Where-Object { $_.Trim() } | ForEach-Object { Write-Output "    $_" }
        } else {
            # Show summary lines even on success
            $cargoTestLines | Where-Object { $_ -match '(test result:|running |test )' } | Select-Object -Last 10 | ForEach-Object { Write-Output "    $_" }
        }

                # Fail the build if cargo test had any failures
                if ($cargoTestCode -ne 0) { $script:exitCode = 1 }

        # Pytest
        $ErrorActionPreference = 'Continue'
        Write-Phase 'Running pytest'
        $timer = [Diagnostics.Stopwatch]::StartNew()
        try {
            $pytestLines = @(& $py -m pytest -q 2>&1 | ForEach-Object { "$_" })
            $pytestCode = $LASTEXITCODE
            if ($null -eq $pytestCode) { $pytestCode = 1 }
        } catch {
            $pytestLines = @($_.Exception.Message)
            $pytestCode = 127
        }
        finally {
            $ErrorActionPreference = $prevEAP
        }

        $pytestStatus = if ($pytestCode -eq 0) { 'PASS' } else { 'FAIL' }
        Write-Output "pytest       $pytestStatus (exit $pytestCode)  $(Format-Elapsed $timer.Elapsed)"
        if ($pytestCode -ne 0) {
            $script:exitCode = 1
            $pytestLines | Where-Object { $_.Trim() } | ForEach-Object { Write-Output "    $_" }
        } else {
            # Show summary lines even on success
            $pytestLines | Where-Object { $_ -match '(passed|failed|error|warnings?|=====)' } | Select-Object -Last 10 | ForEach-Object { Write-Output "    $_" }
        }

                # Fail the build if pytest had any failures
                if ($pytestCode -ne 0) { $script:exitCode = 1 }
        }  # End of if ($script:runTests -and $script:exitCode -eq 0)

# One log to read: cargo's progress, then whatever tauri wrote to stderr.
Write-Phase 'Collecting the build log'
if (Test-Path $stderrLogPath) {
    $stderrText = Read-LogText -Path $stderrLogPath
    if (-not [string]::IsNullOrWhiteSpace($stderrText)) {
        # Merged and written as UTF-8 without a BOM. `Add-Content` would write
        # the merged text in the ANSI code page, turning vite's characters into
        # mojibake in the very file the report is read back from.
        $merged = (Read-LogText -Path $logPath) + "`n--- stderr ---`n" + $stderrText
        [System.IO.File]::WriteAllText(
            $logPath,
            $merged,
            (New-Object System.Text.UTF8Encoding($false))
        )
    }
    Remove-Item $stderrLogPath -ErrorAction SilentlyContinue
}

Write-Output "exit code: $($script:exitCode)"
Write-Output "elapsed:   $(Format-Elapsed $script:clock.Elapsed)"

# ---------------------------------------------------------------------------
# Report what was produced
# ---------------------------------------------------------------------------

Write-Phase 'Checking the binary'
if (Test-Path $binaryPath) {
    $item = Get-Item $binaryPath
    Write-Output "binary:    $($item.FullName)"
    Write-Output "size:      $([math]::Round($item.Length / 1MB, 1)) MB"
    Write-Output "built:     $($item.LastWriteTime)"

    # The one property that matters: the embedded frontend is whatever `dist/`
    # held when the crate last compiled, so a frontend input newer than the
    # binary means the window would show the previous interface.
    $newestInput = Get-FrontendInputs |
        Sort-Object LastWriteTimeUtc -Descending |
        Select-Object -First 1

    if ($null -ne $newestInput -and $newestInput.LastWriteTimeUtc -gt $item.LastWriteTimeUtc) {
        Write-Output "warning:   frontend source ($($newestInput.Name)) is NEWER than the binary"
        Write-Output '           the embedded copy is stale; re-run this script with -Force'
    }
    else {
        Write-Output 'frontend:  embedded copy is current with the frontend sources'
    }
}
else {
    Write-Output 'binary:    NOT PRODUCED'
    $script:exitCode = 1
}

# Copy the binary to the repo root for easy access. Only after a good build: after
# a failure the binary on disk is the previous run's, and copying it would hand
# out a stale Redactify.exe as if it were new.
if ($script:exitCode -eq 0 -and (Test-Path $binaryPath)) {
    $rootBinaryPath = Join-Path $repoRoot 'Redactify.exe'
    Write-Phase 'Copying binary to repo root'
    Write-Step "Copying $binaryPath -> $rootBinaryPath"
    Copy-Item -Path $binaryPath -Destination $rootBinaryPath -Force -ErrorAction Stop
    Write-Step "Binary available at $rootBinaryPath"
}

# Only after a good build: after a failure these files are the previous run's.
if ($script:bundle -and $script:exitCode -eq 0) {
    Write-Phase 'Listing installers'
    $bundleDir = Join-Path $crateRoot 'target\release\bundle'
    if (Test-Path $bundleDir) {
        Write-Output 'installers:'
        Get-ChildItem -Path $bundleDir -Recurse -Include *.msi, *.exe -ErrorAction SilentlyContinue |
            ForEach-Object {
                Write-Output "  $($_.Name)  $([math]::Round($_.Length / 1MB, 2)) MB  $($_.LastWriteTime)"
            }
    }
    else {
        Write-Output "installers: none (no bundle directory at $bundleDir)"
    }
}

Write-Output "log:       $logPath"
Write-Phase 'Build log'
Write-Output '--- last 25 log lines ---'
Show-LogTail -Path $logPath -Lines 25

Stop-With -Code $script:exitCode
