# Report whether a PNG screenshot contains rendered content or is blank.
#
# A blank Tauri window is a common failure mode (the frontend failed to load),
# and it is indistinguishable from a working window at a glance. This samples
# the image and reports the number of distinct colours plus the mean brightness,
# so a blank capture can be detected without opening the file.
#
# Development aid only: not part of the application or its test suite.
param(
    [Parameter(Mandatory = $true)]
    [string]$ImagePath
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing

$bitmap = [System.Drawing.Image]::FromFile((Resolve-Path $ImagePath))

try {
    $colours = New-Object 'System.Collections.Generic.HashSet[int]'
    $total = 0
    $sum = 0.0

    # Sample on a coarse grid: enough to characterise the image without
    # walking every pixel of a large capture.
    for ($y = 0; $y -lt $bitmap.Height; $y += 4) {
        for ($x = 0; $x -lt $bitmap.Width; $x += 4) {
            $pixel = $bitmap.GetPixel($x, $y)
            [void]$colours.Add($pixel.ToArgb())
            $sum += ($pixel.R + $pixel.G + $pixel.B) / 3.0
            $total++
        }
    }

    $mean = $sum / $total
    $distinct = $colours.Count

    Write-Output "Size:     $($bitmap.Width)x$($bitmap.Height)"
    Write-Output "Samples:  $total"
    Write-Output "Distinct: $distinct"
    Write-Output ("Mean:     {0:N1}" -f $mean)

    if ($distinct -le 2) {
        Write-Output 'Verdict:  BLANK - the frontend did not render'
        exit 1
    }

    Write-Output 'Verdict:  RENDERED'
}
finally {
    $bitmap.Dispose()
}
