#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param(
    [string] $Root = ''
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $Root) {
    $Root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
}
$errors = New-Object System.Collections.Generic.List[string]

$tracked = @(& git -C $Root ls-files '*.ps1' '*.psm1' '*.psd1')
if ($LASTEXITCODE -ne 0) { throw "git ls-files failed in $Root ($LASTEXITCODE)" }

foreach ($relative in $tracked) {
    if (-not $relative) { continue }
    $path = Join-Path $Root $relative
    if (-not (Test-Path -LiteralPath $path)) { continue }
    $parseErrors = $null
    $null = [System.Management.Automation.Language.Parser]::ParseFile($path, [ref]$null, [ref]$parseErrors)
    foreach ($parseError in @($parseErrors)) {
        if (-not $parseError) { continue }
        $position = "$($parseError.Extent.StartLineNumber):$($parseError.Extent.StartColumnNumber)"
        $null = $errors.Add("$relative (line $position): $($parseError.Message)")
    }
}

if ($errors.Count -gt 0) {
    Write-Host 'PowerShell syntax errors:'
    foreach ($message in $errors) { Write-Host "  $message" }
    throw "Found $($errors.Count) PowerShell syntax error(s)."
}

Write-Host "Parsed $($tracked.Count) tracked PowerShell file(s) cleanly."
exit 0
