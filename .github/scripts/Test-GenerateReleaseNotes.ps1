#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Join-Path ([System.IO.Path]::GetTempPath()) ('mws-notes-test-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Force -Path $root
try {
    $content = @'
# Changelog

## Unreleased

---

## v2026.8.18.0 - 2026-08-18

### Added
- **audio:** Route the mix to the chosen sink (abcdef0)

---
'@
    [IO.File]::WriteAllText((Join-Path $root 'CHANGELOG.md'), $content)

    & git -C $root init -q .

    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $root config user.name 'MultiWindowShare Tests'
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $root config user.email 'mws-tests@example.invalid'
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $root add .
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $root commit -q -m 'initial'
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }

    $arguments = @{
        Tag           = 'v2026.8.18.0'
        Repo          = 'RealWhyKnot/MultiWindowShare'
        SetupName     = 'MultiWindowShare-Setup-2026.8.18.0.exe'
        ZipName       = 'MultiWindowShare-v2026.8.18.0-win-x64.zip'
        IntegrityName = 'MultiWindowShare-v2026.8.18.0.integrity.tsv'
        RepoRoot      = $root
    }

    $notes = & (Join-Path $PSScriptRoot 'Generate-ReleaseNotes.ps1') @arguments
    if ($LASTEXITCODE -ne 0) { throw "release notes failed ($LASTEXITCODE)" }

    $text = $notes -join "`n"
    $expected = @('Route the mix to the chosen sink',
        'MultiWindowShare-v2026.8.18.0-win-x64.zip',
        'MultiWindowShare-Setup-2026.8.18.0.exe',
        'Get-FileHash -Algorithm SHA256 .\MultiWindowShare-Setup-2026.8.18.0.exe',
        'RealWhyKnot/MultiWindowShare', '## Install',
        'Windows 11, or Windows 10 2004 and later.')
    foreach ($needle in $expected) {
        if ($text -notmatch [regex]::Escape($needle)) {
            throw "Release notes missing expected content: $needle"
        }
    }

    if ($text -match '\.NET') { throw 'Release notes must not require the .NET runtime.' }
    if ($text -match [char]0x2014) {
        throw 'Release notes must stay ASCII.'
    }

    if ($text -match 'Full commit log') {
        throw 'Release notes must omit the comparison link when no prior tag exists.'
    }

    if ($LASTEXITCODE -ne 0) {
        throw "Release notes left exit code $LASTEXITCODE behind."
    }

    & git -C $root tag 'v2026.8.18.0'

    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $root commit -q --allow-empty -m 'second'
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $root tag 'v2026.8.19.0'
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    $arguments = @{
        Tag           = 'v2026.8.19.0'
        Repo          = 'RealWhyKnot/MultiWindowShare'
        SetupName     = 'MultiWindowShare-Setup-2026.8.19.0.exe'
        ZipName       = 'MultiWindowShare-v2026.8.19.0-win-x64.zip'
        IntegrityName = 'MultiWindowShare-v2026.8.19.0.integrity.tsv'
        RepoRoot      = $root
    }
    $followUp = & (Join-Path $PSScriptRoot 'Generate-ReleaseNotes.ps1') @arguments
    if ($LASTEXITCODE -ne 0) { throw "release notes failed ($LASTEXITCODE)" }

    if (($followUp -join "`n") -notmatch 'compare/v2026\.8\.18\.0\.\.\.v2026\.8\.19\.0') {
        throw 'Release notes must link the comparison range when a prior tag exists.'
    }

    if ($LASTEXITCODE -ne 0) {
        throw "Release notes left exit code $LASTEXITCODE behind on the follow-up release."
    }

    & git -C $root commit -q --allow-empty -m 'third'

    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    $arguments = @{
        Tag           = 'v2026.8.20.0'
        Repo          = 'RealWhyKnot/MultiWindowShare'
        SetupName     = 'MultiWindowShare-Setup-2026.8.20.0.exe'
        ZipName       = 'MultiWindowShare-v2026.8.20.0-win-x64.zip'
        IntegrityName = 'MultiWindowShare-v2026.8.20.0.integrity.tsv'
        RepoRoot      = $root
        Ref           = 'HEAD'
    }
    $untagged = & (Join-Path $PSScriptRoot 'Generate-ReleaseNotes.ps1') @arguments
    if ($LASTEXITCODE -ne 0) { throw "release notes failed ($LASTEXITCODE)" }

    if (($untagged -join "`n") -notmatch 'compare/v2026\.8\.19\.0\.\.\.v2026\.8\.20\.0') {
        throw 'Release notes must link the comparison range from -Ref when the tag does not exist yet.'
    }
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host 'Release notes script passed.'
exit 0
