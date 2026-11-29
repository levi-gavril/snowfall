# Builds Snowfall.exe, the portable zip and (if Inno Setup is installed)
# the installer for one architecture.
#   pwsh packaging/windows/make-release.ps1 -Arch x64
param([ValidateSet("x64", "arm64")][string]$Arch = "x64")
$ErrorActionPreference = "Stop"
$root = Resolve-Path "$PSScriptRoot\..\.."
Set-Location $root
$target = if ($Arch -eq "arm64") { "aarch64-pc-windows-msvc" } else { "x86_64-pc-windows-msvc" }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

cargo build -p snowfall --release --target $target
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$dist = Join-Path $root "dist"
$out = Join-Path $dist $Arch
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item "target\$target\release\Snowfall.exe" "$out\Snowfall.exe" -Force

# Portable zip: the exe plus docs. No installation, no admin rights.
$portable = Join-Path $dist "Snowfall-portable-$Arch"
Remove-Item $portable -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item "$out\Snowfall.exe", "LICENSE" $portable
Copy-Item "docs\USER_GUIDE.md" "$portable\User Guide.md"
Compress-Archive -Path "$portable\*" -DestinationPath "$dist\Snowfall-portable-$Arch.zip" -Force
$suffix = if ($Arch -eq "x64") { "" } else { "-$Arch" }
Copy-Item "$out\Snowfall.exe" "$dist\Snowfall$suffix.exe" -Force

$candidates = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
)
$iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iscc) {
    & $iscc "/DAppVersion=$version" "/DArch=$Arch" "packaging\windows\snowfall.iss"
    if ($LASTEXITCODE -ne 0) { throw "installer build failed" }
} else {
    Write-Warning "Inno Setup not found; skipping the installer."
}
Get-ChildItem $dist -File | Format-Table Name, Length
