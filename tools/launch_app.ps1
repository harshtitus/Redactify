# Launch the built Redactify desktop binary with logging and capture its output.
#
# Checks that the thing being launched is actually the thing that was built,
# waits for the window to appear rather than guessing, and verifies the window
# rendered. A blank Tauri window is otherwise indistinguishable from a working
# one: the process is alive, the title is right, and the client area is empty.
#
# Development aid only: it is not part of the application or its test suite.
#
# Works invoked (`.\tools\launch_app.ps1`) or dot-sourced (`. .\tools\launch_app.ps1`).

# Parse arguments manually to handle typos/unknown args gracefully
# (CmdletBinding would throw on unknown named parameters before script runs)
$BinaryPath = ''
$WaitSeconds = 20
$Stop = $false
$Screenshot = ''
$SkipRenderCheck = $false
$SkipExtensionTerminalCheck = $false
$Console = $false
$DebugMode = $false
$Help = $false
$AutoBuild = $true  # Automatically build if binary doesn't exist
$UnknownArguments = @()

# Known parameter names (lowercase for case-insensitive matching)
# Switch parameters (no value)
$knownSwitches = @('stop', 'skiprendercheck', 'skipextensionterminalcheck', 'console', 'debugmode', 'help', 'autobuild')
# Parameters that take a value
$knownValueParams = @('binarypath', 'waitseconds', 'screenshot')

$i = 0
while ($i -lt $args.Count) {
    $arg = $args[$i]
    # Handle PowerShell's splitting of -Param:$false into "-Param:" and "False"
    # Note: PowerShell auto-converts unquoted 'true'/'false' to boolean, so check for both string and bool
    $nextArg = if ($i + 1 -lt $args.Count) { $args[$i + 1] } else { $null }
    $nextArgIsBool = $false
    $nextArgValue = $false
    if ($nextArg -is [bool]) {
        $nextArgIsBool = $true
        $nextArgValue = $nextArg
    }
    elseif ($nextArg -is [string] -and ($nextArg -ieq 'true' -or $nextArg -ieq 'false')) {
        $nextArgIsBool = $true
        $nextArgValue = ($nextArg -ieq 'true')
    }

    if ($arg -match '^-(.+):$' -and ($i + 1 -lt $args.Count) -and $nextArgIsBool) {
        $paramName = $matches[1].ToLower()
        $paramValue = $nextArgValue
        if ($knownSwitches -contains $paramName) {
            Set-Variable -Name $paramName -Value $paramValue -Scope 0
            $i += 2
            continue
        }
        else {
            $UnknownArguments += $arg
            $UnknownArguments += $args[$i + 1]
            $i += 2
            continue
        }
    }

    if ($arg -match '^-(.+)$') {
        $fullParam = $matches[1]
        # Handle -Param:$true or -Param:$false syntax (not split)
        if ($fullParam -match '^(.+):\$(true|false)$') {
            $paramName = $matches[1].ToLower()
            $paramValue = ($matches[2] -eq 'true')
            if ($knownSwitches -contains $paramName) {
                Set-Variable -Name $paramName -Value $paramValue -Scope 0
            }
            else {
                $UnknownArguments += $arg
            }
        }
        elseif ($knownSwitches -contains $fullParam.ToLower()) {
            Set-Variable -Name $fullParam.ToLower() -Value $true -Scope 0
        }
        elseif ($knownValueParams -contains $fullParam.ToLower()) {
            $i++
            if ($i -lt $args.Count) {
                Set-Variable -Name $fullParam.ToLower() -Value $args[$i] -Scope 0
            }
            else {
                $UnknownArguments += $arg
            }
        }
        else {
            $UnknownArguments += $arg
        }
    }
    else {
        $UnknownArguments += $arg
    }
    $i++
}

$ErrorActionPreference = 'Stop'
# A stopwatch, not the wall clock: a clock change must not alter a duration.
$script:clock = [Diagnostics.Stopwatch]::StartNew()
$script:taskStartedAt = $script:clock.Elapsed

