#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Append', 'Promote', 'Notes')]
    [string] $Mode,

    [string] $Range,
    [string] $Version,
    [switch] $ForVersion,
    [string] $RepoRoot,
    [datetime] $NowUtc = ([datetime]::UtcNow)
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Read-TextUtf8 {
    [CmdletBinding()]
    [OutputType([string])]
    param([string] $Path)
    return [System.IO.File]::ReadAllText($Path, [System.Text.UTF8Encoding]::new($false))
}

function Write-TextUtf8 {
    [CmdletBinding()]
    [OutputType([void])]
    param([string] $Path, [string] $Content)
    [System.IO.File]::WriteAllText($Path, $Content, [System.Text.UTF8Encoding]::new($false))
}

function Get-CentralTimeZone {
    [CmdletBinding()]
    [OutputType([System.TimeZoneInfo])]
    param()
    foreach ($id in @('Central Standard Time', 'America/Chicago')) {
        try { return [System.TimeZoneInfo]::FindSystemTimeZoneById($id) }
        catch [System.TimeZoneNotFoundException] { continue }
        catch [System.InvalidTimeZoneException] { continue }
    }
    throw 'Could not resolve the America/Chicago release time zone.'
}

function Get-ReleaseDateStamp {
    [CmdletBinding()]
    [OutputType([string])]
    param([datetime] $NowUtc, [string] $Format)

    $utc = $NowUtc
    if ($utc.Kind -ne [System.DateTimeKind]::Utc) {
        $utc = $utc.ToUniversalTime()
    }
    $central = [System.TimeZoneInfo]::ConvertTimeFromUtc($utc, (Get-CentralTimeZone))
    return $central.ToString($Format, [System.Globalization.CultureInfo]::InvariantCulture)
}

function Remove-BuildStamp {
    [CmdletBinding()]
    [OutputType([string])]
    param([string] $Subject)
    return ($Subject -replace ' \(\d{4}\.\d+\.\d+\.\d+(-[A-Fa-f0-9]{4,8})?\)$', '').Trim()
}

function Convert-SubjectToEntry {
    [CmdletBinding()]
    [OutputType([hashtable])]
    param([string] $Sha, [string] $Subject)

    $stripped = Remove-BuildStamp -Subject $Subject
    if ([string]::IsNullOrWhiteSpace($stripped)) { return $null }
    if ($stripped -match '\[skip changelog\]') { return $null }
    if ($stripped -match '^Merge ') { return $null }

    $pattern = '^(?<type>feat|fix|perf|refactor|docs|build|ci|chore|test|revert)' +
    '(?:\((?<scope>[^)]+)\))?(?<bang>!)?:\s+(?<desc>.+)$'
    $match = [regex]::Match($stripped, $pattern)
    if (-not $match.Success) {
        return @{ Bucket = 'Changed'; Bullet = "- $stripped ($($Sha.Substring(0, 7)))" }
    }

    $type = $match.Groups['type'].Value
    $scope = $match.Groups['scope'].Value
    $desc = $match.Groups['desc'].Value
    if ($desc.Length -gt 0) {
        $desc = $desc.Substring(0, 1).ToUpper() + $desc.Substring(1)
    }

    $bucket = switch ($type) {
        'feat' { 'Added' }
        'fix' { 'Fixed' }
        'perf' { 'Changed' }
        'refactor' { 'Changed' }
        'revert' { 'Changed' }
        'chore' {
            if ($scope -and $scope -match '^deps') { 'Changed' } else { $null }
        }
        default { $null }
    }
    if (-not $bucket) { return $null }
    if ($match.Groups['bang'].Success) { $bucket = 'Breaking' }

    $scopePrefix = if ($scope) { "**${scope}:** " } else { '' }
    return @{ Bucket = $bucket; Bullet = "- $scopePrefix$desc ($($Sha.Substring(0, 7)))" }
}

function Get-UnreleasedBody {
    [CmdletBinding()]
    [OutputType([string])]
    param([string] $Content)
    $pattern = '(?ms)^## Unreleased\s*(?<body>.*?)(?=^---|\z)'
    $match = [regex]::Match($Content, $pattern)
    if (-not $match.Success) { return '' }
    return $match.Groups['body'].Value.Trim()
}

if (-not $RepoRoot) {
    $RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
}

$ChangelogPath = Join-Path $RepoRoot 'CHANGELOG.md'
if (-not (Test-Path -LiteralPath $ChangelogPath)) {
    throw "CHANGELOG.md not found at $ChangelogPath"
}

