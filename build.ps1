#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param(
    [string] $Version = '',
    [ValidateSet('Debug', 'Release')][string] $Configuration = 'Release',
    [switch] $Release,
    [switch] $SkipChecks
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Get-NumericVersion {
    [CmdletBinding()]
    [OutputType([string])]
    param([Parameter(Mandatory)][string] $BuildVersion)
    $base = $BuildVersion -replace '-.*$', ''
    $source = $base.Split('.')
    $parts = @(foreach ($index in 0..3) {
            $value = 0
            if ($index -lt $source.Count -and [int]::TryParse($source[$index], [ref]$value)) { $value } else { 0 }
        })
    $parts -join '.'
}

Set-Location -LiteralPath $PSScriptRoot
Import-Module -Name (Join-Path $PSScriptRoot 'scripts/RustGate.psm1')
$hooksPath = & { $ErrorActionPreference = 'Continue'; git config --get core.hooksPath 2>$null }
if ($LASTEXITCODE -notin @(0, 1)) { throw "git config failed ($LASTEXITCODE)" }
if ($hooksPath -ne 'D:/Github/_tests/_hooks') {
    git config core.hooksPath 'D:/Github/_tests/_hooks'
    if ($LASTEXITCODE -ne 0) { throw "git config failed ($LASTEXITCODE)" }
    Write-Host 'Activated central hooks via core.hooksPath'
}
if ([string]::IsNullOrWhiteSpace($Version)) {
    $today = Get-Date -Format 'yyyy.M.d'
    $statePath = Join-Path $PSScriptRoot 'build/local_build_state.json'
    $counter = 0
    if (Test-Path -LiteralPath $statePath) {
        $state = [IO.File]::ReadAllText($statePath) | ConvertFrom-Json
        $date = $state.PSObject.Properties['date']
        $sequence = $state.PSObject.Properties['counter']
        if ($date -and $sequence -and $date.Value -eq $today) { $counter = [int]$sequence.Value + 1 }
    }
    $null = [IO.Directory]::CreateDirectory((Split-Path -Parent $statePath))
    $uid = ([guid]::NewGuid().ToString('N').Substring(0, 4)).ToUpperInvariant()
    $Version = "$today.$counter-$uid"
    [IO.File]::WriteAllText($statePath, (@{ date = $today; counter = $counter } | ConvertTo-Json -Depth 2))
}
$numericVersion = Get-NumericVersion -BuildVersion $Version
[IO.File]::WriteAllText((Join-Path $PSScriptRoot 'version.txt'), $Version)
Write-Host "Build version: $Version"
$previousVersion = $env:MWS_VERSION
try {
    $env:MWS_VERSION = $Version
    if (-not $SkipChecks) { Invoke-RustGate }
    $cargoProfile = @()
    if ($Release -or $Configuration -eq 'Release') { $cargoProfile = @('--release') }
    cargo build --locked @cargoProfile
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally {
    $env:MWS_VERSION = $previousVersion
}
if (-not $Release) { exit 0 }

$releaseDir = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot 'release'))
$appDir = Join-Path $releaseDir 'app'
if ((Split-Path -Parent $releaseDir) -ne $PSScriptRoot) { throw "Invalid release folder: $releaseDir" }
if (Test-Path -LiteralPath $releaseDir) { Remove-Item -LiteralPath $releaseDir -Recurse -Force }
$null = [IO.Directory]::CreateDirectory($appDir)
$exe = Join-Path $PSScriptRoot 'target/x86_64-pc-windows-msvc/release/MultiWindowShare.exe'
Copy-Item -LiteralPath $exe -Destination $appDir
$licensePath = Join-Path $PSScriptRoot 'LICENSE'
if (-not (Test-Path -LiteralPath $licensePath)) { throw 'LICENSE is required for release packaging.' }
Copy-Item -LiteralPath $licensePath -Destination $appDir
$publishedFiles = @(Get-ChildItem -LiteralPath $appDir -Force)
$names = @($publishedFiles.Name | Sort-Object)
if ($publishedFiles.Count -ne 2 -or ($names -join ',') -ne 'LICENSE,MultiWindowShare.exe' -or
    @($publishedFiles | Where-Object PSIsContainer).Count -ne 0) {
    throw 'Release publish should produce exactly one executable file.'
}
$publishedExe = Get-Item -LiteralPath (Join-Path $appDir 'MultiWindowShare.exe')
$zipPath = Join-Path $releaseDir "MultiWindowShare-v$Version-win-x64.zip"
Compress-Archive -LiteralPath $publishedFiles.FullName -DestinationPath $zipPath -CompressionLevel Optimal
$zipHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $zipPath).Hash.ToLowerInvariant()
$makeNsis = Join-Path ${env:ProgramFiles(x86)} 'NSIS/makensis.exe'
if (-not (Test-Path -LiteralPath $makeNsis)) {
    $onPath = Get-Command -Name makensis -ErrorAction SilentlyContinue
    if (-not $onPath) {
        throw "makensis not found at $makeNsis or on PATH (install NSIS 3 from https://nsis.sourceforge.io)"
    }
    $makeNsis = $onPath.Source
}
$setupPath = Join-Path $releaseDir "MultiWindowShare-Setup-$Version.exe"
$nsisArguments = @('/V2', '/WX', "/DVERSION=$Version", "/DVIVERSION=$numericVersion", "/DPAYLOAD=$appDir",
    "/DOUTFILE=$setupPath", (Join-Path $PSScriptRoot 'installer/installer.nsi'))
& $makeNsis @nsisArguments
if ($LASTEXITCODE -ne 0) { throw "makensis failed ($LASTEXITCODE)" }
$setupHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $setupPath).Hash.ToLowerInvariant()
$exeSizeMb = [Math]::Round($publishedExe.Length / 1MB, 2)
Write-Host "Release exe:   $($publishedExe.FullName) ($exeSizeMb MB)"
Write-Host "Release zip:   $zipPath"
Write-Host "SHA256:        $zipHash"
Write-Host "Release setup: $setupPath"
Write-Host "SHA256:        $setupHash"
exit 0