# ---------------------------------------------------------------------------
# Show help and exit if requested.
# ---------------------------------------------------------------------------
function Show-Help {
    Write-Output @'
Redactify Launch Script
=======================

Launches the built Redactify desktop binary with logging, window detection,
and optional render verification.

USAGE:
    .\tools\launch_app.ps1                    # Launch like end-user (no console, no debug)
    .\tools\launch_app.ps1 -Console           # Launch with console window (for debugging)
    .\tools\launch_app.ps1 -DebugMode         # Launch with debug logging (RUST_LOG=debug)
    .\tools\launch_app.ps1 -DebugMode -Console # Debug mode with console
    .\tools\launch_app.ps1 -Stop              # Stop existing instance, then launch
    .\tools\launch_app.ps1 -Screenshot path   # Capture window to file and verify
    .\tools\launch_app.ps1 -SkipRenderCheck   # Skip render verification
    .\tools\launch_app.ps1 -BinaryPath path   # Launch a specific binary
    .\tools\launch_app.ps1 -WaitSeconds 30    # Custom window wait timeout
    .\tools\launch_app.ps1 -Help              # Show this help

PARAMETERS:
    -BinaryPath <path>          Path to the binary to launch.
                                Default: src-tauri/target/release/redactify.exe

    -WaitSeconds <int>          Max seconds to wait for window to appear.
                                Default: 20

    -Stop                       Close any running instance before launching.

    -Screenshot <path>          Capture window to this path and verify render.
                                Default: tools/_launch.png

    -SkipRenderCheck            Skip the render verification step.

    -Console                    Launch with a console window attached.
                                Default is no console (end-user experience).

    -DebugMode                  Enable debug logging:
                                - Sets RUST_LOG=debug, RUST_BACKTRACE=1
                                - Passes --debug flag to the app
                                - Logs to .launch.log and .launch.err.log

        -AutoBuild                  Automatically build the app if binary is missing.
                                    Default: enabled. Use -AutoBuild:$false to disable.

    -SkipExtensionTerminalCheck Suppress VS Code extension terminal warning.

    -Help                       Show this help message and exit.

DEFAULT BEHAVIOR (no flags):
    1. Verify binary exists and is up to date (auto-build if missing)
    2. Stop any existing instance (or report if running)
    3. Launch with no console window (detached, like end-user)
    4. Poll for window appearance (up to 20s)
    5. Capture screenshot and verify frontend rendered
    6. Report status

DEBUG MODE (-DebugMode):
    - Sets RUST_LOG=debug and RUST_BACKTRACE=1 for maximum verbosity
    - Passes --debug to the Tauri application
    - Captures stdout/stderr to .launch.log and .launch.err.log
    - Useful for troubleshooting:
      * CSP violations in tauri.conf.json
      * Frontend load failures
      * IPC command issues
      * Plugin permission problems

CONSOLE MODE (-Console):
    - Launches with a visible console window
    - Useful for seeing real-time output during development
    - Combined with -DebugMode for maximum visibility

EXAMPLES:
    # Standard launch (end-user experience: no console, no debug)
    .\tools\launch_app.ps1

    # Launch with console for development
    .\tools\launch_app.ps1 -Console

    # Debug a frontend load issue (no console, but debug logs captured)
    .\tools\launch_app.ps1 -DebugMode

    # Debug with console for maximum visibility
    .\tools\launch_app.ps1 -DebugMode -Console

    # Launch specific binary (e.g., debug build)
    .\tools\launch_app.ps1 -BinaryPath src-tauri/target/debug/redactify.exe

    # Capture screenshot for documentation
    .\tools\launch_app.ps1 -Screenshot docs/app_screenshot.png

OUTPUT FILES:
    Stdout Log:     .launch.log (repo root)
    Stderr Log:     .launch.err.log (repo root)
    Screenshot:     tools/_launch.png (or custom path)

EXIT CODES:
    0   Success - window appeared and rendered
    1   Failure - binary missing, window timeout, or render check failed
    127 Command not found / execution error
'@
}

# ---------------------------------------------------------------------------
# Show help and exit if requested or if unknown arguments were provided (typo/misspelling)
# ---------------------------------------------------------------------------
if ($Help -or $UnknownArguments.Count -gt 0) {
    if ($UnknownArguments.Count -gt 0) {
        Write-Output "NOTE: Unrecognized argument(s): $($UnknownArguments -join ', ')"
        Write-Output "Showing help instead:`n"
    }
    Show-Help
    exit 0
}

