# Close every running Redactify window, and confirm it has gone.
#
# A development aid, like launch_app.ps1 (whose -Stop closes and then
# RELAUNCHES). This one only closes, so a rebuild can replace the executable.
#
# Usage:
#   .\tools\close_app.ps1              # close, wait up to 10 s, report
#   .\tools\close_app.ps1 -Wait 30     # wait longer
#
# Exit codes: 0 = nothing running now (closed, or was not running);
#             1 = an instance is still running after the wait.
param(
    [int]$Wait = 10
)

$ErrorActionPreference = 'Stop'

# The release binary is redactify.exe; the dev build runs as Redactify.exe.
# Windows process names are case-insensitive, so one name covers both.
$name = 'redactify'

$running = @(Get-Process -Name $name -ErrorAction SilentlyContinue)
if ($running.Count -eq 0) {
    Write-Output 'close_app: no Redactify instance is running'
    exit 0
}

Write-Output "close_app: closing $($running.Count) instance(s): $(($running | ForEach-Object { $_.Id }) -join ', ')"

foreach ($process in $running) {
    # Ask politely first, so the window can close normally ...
    try { [void]$process.CloseMainWindow() } catch { }
}

$deadline = (Get-Date).AddSeconds([Math]::Max(1, [Math]::Floor($Wait / 2)))
while ((Get-Date) -lt $deadline -and @(Get-Process -Name $name -ErrorAction SilentlyContinue).Count -gt 0) {
    Start-Sleep -Milliseconds 250
}

# ... then force whatever is left.
foreach ($process in @(Get-Process -Name $name -ErrorAction SilentlyContinue)) {
    try { Stop-Process -Id $process.Id -Force -ErrorAction Stop } catch { }
}

$deadline = (Get-Date).AddSeconds($Wait)
while ((Get-Date) -lt $deadline -and @(Get-Process -Name $name -ErrorAction SilentlyContinue).Count -gt 0) {
    Start-Sleep -Milliseconds 250
}

$left = @(Get-Process -Name $name -ErrorAction SilentlyContinue)
if ($left.Count -gt 0) {
    Write-Output "close_app: still running after $Wait s: $(($left | ForEach-Object { $_.Id }) -join ', ')"
    exit 1
}
Write-Output 'close_app: closed'
exit 0