if ($Mode -eq 'Append') {
    if ([string]::IsNullOrWhiteSpace($Range)) { throw '-Range is required for Append mode.' }
    $content = Read-TextUtf8 -Path $ChangelogPath
    if ($content -notmatch '(?m)^## Unreleased\s*$') {
        throw 'CHANGELOG.md must contain a ## Unreleased section.'
    }

    $entriesByBucket = [ordered]@{
        Breaking = New-Object System.Collections.Generic.List[string]
        Added    = New-Object System.Collections.Generic.List[string]
        Changed  = New-Object System.Collections.Generic.List[string]
        Fixed    = New-Object System.Collections.Generic.List[string]
    }

    $lines = & git -C $RepoRoot log --no-merges --format='%H%x09%s' $Range
    if ($LASTEXITCODE -ne 0) { throw "git log failed ($LASTEXITCODE)" }
    $newCount = 0
    foreach ($line in $lines) {
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        $parts = $line -split "`t", 2
        if ($parts.Count -ne 2) { continue }
        $entry = Convert-SubjectToEntry -Sha $parts[0] -Subject $parts[1]
        if ($null -ne $entry) {
            $null = $entriesByBucket[$entry.Bucket].Add($entry.Bullet)
            $newCount++
        }
    }

    if ($newCount -eq 0) {
        Write-Host 'No changelog entries produced.'
        exit 0
    }

    $current = 'Changed'
    foreach ($line in ((Get-UnreleasedBody -Content $content) -split "`r?`n")) {
        if ($line -match '^###\s+(?<name>.+?)\s*$') {
            $current = $Matches['name']
            if (-not $entriesByBucket.Contains($current)) {
                $entriesByBucket[$current] = New-Object System.Collections.Generic.List[string]
            }
            continue
        }
        if ($current -and $line -match '^- ' -and -not $entriesByBucket[$current].Contains($line)) {
            $null = $entriesByBucket[$current].Add($line)
        }
    }

    $newBodyLines = New-Object System.Collections.Generic.List[string]
    foreach ($name in @($entriesByBucket.Keys)) {
        if ($entriesByBucket[$name].Count -eq 0) { continue }
        $null = $newBodyLines.Add("### $name")
        $null = $newBodyLines.Add('')
        foreach ($bullet in $entriesByBucket[$name]) {
            $null = $newBodyLines.Add($bullet)
        }
        $null = $newBodyLines.Add('')
    }

    $newBody = (($newBodyLines -join "`n").TrimEnd()) + "`n`n"

    $section = [regex]::Match($content, '(?ms)^## Unreleased\s*(?<body>.*?)(?=^---|\z)')
    $updated = $content.Substring(0, $section.Index) + "## Unreleased`n`n$newBody" +
    $content.Substring($section.Index + $section.Length)
    Write-TextUtf8 -Path $ChangelogPath -Content $updated
    exit 0
}

if ($Mode -eq 'Promote') {
    if ([string]::IsNullOrWhiteSpace($Version)) { throw '-Version is required for Promote mode.' }
    $content = Read-TextUtf8 -Path $ChangelogPath
    $body = Get-UnreleasedBody -Content $content
    $date = Get-ReleaseDateStamp -NowUtc $NowUtc -Format 'yyyy-MM-dd'
    $replacement = "## Unreleased`n`n---`n`n## $Version - $date`n`n"
    if (-not [string]::IsNullOrWhiteSpace($body)) {
        $replacement += "$body`n`n"
    }
    $updated = [regex]::Replace($content, '(?ms)^## Unreleased\s*.*?(?=^---|\z)', $replacement.TrimEnd() + "`n`n", 1)
    Write-TextUtf8 -Path $ChangelogPath -Content $updated
    exit 0
}

if ($Mode -eq 'Notes') {
    $content = Read-TextUtf8 -Path $ChangelogPath
    if ($ForVersion) {
        if ([string]::IsNullOrWhiteSpace($Version)) { throw '-Version is required with -ForVersion.' }
        $escaped = [regex]::Escape($Version)
        $match = [regex]::Match($content, "(?ms)^## $escaped\b[^\n]*\n(?<body>.*?)(?=^---|\z)")
        if ($match.Success) {
            $match.Groups['body'].Value.Trim()
        }
    } else {
        Get-UnreleasedBody -Content $content
    }
}
exit 0
