#!/usr/bin/env pwsh
[CmdletBinding()]
param(
    [switch] $Check,
    [switch] $ChangedOnly,
    [string] $ChangedBase = 'origin/main'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Get-ChangedRustFile {
    [CmdletBinding()]
    [OutputType([string[]])]
    param([string] $Base)
    $range = "$Base...HEAD"
    $committed = & {
        param([string] $Revision)
        $ErrorActionPreference = 'Continue'
        git diff --name-only --diff-filter=ACMRT $Revision 2>$null
    } $range
    if ($LASTEXITCODE -ne 0) {
        $range = "$Base..HEAD"
        $committed = & {
            param([string] $Revision)
            $ErrorActionPreference = 'Continue'
            git diff --name-only --diff-filter=ACMRT $Revision 2>$null
        } $range
    }
    if ($LASTEXITCODE -ne 0) { $committed = @() }
    $staged = @(git diff --cached --name-only --diff-filter=ACMRT)
    if ($LASTEXITCODE -ne 0) { throw "git diff failed ($LASTEXITCODE)" }
    @($committed; $staged) | Sort-Object -Unique | Where-Object { $_ -match '\.rs$' -and (Test-Path -LiteralPath $_) }
}

Set-Location -LiteralPath (Join-Path $PSScriptRoot '../..')
Import-Module -Name (Join-Path $PSScriptRoot 'RustGate.psm1')
if (-not $Check) {
    if ($ChangedOnly) {
        $files = @(Get-ChangedRustFile -Base $ChangedBase)
        if ($files.Count -eq 0) {
            Write-Host 'lint: no changed Rust files to format-check.'
        } else {
            rustfmt --edition 2024 --config skip_children=true @files
            if ($LASTEXITCODE -ne 0) { throw "rustfmt failed ($LASTEXITCODE)" }
        }
    } else {
        cargo fmt
        if ($LASTEXITCODE -ne 0) { throw "cargo fmt failed ($LASTEXITCODE)" }
    }
}
Invoke-RustGate -SkipTests
Write-Host 'lint: passed.'
exit 0
