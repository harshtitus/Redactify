# Capture a screenshot of a running top-level window by process name.
#
# Used to verify the Redactify desktop window actually renders. This is a
# development aid only; it is not part of the application or its test suite.
#
# Throws on failure and never writes a file it could not fill, so a caller can
# treat "no file" as "not checked" rather than inspecting a stale image from an
# earlier run.
param(
    [Parameter(Mandatory = $true)]
    [string]$ProcessName,

    [Parameter(Mandatory = $true)]
    [string]$OutputPath,

    # How long to wait for the window to reach a usable size. A window handle
    # exists a moment before the window is laid out, and capturing in that
    # window yields a zero-sized rect.
    [int]$WaitSeconds = 10
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing

Add-Type @'
using System;
using System.Runtime.InteropServices;

public static class Win32Window {
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hWnd, out Rect rect);

    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr hWnd);

    [StructLayout(LayoutKind.Sequential)]
    public struct Rect {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }
}
'@

# A minimized window reports a rect parked far off-screen (-32000) with a
# meaningless size, and a window that has not been laid out yet reports zeros.
# Both make `New-Object Bitmap` throw "Parameter is not valid", so the rect is
# polled until it is usable rather than captured the instant a handle exists.
$deadline = (Get-Date).AddSeconds($WaitSeconds)
$rect = New-Object Win32Window+Rect
$width = 0
$height = 0
$lastReason = 'the window never reported a usable size'

while ((Get-Date) -lt $deadline) {
    $proc = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue |
        Where-Object { $_.MainWindowHandle -ne 0 } |
        Select-Object -First 1

    if (-not $proc) {
        $lastReason = "no window found for process '$ProcessName'"
        Start-Sleep -Milliseconds 250
        continue
    }

    $handle = $proc.MainWindowHandle

    if ([Win32Window]::IsIconic($handle)) {
        $lastReason = 'the window is minimized'
        Start-Sleep -Milliseconds 250
        continue
    }

    $rect = New-Object Win32Window+Rect
    if (-not [Win32Window]::GetWindowRect($handle, [ref]$rect)) {
        # The call failed, so the rect is still zeroed. Reading it would give a
        # zero-sized bitmap rather than an error.
        $lastReason = 'GetWindowRect failed'
        Start-Sleep -Milliseconds 250
        continue
    }

    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top

    if ($width -gt 0 -and $height -gt 0) {
        break
    }

    $lastReason = "the window rect is ${width}x${height}"
    Start-Sleep -Milliseconds 250
}

if ($width -le 0 -or $height -le 0) {
    throw "Could not capture the window: $lastReason."
}

[void][Win32Window]::SetForegroundWindow($proc.MainWindowHandle)
Start-Sleep -Milliseconds 600

Write-Output "Window rect $($rect.Left),$($rect.Top) size ${width}x${height}"

$bitmap = New-Object System.Drawing.Bitmap $width, $height
try {
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
        # Written only after the pixels are in the bitmap, so a file that exists
        # is a file that was captured.
        $bitmap.Save($OutputPath, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    finally {
        $graphics.Dispose()
    }
}
finally {
    $bitmap.Dispose()
}

Write-Output "Saved $OutputPath"