# A duration as "4.2s", or "3m 07s" from a minute up.
function Format-Elapsed {
    param([TimeSpan]$Time)
    # Rounded first, so 59.97s reads "1m 00s", never "60.0s".
    if ([math]::Round($Time.TotalSeconds, 1) -lt 60) { return '{0:F1}s' -f $Time.TotalSeconds }
    $seconds = [int][math]::Round($Time.TotalSeconds)
    return '{0}m {1:00}s' -f [math]::Floor($seconds / 60), ($seconds % 60)
}

# Report how long the task that just ended took. The next one starts now.
function Write-Took {
    param([string]$Task)
    $now = $script:clock.Elapsed
    Write-Output "time:     $Task took $(Format-Elapsed ($now - $script:taskStartedAt))"
    $script:taskStartedAt = $now
}

# ---------------------------------------------------------------------------
# Stop the script, reporting a status and the total time.
#
# `$global:LASTEXITCODE` is set first because a dot-sourced script's own `exit`
# does not reach the caller's `$LASTEXITCODE`: the caller would see 0 after a
# failure. Verified in both invocation styles.
# ---------------------------------------------------------------------------
function Stop-With {
    param([int]$Code)
    Write-Output ''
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
# Resolve this script's own directory, and the paths that hang off it.
#
# Done here rather than in a `param` default for the reason given above. The
# first source that yields a value wins, so the paths are correct however the
# script was started.
# ---------------------------------------------------------------------------
$scriptDirectory = @(
    $PSScriptRoot,
    $(if ($MyInvocation.MyCommand.Path) { Split-Path -Parent $MyInvocation.MyCommand.Path }),
    $(if ($PSCommandPath) { Split-Path -Parent $PSCommandPath })
) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) } | Select-Object -First 1

if ([string]::IsNullOrWhiteSpace($scriptDirectory)) {
    Write-Output 'FAILED: the directory this script lives in could not be determined.'
    Write-Output '  Run it by path, for example:  .\tools\launch_app.ps1'
    Stop-With -Code 1
}
$scriptDirectory = (Resolve-Path $scriptDirectory).Path

$repoRoot = Split-Path -Parent $scriptDirectory
$stdout = Join-Path $repoRoot '.launch.log'
$stderr = Join-Path $repoRoot '.launch.err.log'
$inspectScript = Join-Path $scriptDirectory 'inspect_screenshot.ps1'
$screenshotScript = Join-Path $scriptDirectory 'screenshot_window.ps1'

if ([string]::IsNullOrWhiteSpace($BinaryPath)) {
    $BinaryPath = Join-Path $repoRoot 'src-tauri\target\release\redactify.exe'
}

# ---------------------------------------------------------------------------
# Warn when this is the PowerShell Extension terminal.
#
# That terminal IS the PowerShell Editor Services session, so while a command
# runs in it the language server cannot answer the editor. This script polls for
# the window and captures it, which is long enough for VS Code to give up and
# report
#
#     connect ETIMEDOUT \\.\pipe\PSES_<id>
#
# while the extension log records
#
#     The Extension Terminal is currently busy, please wait for your task to finish!
#
# A warning rather than a refusal: the script still works, it just makes the
# editor unresponsive for its duration.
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
# `Get-Content` without `-Encoding` uses the ANSI code page, which mangles any
# non-ASCII byte the application logs. The logs are UTF-8.
function Read-LogText {
    param([string]$Path)
    if (-not (Test-Path $Path)) { return '' }
    return [System.IO.File]::ReadAllText($Path, [System.Text.Encoding]::UTF8)
}

# ---------------------------------------------------------------------------
# Preflight
# ---------------------------------------------------------------------------

