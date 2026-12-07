#Requires -Version 5.1
<#
.SYNOPSIS
    Builds the x64 release of Orrery and packages it for GitHub Releases.

.DESCRIPTION
    Builds orrery for x86_64-pc-windows-msvc, stages the executable together
    with the bundled mpv DLL, LICENSE, THIRD-PARTY-NOTICES.md and README.md,
    compresses the staging directory into
    dist\orrery-<version>-windows-x64.zip and writes dist\SHA256SUMS.txt.

    The mpv DLL is not part of this repository: put the 64-bit mpv-2.dll at
    vendor\mpv\x64\mpv-2.dll before running this script (see docs\BUILDING.md).

.EXAMPLE
    powershell -File scripts\package.ps1 -Version 0.1.0
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^\d+\.\d+\.\d+([-.][0-9A-Za-z.-]+)?$') {
    throw "Invalid -Version '$Version': expected a version such as 0.1.0 or 0.1.0-rc.1."
}

$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$exePath = Join-Path $root "target\$target\release\orrery.exe"
$mpvDll = Join-Path $root 'vendor\mpv\x64\mpv-2.dll'
$licensePath = Join-Path $root 'LICENSE'
$noticesPath = Join-Path $root 'docs\THIRD-PARTY-NOTICES.md'
$readmePath = Join-Path $root 'README.md'
$distDir = Join-Path $root 'dist'
$stagingDir = Join-Path $distDir 'staging'
$zipName = "orrery-$Version-windows-x64.zip"
$zipPath = Join-Path $distDir $zipName
$sumsPath = Join-Path $distDir 'SHA256SUMS.txt'

Write-Host "==> Building orrery (release, $target)"
Push-Location $root
try {
    cargo build --release --target $target
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE."
    }
}
finally {
    Pop-Location
}

if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
    throw "Release executable not found at $exePath after the build."
}

if (-not (Test-Path -LiteralPath $mpvDll -PathType Leaf)) {
    throw @"
The bundled mpv DLL is missing: $mpvDll

Download a 64-bit Windows mpv build (see docs\BUILDING.md), extract
mpv-2.dll and place it at vendor\mpv\x64\mpv-2.dll, then run this script again.
The DLL is required in the release archive because the engine loads it from
<exe dir>\vendor\mpv\x64\mpv-2.dll at runtime.
"@
}

foreach ($required in @($licensePath, $noticesPath, $readmePath)) {
    if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "Required file is missing: $required"
    }
}

Write-Host "==> Staging release files"
if (Test-Path -LiteralPath $stagingDir) {
    Remove-Item -LiteralPath $stagingDir -Recurse -Force
}

try {
    New-Item -ItemType Directory -Path $stagingDir | Out-Null
    Copy-Item -LiteralPath $exePath -Destination $stagingDir
    Copy-Item -LiteralPath $licensePath -Destination $stagingDir
    Copy-Item -LiteralPath $readmePath -Destination $stagingDir
    Copy-Item -LiteralPath $noticesPath -Destination (Join-Path $stagingDir 'THIRD-PARTY-NOTICES.md')

    # Keep the DLL where the engine looks for it: <exe dir>\vendor\mpv\x64\mpv-2.dll
    $stagedMpvDir = Join-Path $stagingDir 'vendor\mpv\x64'
    New-Item -ItemType Directory -Path $stagedMpvDir -Force | Out-Null
    Copy-Item -LiteralPath $mpvDll -Destination $stagedMpvDir

    Write-Host "==> Creating dist\$zipName"
    if (Test-Path -LiteralPath $zipPath) {
        Remove-Item -LiteralPath $zipPath -Force
    }
    Compress-Archive -Path (Join-Path $stagingDir '*') -DestinationPath $zipPath
}
finally {
    if (Test-Path -LiteralPath $stagingDir) {
        Remove-Item -LiteralPath $stagingDir -Recurse -Force
    }
}

Write-Host "==> Writing dist\SHA256SUMS.txt"
$hash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $zipName" | Set-Content -LiteralPath $sumsPath -Encoding ASCII

Write-Host ''
Write-Host 'Packaged:'
Write-Host "  $zipPath"
Write-Host "  $sumsPath"
