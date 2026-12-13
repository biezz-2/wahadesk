# Build the WahaDesk Windows installer (Inno Setup) from staged binaries.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 -StagingDir D:\path\to\dist\staging -OutputDir D:\path\to\dist\installer
#
# Defaults: staging = <repo>\dist\staging, output = <repo>\dist\installer,
# version = [workspace.package] version in Cargo.toml. Point -StagingDir at
# any folder holding wahadesk.exe + wahadesk-engine.exe to rebuild the
# installer from a different (e.g. final) build without editing any script.
# Requires Inno Setup 6.3+ (ISCC.exe): winget install --id JRSoftware.InnoSetup --exact --scope user

param(
    [string]$StagingDir,
    [string]$OutputDir,
    [string]$Version,
    [string]$IsccPath,
    [switch]$SkipIfNoIscc
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

function Resolve-Absolute([string]$Path, [string]$Default) {
    if (-not $Path) { return $Default }
    if ([IO.Path]::IsPathRooted($Path)) { return [IO.Path]::GetFullPath($Path) }
    return [IO.Path]::GetFullPath((Join-Path (Get-Location).Path $Path))
}

$StagingDir = Resolve-Absolute $StagingDir (Join-Path $root "dist\staging")
$OutputDir = Resolve-Absolute $OutputDir (Join-Path $root "dist\installer")

if (-not $Version) {
    $cargo = Get-Content -Raw (Join-Path $root "Cargo.toml")
    $m = [regex]::Match($cargo, '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"')
    if (-not $m.Success) { throw "Could not read [workspace.package] version from Cargo.toml; pass -Version." }
    $Version = $m.Groups[1].Value
}
# VersionInfoVersion needs four numeric parts: 0.2.0 -> 0.2.0.0
$parts = @($Version.Split(".") | ForEach-Object { ($_ -replace '[^0-9].*$', '') })
while ($parts.Count -lt 4) { $parts += "0" }
$versionInfo = ($parts[0..3] -join ".")

foreach ($bin in @("wahadesk.exe", "wahadesk-engine.exe")) {
    $p = Join-Path $StagingDir $bin
    if (-not (Test-Path $p) -or (Get-Item $p).Length -eq 0) {
        throw "Staged binary missing or empty: $p (run scripts\build-release.ps1 first, or pass -StagingDir)."
    }
    Write-Host ("Staged {0}: {1} bytes" -f $bin, (Get-Item $p).Length)
}

# The installer bundles SHA256SUMS.txt; generate it only if absent so an
# existing manifest (e.g. from build-release.ps1) is never rewritten here.
$manifest = Join-Path $StagingDir "SHA256SUMS.txt"
if (-not (Test-Path $manifest)) {
    $lines = @("# WahaDesk Release SHA-256 Checksums")
    foreach ($bin in @("wahadesk.exe", "wahadesk-engine.exe")) {
        $h = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $StagingDir $bin)).Hash.ToLowerInvariant()
        $lines += "$h  $bin"
    }
    Set-Content -Path $manifest -Value $lines -Encoding UTF8
    Write-Host "Generated $manifest"
}

if (-not $IsccPath) {
    $cmd = Get-Command iscc.exe -ErrorAction SilentlyContinue
    if ($cmd) { $IsccPath = $cmd.Source }
}
if (-not $IsccPath) {
    $candidates = @(
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"),
        (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe"),
        (Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe"),
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 7\ISCC.exe"),
        (Join-Path $env:ProgramFiles "Inno Setup 7\ISCC.exe")
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path $c)) { $IsccPath = $c; break }
    }
}
if (-not $IsccPath -or -not (Test-Path $IsccPath)) {
    $hint = "Inno Setup (ISCC.exe) not found. Install it with: winget install --id JRSoftware.InnoSetup --exact --scope user"
    if ($SkipIfNoIscc) { Write-Host "==> $hint Skipping installer build."; return }
    throw $hint
}
Write-Host "Using ISCC: $IsccPath"
Write-Host "Version: $Version (VersionInfo $versionInfo)"
Write-Host "Staging: $StagingDir"
Write-Host "Output:  $OutputDir"

New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$iss = Join-Path $root "packaging\wahadesk.iss"
# Quote each /D define so paths containing spaces survive native-arg parsing.
$isccArgs = @(
    ('"/DMyAppVersion=' + $Version + '"'),
    ('"/DMyAppVersionInfo=' + $versionInfo + '"'),
    ('"/DStagingDir=' + $StagingDir + '"'),
    ('"/DInstallerOutputDir=' + $OutputDir + '"'),
    ('"/DRepoRoot=' + $root + '"'),
    $iss
)
& $IsccPath @isccArgs
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }

$installer = Join-Path $OutputDir ("WahaDesk-Setup-" + $Version + "-x64.exe")
if (-not (Test-Path $installer) -or (Get-Item $installer).Length -eq 0) {
    throw "Installer was not produced: $installer"
}
$hash = (Get-FileHash -Algorithm SHA256 -Path $installer).Hash.ToLowerInvariant()
Set-Content -Path ($installer + ".sha256") -Value ("$hash  " + (Split-Path -Leaf $installer)) -Encoding UTF8
Write-Host "INSTALLER_PATH=$installer"
Write-Host ("INSTALLER_SIZE=" + (Get-Item $installer).Length)
Write-Host "INSTALLER_SHA256=$hash"