if (-not (Test-Path $BinaryPath)) {
    if ($AutoBuild) {
        Write-Output "Binary not found at $BinaryPath. Auto-building..."
        $buildScript = Join-Path $scriptDirectory 'build_app.ps1'
        if (-not (Test-Path $buildScript)) {
            Write-Failure "Build script not found at $buildScript." @(
                'Cannot auto-build. Please run .\tools\build_app.ps1 manually.'
            )
            Stop-With -Code 1
        }

        # Run build_app.ps1 with default settings (installers + tests)
        # Pass through relevant flags
        $buildArgs = @()
        if ($SkipExtensionTerminalCheck) { $buildArgs += '-SkipExtensionTerminalCheck' }
        # Note: We don't pass -Quick because we want the full build with installers
        # If user wants quick build, they should run build_app.ps1 manually first

        Write-Output "Running: .\tools\build_app.ps1 $($buildArgs -join ' ')"
                & powershell -NoProfile -ExecutionPolicy Bypass -File $buildScript @buildArgs
        $buildExitCode = $LASTEXITCODE
        Write-Took 'auto-build'

        if ($buildExitCode -ne 0) {
            Write-Failure "Auto-build failed (exit $buildExitCode)." @(
                'Check the build output above for errors.',
                'Run .\tools\build_app.ps1 manually for more details.'
            )
            Stop-With -Code 1
        }

        Write-Output "Auto-build completed successfully."
    }
    else {
        $debugBinary = Join-Path $repoRoot 'src-tauri\target\debug\redactify.exe'
        $remedy = @('Build it first:  .\tools\build_app.ps1')

        if (Test-Path $debugBinary) {
            # Worth saying explicitly, because the debug binary is the obvious
            # thing to try and it cannot work on its own.
            $remedy += "A debug binary exists at $debugBinary, but it is wired to the"
            $remedy += 'Vite dev server and shows "can not reach this page" unless'
            $remedy += 'npx tauri dev is running. It is not a way to run the app.'
        }

        Write-Failure "no binary at $BinaryPath." $remedy
        Write-Took 'checking the binary'
        Stop-With -Code 1
    }
}

$resolved = (Resolve-Path $BinaryPath).Path
$binary = Get-Item $resolved
$processName = [System.IO.Path]::GetFileNameWithoutExtension($resolved)

# The embedded frontend is whatever `dist/` held when the crate last compiled,
# so a newer frontend input means the window will show the previous interface.
# The input list matches build_app.ps1's Get-FrontendInputs: an edit to
# index.html, the Vite config, the tsconfig or package.json changes the bundle
# just as an edit under src/ does.
$frontendNewest = Get-ChildItem -Path (Join-Path $repoRoot 'src'),
    (Join-Path $repoRoot 'index.html'),
    (Join-Path $repoRoot 'vite.config.ts'),
    (Join-Path $repoRoot 'tsconfig.json'),
    (Join-Path $repoRoot 'package.json') -Recurse -File -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTimeUtc -Descending |
    Select-Object -First 1

if ($null -ne $frontendNewest -and $frontendNewest.LastWriteTimeUtc -gt $binary.LastWriteTimeUtc) {
    Write-Output "NOTE: frontend source ($($frontendNewest.Name)) is newer than the binary."
    Write-Output '         The window will show the previous interface. Rebuild first:'
    Write-Output '           .\tools\build_app.ps1'
    Write-Output ''
}

# The Rust code and the desktop configuration are compiled into the binary too:
# `tauri-build` bakes tauri.conf.json and capabilities/ into the build, and the
# crate sources are the application itself. A backend input newer than the
# binary means the window would run the previous Rust code and the previous
# permission set — which matters after any change to the capability file, since
# the running window would then not match the file on disk.
$backendNewest = Get-ChildItem -Path (Join-Path $repoRoot 'src-tauri\src'),
    (Join-Path $repoRoot 'src-tauri\tauri.conf.json'),
    (Join-Path $repoRoot 'src-tauri\Cargo.toml'),
    (Join-Path $repoRoot 'src-tauri\capabilities') -Recurse -File -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTimeUtc -Descending |
    Select-Object -First 1

if ($null -ne $backendNewest -and $backendNewest.LastWriteTimeUtc -gt $binary.LastWriteTimeUtc) {
    Write-Output "NOTE: backend source ($($backendNewest.Name)) is newer than the binary."
    Write-Output '         The window will run the previous Rust code and configuration.'
    Write-Output '         Rebuild first:'
    Write-Output '           .\tools\build_app.ps1'
    Write-Output ''
}

Write-Took 'checking the binary'

