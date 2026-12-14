#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param(
    [ValidateSet('Debug', 'Release')][string] $Configuration = 'Release',
    [switch] $EndToEnd
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

Set-Location -LiteralPath $PSScriptRoot
Import-Module -Name (Join-Path $PSScriptRoot '.github/lint/RustGate.psm1')
Invoke-RustGate -Configuration $Configuration
if ($EndToEnd) {
    $previousVersion = $env:MWS_VERSION
    $previousOld = $env:MWS_E2E_OLD_EXE
    $previousNew = $env:MWS_E2E_NEW_EXE
    $cargoProfile = @()
    $cargoProfileFolder = 'debug'
    if ($Configuration -eq 'Release') {
        $cargoProfile = @('--release')
        $cargoProfileFolder = 'release'
    }
    try {
        $paths = @(foreach ($version in @('2026.10.1.0', '2026.11.1.0')) {
                $env:MWS_VERSION = $version
                $target = Join-Path $PSScriptRoot "target/end-to-end/$version"
                cargo build --locked --bin MultiWindowShare --target-dir $target @cargoProfile | Out-Host
                if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
                Join-Path $target "x86_64-pc-windows-msvc/$cargoProfileFolder/MultiWindowShare.exe"
            })
        $env:MWS_VERSION = $previousVersion
        $env:MWS_E2E_OLD_EXE = $paths[0]
        $env:MWS_E2E_NEW_EXE = $paths[1]
        cargo test --locked -p multiwindowshare --test updater @cargoProfile -- --ignored --nocapture
        if ($LASTEXITCODE -ne 0) { throw "end-to-end update test failed ($LASTEXITCODE)" }
    } finally {
        $env:MWS_VERSION = $previousVersion
        $env:MWS_E2E_OLD_EXE = $previousOld
        $env:MWS_E2E_NEW_EXE = $previousNew
    }
}
exit 0
