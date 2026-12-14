#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Join-Path ([System.IO.Path]::GetTempPath()) ('mws-changelog-test-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Force -Path $root
try {
    $content = @'
# Changelog

## Unreleased

### Added
- Example entry (abcdef0)

---
'@
    [IO.File]::WriteAllText((Join-Path $root 'CHANGELOG.md'), $content)

    $arguments = @{
        Mode     = 'Promote'
        Version  = 'v2026.6.13.0'
        RepoRoot = $root
        NowUtc   = [datetime]::Parse('2026-06-16T01:30:00Z')
    }
    & (Join-Path $PSScriptRoot 'Update-Changelog.ps1') @arguments
    if ($LASTEXITCODE -ne 0) { throw "changelog script failed ($LASTEXITCODE)" }
    $promoted = [IO.File]::ReadAllText((Join-Path $root 'CHANGELOG.md'))
    if ($promoted -notmatch '## v2026\.6\.13\.0 - 2026-06-15') {
        throw 'Promoted changelog date did not use Central release date.'
    }
    $arguments = @{ Mode = 'Notes'; ForVersion = $true; Version = 'v2026.6.13.0'; RepoRoot = $root }
    $notes = & (Join-Path $PSScriptRoot 'Update-Changelog.ps1') @arguments
    if ($LASTEXITCODE -ne 0) { throw "changelog script failed ($LASTEXITCODE)" }
    if (($notes -join "`n") -notmatch 'Example entry') {
        throw 'Promoted changelog notes were not readable.'
    }

    $repo = Join-Path $root 'repo'
    $null = New-Item -ItemType Directory -Force -Path $repo
    & git -C $repo init --quiet
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $repo config user.email 'test@example.invalid'
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $repo config user.name 'Changelog Test'
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $repo config commit.gpgsign false
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    $content = @'
# Changelog

## Unreleased

- Rewrote the app in Rust with the same behaviour and settings.

### Added
- **ui:** Older entry (abcdef0)

### Changed
- Older change (abcdef1)

---
'@
    [IO.File]::WriteAllText((Join-Path $repo 'CHANGELOG.md'), $content)
    & git -C $repo add CHANGELOG.md
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }
    & git -C $repo commit --quiet --no-verify -m 'feat(ui): Newer entry'
    if ($LASTEXITCODE -ne 0) { throw "git failed ($LASTEXITCODE)" }

    & (Join-Path $PSScriptRoot 'Update-Changelog.ps1') -Mode Append -Range 'HEAD' -RepoRoot $repo
    if ($LASTEXITCODE -ne 0) { throw "changelog script failed ($LASTEXITCODE)" }
    $appended = [IO.File]::ReadAllText((Join-Path $repo 'CHANGELOG.md'))

    $addedHeadings = ([regex]::Matches($appended, '(?m)^### Added\r?$')).Count
    if ($addedHeadings -ne 1) {
        throw "Append should leave one ### Added heading, found $addedHeadings."
    }
    $sectionHeadings = @([regex]::Matches($appended, '(?m)^### .*\r?$')).Count
    $spacedHeadings = @([regex]::Matches($appended, '(?m)^### .*\r?\n\r?\n')).Count
    if ($sectionHeadings -eq 0 -or $spacedHeadings -ne $sectionHeadings) {
        throw "Every ### heading needs a blank line after it; $spacedHeadings of $sectionHeadings do."
    }
    foreach ($expected in @('Newer entry', 'Older entry', 'Older change', 'Rewrote the app in Rust')) {
        if ($appended -notmatch [regex]::Escape($expected)) {
            throw "Append dropped '$expected'."
        }
    }
    if ($appended.IndexOf('Newer entry') -gt $appended.IndexOf('Older entry')) {
        throw 'Append should list new entries above the ones already in Unreleased.'
    }

    & (Join-Path $PSScriptRoot 'Update-Changelog.ps1') -Mode Append -Range 'HEAD' -RepoRoot $repo
    if ($LASTEXITCODE -ne 0) { throw "changelog script failed ($LASTEXITCODE)" }
    $twice = [IO.File]::ReadAllText((Join-Path $repo 'CHANGELOG.md'))
    if (([regex]::Matches($twice, [regex]::Escape('Newer entry'))).Count -ne 1) {
        throw 'Re-running Append over the same range duplicated an entry.'
    }
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host 'Changelog scripts passed.'
exit 0