# An existing instance holds the window and the log files. Reporting it is
# usually what is wanted; -Stop closes it.
$existing = @(Get-Process -Name $processName -ErrorAction SilentlyContinue)
if ($existing.Count -gt 0) {
    if ($Stop) {
        Write-Output "stopping $($existing.Count) running instance(s)"
        foreach ($process in $existing) {
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        }
        Start-Sleep -Milliseconds 500
        Write-Took 'stopping the running instance'
    }
    else {
        Write-Failure "$($existing.Count) instance(s) of $processName are already running." @(
            "PID(s): $($existing.Id -join ', ')",
            'Pass -Stop to close them first, or -Screenshot will capture the'
            'existing window rather than the one this run starts.'
        )
        Write-Took 'checking for a running instance'
        Stop-With -Code 1
    }
}

# ---------------------------------------------------------------------------
# Launch
# ---------------------------------------------------------------------------

# Configure logging based on -DebugMode flag
$previousLog = $env:RUST_LOG
$previousBacktrace = $env:RUST_BACKTRACE
if ($DebugMode) {
    $env:RUST_LOG = 'debug'
    $env:RUST_BACKTRACE = '1'
    Write-Output 'debug:    enabled (RUST_LOG=debug, RUST_BACKTRACE=1)'
}
else {
    # Default: minimal logging for end-user experience
    $env:RUST_LOG = 'warn'
    $env:RUST_BACKTRACE = '0'
}

# Build argument list for the app
$appArgs = @()
if ($DebugMode) { $appArgs += '--debug' }

# Determine console behavior: default is no console (end-user experience)
# -Console flag shows the console window
$showConsole = $Console

$process = $null
try {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $resolved
    $psi.UseShellExecute = $false
    
    if ($showConsole) {
        # Console mode: show window, don't redirect output
        $psi.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Normal
        $psi.CreateNoWindow = $false
        $psi.RedirectStandardOutput = $false
        $psi.RedirectStandardError = $false
    }
    else {
        # Default (no console): hidden window, capture output only in debug mode
        $psi.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Hidden
        $psi.CreateNoWindow = $true
        if ($DebugMode) {
            $psi.RedirectStandardOutput = $true
            $psi.RedirectStandardError = $true
            $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
            $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8
        }
        else {
            $psi.RedirectStandardOutput = $false
            $psi.RedirectStandardError = $false
        }
    }
    
    if ($appArgs.Count -gt 0) {
        $psi.Arguments = $appArgs -join ' '
    }

    $process = [System.Diagnostics.Process]::Start($psi)

    # Redirect output to log files only in debug mode
    if ($DebugMode -and -not $showConsole) {
        Remove-Item $stdout, $stderr -ErrorAction SilentlyContinue
        $stdoutWriter = New-Object System.IO.StreamWriter($stdout, $false, [System.Text.Encoding]::UTF8)
        $stderrWriter = New-Object System.IO.StreamWriter($stderr, $false, [System.Text.Encoding]::UTF8)

        $outputHandler = { param($unused, $e) if ($e.Data) { $stdoutWriter.WriteLine($e.Data); $stdoutWriter.Flush() } }
        $errorHandler = { param($unused, $e) if ($e.Data) { $stderrWriter.WriteLine($e.Data); $stderrWriter.Flush() } }

        $process.add_OutputDataReceived($outputHandler)
        $process.add_ErrorDataReceived($errorHandler)

        $process.BeginOutputReadLine()
        $process.BeginErrorReadLine()
    }
}
catch {
    Write-Failure "could not start $resolved." @($_.Exception.Message)
    $env:RUST_LOG = $previousLog
    $env:RUST_BACKTRACE = $previousBacktrace
    Stop-With -Code 1
}
finally {
    # The child has inherited the values by now.
    $env:RUST_LOG = $previousLog
    $env:RUST_BACKTRACE = $previousBacktrace
}

Write-Output "pid:      $($process.Id)"
Write-Output "binary:   $resolved"
Write-Output "built:    $($binary.LastWriteTime)"
    if (-not $showConsole) { Write-Output "mode:     no-console (detached, end-user)" }
    if ($showConsole) { Write-Output "mode:     console (visible)" }
if ($DebugMode) { Write-Output "mode:     debug (--debug flag passed)" }
Write-Took 'starting the app'

# ---------------------------------------------------------------------------
# Wait for the window
#
# A fixed sleep either wastes time or is too short. This polls for the window
# handle and stops as soon as it appears.
# ---------------------------------------------------------------------------

