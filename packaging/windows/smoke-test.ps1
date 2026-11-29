# Starts Snowfall.exe in benchmark mode, waits for it to quit on its own
# and checks that it rendered frames.
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [int]$Seconds = 5
)
$ErrorActionPreference = "Stop"
$report = Join-Path $env:LOCALAPPDATA "Snowfall\bench.txt"
Remove-Item $report -ErrorAction SilentlyContinue

$p = Start-Process -FilePath $Exe -ArgumentList "--bench", "$Seconds", "--fresh", "--no-tray", "--ignore-fullscreen" -PassThru
if (-not $p.WaitForExit(($Seconds + 60) * 1000)) {
    $p.Kill()
    throw "Snowfall did not exit after $Seconds s of benchmarking"
}
if ($p.ExitCode -ne 0) { throw "Snowfall exited with code $($p.ExitCode)" }
if (-not (Test-Path $report)) { throw "No benchmark report at $report" }
Get-Content $report
$samples = Select-String -Path $report -Pattern "render=\s*([0-9.]+)ms"
if (-not $samples) { throw "The benchmark report has no samples" }
$maxRender = ($samples | ForEach-Object { [double]$_.Matches[0].Groups[1].Value } | Measure-Object -Maximum).Maximum
if ($maxRender -le 0) { throw "Snowfall ran but drew nothing (render time 0 in every sample)" }
Write-Host "OK: Snowfall ran, rendered and quit cleanly"
