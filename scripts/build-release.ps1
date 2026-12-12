# F11-04: WahaDesk Release Build, Optional Authenticode Signing & SHA-256 Manifest Generator
# Usage: powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 [-WithCalls]

param(
    [switch]$WithCalls
)

$ErrorActionPreference = "Stop"
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\Program Files\Go\bin;" + $env:PATH

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

Write-Host "==> 1/4 Building WahaDesk Rust release binary..."
if ($WithCalls) {
    cargo build --release -p wahadesk-app --features calls
} else {
    cargo build --release -p wahadesk-app
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> 2/4 Building WahaDesk Go embedded engine release binary..."
$stagingDir = Join-Path $root "dist\staging"
New-Item -ItemType Directory -Force -Path $stagingDir | Out-Null

Push-Location (Join-Path $root "engine\wahadesk-engine")
go build -trimpath -ldflags="-s -w" -o (Join-Path $stagingDir "wahadesk-engine.exe") .
if ($LASTEXITCODE -ne 0) { Pop-Location; exit $LASTEXITCODE }
Pop-Location

Copy-Item -Force (Join-Path $root "target\release\wahadesk.exe") (Join-Path $stagingDir "wahadesk.exe")

# Optional Authenticode signing when certificate thumbprint is provided in environment
if ($env:WAHADESK_SIGN_THUMBPRINT) {
    Write-Host "==> 3/4 Signing binaries with Authenticode SHA-256..."
    $signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if (-not $signtool) {
        throw "WAHADESK_SIGN_THUMBPRINT is set, but signtool.exe was not found on PATH."
    }
    foreach ($bin in @("wahadesk.exe", "wahadesk-engine.exe")) {
        $p = Join-Path $stagingDir $bin
        & $signtool.Source sign /sha1 $env:WAHADESK_SIGN_THUMBPRINT /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $p
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
} else {
    Write-Host "==> 3/4 Skipping Authenticode signing (set WAHADESK_SIGN_THUMBPRINT to enable)."
}

Write-Host "==> 4/4 Generating SHA256SUMS.txt checksum manifest..."
$sumLines = @("# WahaDesk Release SHA-256 Checksums")
foreach ($bin in @("wahadesk.exe", "wahadesk-engine.exe")) {
    $p = Join-Path $stagingDir $bin
    $h = (Get-FileHash -Algorithm SHA256 -Path $p).Hash.ToLowerInvariant()
    $sumLines += "$h  $bin"
}
$manifestPath = Join-Path $stagingDir "SHA256SUMS.txt"
Set-Content -Path $manifestPath -Value $sumLines -Encoding UTF8

# Build Inno Setup installer if ISCC.exe is installed
$iscc = Get-Command iscc.exe -ErrorAction SilentlyContinue
if ($iscc) {
    Write-Host "==> Packaging Windows installer via Inno Setup..."
    & $iscc.Source (Join-Path $root "packaging\wahadesk.iss")
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $installer = Get-ChildItem (Join-Path $root "dist\WahaDesk-Setup-*.exe") | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($installer) {
        $ih = (Get-FileHash -Algorithm SHA256 -Path $installer.FullName).Hash.ToLowerInvariant()
        Add-Content -Path (Join-Path $root "dist\SHA256SUMS.txt") -Value "$ih  $($installer.Name)" -Encoding UTF8
    }
} else {
    Write-Host "==> Inno Setup (iscc.exe) not found; staged release binaries + SHA256SUMS.txt ready at $stagingDir"
}

Write-Host "Release artifacts ready in $stagingDir"