$deadline = (Get-Date).AddSeconds($WaitSeconds)
$windowTitle = ''
$windowHandle = 0

while ((Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 250

    if ($process.HasExited) { break }

    $live = Get-Process -Id $process.Id -ErrorAction SilentlyContinue
    if ($null -eq $live) { continue }

    if ($live.MainWindowHandle -ne 0) {
        $windowHandle = $live.MainWindowHandle
        $windowTitle = $live.MainWindowTitle
        break
    }
}

Write-Took 'waiting for the window'

# ---------------------------------------------------------------------------
# Report
# ---------------------------------------------------------------------------

if ($process.HasExited) {
    Write-Output ''
    Write-Output "EXITED after $([math]::Round(((Get-Date) - $process.StartTime).TotalSeconds, 1))s"
    Write-Output "exit code: $($process.ExitCode)"
    Write-Output '--- STDERR ---'
    Write-Output (Read-LogText -Path $stderr)
    Write-Output '--- STDOUT ---'
    Write-Output (Read-LogText -Path $stdout)
    Stop-With -Code 1
}

if ($windowHandle -eq 0) {
    Write-Failure "the process is alive but no window appeared within ${WaitSeconds}s." @(
        "The process is still running as PID $($process.Id).",
        'A window that never appears usually means the frontend failed to load.',
        'Check the CSP in src-tauri/tauri.conf.json and the logs below.'
    )
    Write-Output '--- STDERR ---'
    Write-Output (Read-LogText -Path $stderr)
    Stop-With -Code 1
}

Write-Output "window:   '$windowTitle'"
Write-Output 'status:   RUNNING'

$renderOk = $true

if (-not $SkipRenderCheck) {
    if (-not (Test-Path $screenshotScript) -or -not (Test-Path $inspectScript)) {
        Write-Output 'render:   NOT CHECKED (screenshot tools are missing)'
    }
    else {
        if ([string]::IsNullOrWhiteSpace($Screenshot)) {
            $Screenshot = Join-Path $scriptDirectory '_launch.png'
        }

        # Delete any screenshot from a previous run BEFORE capturing.
        #
        # Without this, a failed capture left the previous image in place and
        # the inspector reported RENDERED for a window that was never captured
        # — a false pass on the one check whose whole purpose is to catch a
        # window that did not render. Observed exactly that: the capture threw
        # "Parameter is not valid" and the verdict still read RENDERED.
        Remove-Item $Screenshot -Force -ErrorAction SilentlyContinue

        $captureFailed = $false
        try {
            & $screenshotScript -ProcessName $processName -OutputPath $Screenshot | Out-Null
        }
        catch {
            $captureFailed = $true
            Write-Output "render:   NOT CHECKED (capture failed: $($_.Exception.Message))"
        }

        if ($captureFailed) {
            # Say so plainly rather than falling through to the else-branch,
            # which would read as "the tools did not write a file".
            Write-Output '          the window may be fine; the capture could not be taken'
        }
        elseif (Test-Path $Screenshot) {
            # Run the inspector as a separate process: it calls `exit` itself,
            # and a child process keeps that from ending this script.
            $verdictOutput = & powershell -NoProfile -ExecutionPolicy Bypass `
                -File $inspectScript -ImagePath $Screenshot 2>&1
            $verdictText = ($verdictOutput | Out-String)

            if ($verdictText -match 'Verdict:\s+RENDERED') {
                Write-Output "render:   RENDERED ($Screenshot)"
            }
            else {
                $renderOk = $false
                Write-Output "render:   BLANK - the frontend did not render ($Screenshot)"
                Write-Output ($verdictText.Trim())
            }
        }
        else {
            Write-Output 'render:   NOT CHECKED (the capture wrote no file)'
        }
    }
    Write-Took 'checking the render'
}

Write-Output ''
if ($DebugMode) {
    Write-Output "logs:     $stdout"
    Write-Output "          $stderr"
}

if (-not $renderOk) {
    Write-Output ''
    Write-Output 'A blank window means the frontend did not load. The usual causes:'
    Write-Output '  - the binary predates the current frontend; rebuild with'
    Write-Output '      .\tools\build_app.ps1'
    Write-Output '  - the CSP in src-tauri/tauri.conf.json rejects the bundled assets'
    Stop-With -Code 1
}

Stop-With -Code 0
