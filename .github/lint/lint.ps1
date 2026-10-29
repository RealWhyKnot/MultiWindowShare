#!/usr/bin/env pwsh
[CmdletBinding()]
param(
    [switch] $Check,
    [switch] $ChangedOnly,
    [string] $ChangedBase = "origin/main",
    [switch] $NoRestore
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest
Set-Location (Join-Path $PSScriptRoot "../..")

function Invoke-Step {
    param(
        [Parameter(Mandatory=$true)][string] $Name,
        [Parameter(Mandatory=$true)][scriptblock] $Command
    )

    Write-Host "lint: $Name"
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "$Name failed with exit code $LASTEXITCODE"
    }
}

function Get-ChangedCSharpFiles {
    param([string] $Base)

    $output = @()
    $committed = & git diff --name-only --diff-filter=ACMRT "$Base...HEAD" 2>$null
    if ($LASTEXITCODE -ne 0) {
        $committed = & git diff --name-only --diff-filter=ACMRT "$Base..HEAD" 2>$null
    }
    if ($LASTEXITCODE -eq 0 -and $committed) {
        $output += @($committed)
    }
    $global:LASTEXITCODE = 0

    $staged = & git diff --cached --name-only --diff-filter=ACMRT 2>$null
    if ($LASTEXITCODE -eq 0 -and $staged) {
        $output += @($staged)
    }
    $global:LASTEXITCODE = 0

    $files = @()
    foreach ($file in @($output | Select-Object -Unique)) {
        if ($file -match '\.cs$' -and
            $file -notmatch '(^|/)(bin|obj|build|release|stage)(/|$)') {
            $files += $file
        }
    }
    return $files
}

Invoke-Step -Name "script syntax and tests" -Command {
    ./.github/scripts/Test-ScriptSyntax.ps1
    ./.github/scripts/Test-UpdateChangelog.ps1
    ./.github/scripts/Test-GenerateReleaseNotes.ps1
}

if (-not $NoRestore) {
    Invoke-Step -Name "restore" -Command {
        dotnet restore MultiWindowShare.slnx
    }
}

$formatArgs = @("format", "MultiWindowShare.slnx", "--verbosity", "minimal")
if ($NoRestore) {
    $formatArgs += "--no-restore"
}
if ($Check) {
    $formatArgs += "--verify-no-changes"
}

$skipFormat = $false
if ($ChangedOnly) {
    $changedCSharp = @(Get-ChangedCSharpFiles -Base $ChangedBase)
    if ($changedCSharp.Count -eq 0) {
        Write-Host "lint: no changed C# files to format-check."
        $skipFormat = $true
    } else {
        $formatArgs += "--include"
        $formatArgs += $changedCSharp
    }
}

if (-not $skipFormat) {
    Invoke-Step -Name "dotnet format" -Command {
        dotnet @formatArgs
    }
}

Invoke-Step -Name "warnings as errors" -Command {
    dotnet build MultiWindowShare.slnx --configuration Release /warnaserror
}

Write-Host "lint: passed."
