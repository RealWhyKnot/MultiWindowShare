#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param(
    [string] $Tag = '',
    [switch] $Prerelease,
    [switch] $DryRun,
    [switch] $SkipInstallerTest,
    [string] $InstallerTest = '',
    [string] $WorkflowsRoot = ''
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Write-Section {
    [CmdletBinding()]
    [OutputType([void])]
    param([string] $Text)
    Write-Host ''
    Write-Host "release: $Text"
}

function Assert-Native {
    [CmdletBinding()]
    [OutputType([void])]
    param([string] $What)
    if ($LASTEXITCODE -ne 0) { throw "$What failed with exit code $LASTEXITCODE" }
}

function Invoke-Git {
    [CmdletBinding()]
    [OutputType([object[]])]
    param([string[]] $Arguments)
    $global:LASTEXITCODE = 0
    $output = @(& git @Arguments)
    if ($LASTEXITCODE -ne 0) { throw "git $($Arguments -join ' ') failed with exit code $LASTEXITCODE" }
    return $output
}

function Invoke-Script {
    [CmdletBinding()]
    [OutputType([object[]])]
    param([string] $Path, [hashtable] $Arguments = @{})
    $global:LASTEXITCODE = 0
    & $Path @Arguments
    Assert-Native -What (Split-Path -Leaf $Path)
}

function Invoke-ChildScript {
    [CmdletBinding()]
    [OutputType([object[]])]
    param([string] $Path, [string[]] $Arguments = @())
    $global:LASTEXITCODE = 0
    & $shell -NoProfile -ExecutionPolicy Bypass -File $Path @Arguments
    Assert-Native -What (Split-Path -Leaf $Path)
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

function Get-DateStamp {
    [CmdletBinding()]
    [OutputType([string])]
    param()
    $central = [System.TimeZoneInfo]::ConvertTimeFromUtc([datetime]::UtcNow, (Get-CentralTimeZone))
    return $central.ToString('yyyy.M.d', [System.Globalization.CultureInfo]::InvariantCulture)
}

function Get-NextRevision {
    [CmdletBinding()]
    [OutputType([int])]
    param([string] $DateStamp)
    $pattern = "^v$([regex]::Escape($DateStamp))\.(\d+)(-[A-Za-z0-9][A-Za-z0-9.-]*)?$"
    $highest = -1
    foreach ($existing in @(Invoke-Git -Arguments @('tag', '--list', "v$DateStamp.*"))) {
        if ($existing -match $pattern) {
            $value = [int] $Matches[1]
            if ($value -gt $highest) { $highest = $value }
        }
    }
    return $highest + 1
}

function Get-RepositoryName {
    [CmdletBinding()]
    [OutputType([string])]
    param()
    $url = @(Invoke-Git -Arguments @('remote', 'get-url', 'origin'))[0]
    if ($url -notmatch 'github\.com[:/](?<name>[^/]+/[^/]+?)(\.git)?$') {
        throw "Cannot read owner/name from the origin URL: $url"
    }
    return $Matches['name']
}

function Write-Utf8NoBom {
    [CmdletBinding()]
    [OutputType([void])]
    param([string] $Path, [string] $Content)
    [System.IO.File]::WriteAllText($Path, $Content, (New-Object System.Text.UTF8Encoding($false)))
}

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $repoRoot

$shell = (Get-Process -Id $PID).Path
$tagPattern = '^v\d{4}\.\d+\.\d+\.\d+(-[A-Za-z0-9][A-Za-z0-9.-]*)?$'
$prereleasePattern = '^v\d{4}\.\d+\.\d+\.\d+-.+$'
$prereleaseSuffix = '[A-Za-z0-9][A-Za-z0-9.-]*'
$changelogPath = Join-Path $repoRoot 'CHANGELOG.md'
$releaseDir = Join-Path $repoRoot 'release'
$scriptDir = Join-Path $repoRoot '.github\scripts'

if (-not $WorkflowsRoot) {
    $WorkflowsRoot = Join-Path (Split-Path -Parent $repoRoot) 'workflows'
}
$resolveTagScript = Join-Path $WorkflowsRoot 'resolve-tag\Resolve-ReleaseTag.ps1'
$sequenceScript = Join-Path $WorkflowsRoot 'version-sequence\Assert-VersionSequence.ps1'
$publishScript = Join-Path $WorkflowsRoot 'publish-release\Publish-Release.ps1'
foreach ($required in @($resolveTagScript, $sequenceScript, $publishScript)) {
    if (-not (Test-Path -LiteralPath $required)) {
        throw "Missing $required. Clone RealWhyKnot/workflows next to this repository or pass -WorkflowsRoot."
    }
}

if ($PSVersionTable.PSVersion.Major -lt 7) {
    throw 'Run this script with PowerShell 7 (pwsh).'
}
if ($Prerelease -and $Tag -and $Tag -notmatch $prereleasePattern) {
    throw "-Prerelease needs a tag with a suffix, got '$Tag'."
}

Write-Section -Text 'preflight'
$repo = Get-RepositoryName
$problems = New-Object System.Collections.Generic.List[string]

$branch = @(Invoke-Git -Arguments @('rev-parse', '--abbrev-ref', 'HEAD'))[0]
if ($branch -ne 'main') { $null = $problems.Add("on branch '$branch', releases are cut from main") }

$dirty = @(Invoke-Git -Arguments @('status', '--porcelain'))
if ($dirty.Count -gt 0) {
    $null = $problems.Add("working tree is not clean: $($dirty -join '; ')")
}

$null = Invoke-Git -Arguments @('fetch', 'origin', '--tags')
$behind = [int] @(Invoke-Git -Arguments @('rev-list', '--count', 'HEAD..origin/main'))[0]
if ($behind -gt 0) { $null = $problems.Add("HEAD is $behind commit(s) behind origin/main") }
$ahead = [int] @(Invoke-Git -Arguments @('rev-list', '--count', 'origin/main..HEAD'))[0]

if (-not $DryRun) {
    $global:LASTEXITCODE = 0
    & gh auth status *> $null
    if ($LASTEXITCODE -ne 0) { $null = $problems.Add('gh is not authenticated') }
    $global:LASTEXITCODE = 0
}

if ($problems.Count -gt 0) {
    foreach ($problem in $problems) { Write-Host "release: problem: $problem" }
    if (-not $DryRun) { throw 'Preflight failed.' }
    Write-Host 'release: dry run continues despite the problems above.'
}

Write-Section -Text 'resolve the release tag'
$head = @(Invoke-Git -Arguments @('rev-parse', 'HEAD'))[0]
if (-not $Tag) {
    $suffix = if ($Prerelease) { '-beta' } else { '' }
    $dateStamp = Get-DateStamp
    $Tag = "v$dateStamp.$(Get-NextRevision -DateStamp $dateStamp)$suffix"
}

$localTagSha = ''
$global:LASTEXITCODE = 0
$existingLocal = @(& { $ErrorActionPreference = 'Continue'; git rev-list -n 1 $Tag 2>$null })
if ($LASTEXITCODE -eq 0 -and $existingLocal.Count -gt 0) { $localTagSha = "$($existingLocal[0])".Trim() }
$global:LASTEXITCODE = 0
$remoteTagLines = @(Invoke-Git -Arguments @('ls-remote', '--tags', 'origin', "refs/tags/$Tag"))
$remoteTagExists = $remoteTagLines.Count -gt 0
$reuseTag = $false
if ($localTagSha -or $remoteTagExists) {
    if ($localTagSha -ne $head) {
        throw "Tag $Tag already exists and does not point at HEAD ($head)."
    }
    $reuseTag = $true
    Write-Host "release: tag $Tag already points at HEAD; it will be reused and its release replaced."
}

$resolved = Join-Path $repoRoot 'build\release-tag.txt'
$null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $resolved)
[IO.File]::WriteAllText($resolved, '')
Invoke-Script -Path $resolveTagScript -Arguments @{
    Tag               = $Tag
    TagPattern        = $tagPattern
    PrereleasePattern = $prereleasePattern
    RequireTagExists  = $false
    OutputPath        = $resolved
}
$resolvedValues = @{}
foreach ($line in [IO.File]::ReadAllLines($resolved)) {
    if ($line -match '^(?<key>[^=]+)=(?<value>.*)$') { $resolvedValues[$Matches['key']] = $Matches['value'] }
}
Remove-Item -LiteralPath $resolved -Force
$isPrerelease = $resolvedValues['prerelease'] -eq 'true'
$version = $resolvedValues['version']

Write-Section -Text 'validate version sequence'
Invoke-Script -Path $sequenceScript -Arguments @{
    Tag              = $Tag
    PrereleaseSuffix = $prereleaseSuffix
    RepoRoot         = $repoRoot
}

$originalChangelog = [System.IO.File]::ReadAllBytes($changelogPath)
$keepChangelog = $false
try {
    Write-Section -Text 'append and promote the changelog'
    $changelogText = [System.IO.File]::ReadAllText($changelogPath)
    if ($changelogText -match "(?m)^## $([regex]::Escape($Tag))\b") {
        Write-Host "release: CHANGELOG.md already has a $Tag section; leaving it as is."
    } else {
        $lastStable = ''
        $global:LASTEXITCODE = 0
        $described = @(& {
                $ErrorActionPreference = 'Continue'
                git describe --tags --abbrev=0 --match 'v*' --exclude '*-*' HEAD 2>$null
            })
        if ($LASTEXITCODE -eq 0 -and $described.Count -gt 0) { $lastStable = "$($described[0])".Trim() }
        $global:LASTEXITCODE = 0
        $range = if ($lastStable) { "$lastStable..HEAD" } else { 'HEAD' }
        Write-Host "release: appending entries from $range"
        $changeArguments = @{ Mode = 'Append'; Range = $range }
        Invoke-Script -Path (Join-Path $scriptDir 'Update-Changelog.ps1') -Arguments $changeArguments
        $changeArguments = @{ Mode = 'Promote'; Version = $Tag }
        Invoke-Script -Path (Join-Path $scriptDir 'Update-Changelog.ps1') -Arguments $changeArguments
    }
    $changelogDiff = @(Invoke-Git -Arguments @('--no-pager', 'diff', '--', 'CHANGELOG.md'))

    Write-Section -Text "build release assets for $version"
    $buildArguments = @('-Version', $version, '-Release', '-SkipChecks')
    Invoke-ChildScript -Path (Join-Path $repoRoot 'build.ps1') -Arguments $buildArguments

    $zip = @(Get-ChildItem -LiteralPath $releaseDir -File -Filter '*.zip') | Select-Object -First 1
    if (-not $zip) { throw 'Expected a zip release asset under release/.' }
    $setup = Get-Item -LiteralPath (Join-Path $releaseDir "MultiWindowShare-Setup-$version.exe")

    if ($SkipInstallerTest) {
        Write-Section -Text 'installer test SKIPPED (-SkipInstallerTest); the setup ships untested'
    } elseif ([string]::IsNullOrWhiteSpace($InstallerTest)) {
        Write-Section -Text 'installer test skipped (pass -InstallerTest <path> to verify the setup)'
    } else {
        if (-not (Test-Path -LiteralPath $InstallerTest)) {
            throw "Installer test script not found: $InstallerTest"
        }
        Write-Section -Text 'test the installer'
        $installArguments = @('-Setup', $setup.FullName, '-Version', $version)
        Invoke-ChildScript -Path $InstallerTest -Arguments $installArguments
    }

    Write-Section -Text 'write the integrity manifest'
    $integrityName = "MultiWindowShare-$Tag.integrity.tsv"
    $integrityPath = Join-Path $releaseDir $integrityName
    $integrityLines = @(
        "name`tsha256`tbytes"
        foreach ($asset in @($setup, $zip)) {
            $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $asset.FullName).Hash.ToLowerInvariant()
            "$($asset.Name)`t$hash`t$($asset.Length)"
        }
    )
    Write-Utf8NoBom -Path $integrityPath -Content (($integrityLines -join "`r`n") + "`r`n")

    Write-Section -Text 'write the release notes'
    $notesPath = Join-Path $releaseDir 'notes.md'
    $notesArguments = @{
        Tag           = $Tag
        Repo          = $repo
        SetupName     = $setup.Name
        ZipName       = $zip.Name
        IntegrityName = $integrityName
        Ref           = 'HEAD^'
    }
    $notes = & (Join-Path $scriptDir 'Generate-ReleaseNotes.ps1') @notesArguments
    Assert-Native -What 'Generate-ReleaseNotes.ps1'
    [IO.File]::WriteAllText($notesPath, ($notes -join [Environment]::NewLine) + [Environment]::NewLine)
    if (-not (Test-Path -LiteralPath $notesPath) -or (Get-Item -LiteralPath $notesPath).Length -eq 0) {
        throw 'Release notes were not generated.'
    }

    $assetPaths = @($setup.FullName, $zip.FullName, $integrityPath)
    $publishArguments = @{
        Tag            = $Tag
        NotesFile      = $notesPath
        Assets         = $assetPaths
        Repository     = $repo
        Prerelease     = $isPrerelease
        DraftFirst     = $true
        DeleteExisting = $true
    }

    if ($DryRun) {
        Write-Section -Text 'dry run: nothing is committed, tagged, pushed or published'
        Write-Host "tag:        $Tag"
        Write-Host "version:    $version"
        Write-Host "prerelease: $isPrerelease"
        Write-Host "repository: $repo"
        Write-Host "commit:     $head ($ahead commit(s) ahead of origin/main)"
        Write-Host 'assets:'
        foreach ($asset in $assetPaths) {
            $item = Get-Item -LiteralPath $asset
            $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $asset).Hash.ToLowerInvariant()
            Write-Host ('  {0}  {1} bytes  sha256 {2}' -f $item.FullName, $item.Length, $hash)
        }
        Write-Host ''
        Write-Host 'changelog diff that would be committed:'
        if ($isPrerelease) {
            Write-Host '(prerelease: CHANGELOG.md is not committed; the diff below only feeds the notes)'
        }
        foreach ($line in $changelogDiff) { Write-Host $line }
        Write-Host ''
        Write-Host "release notes ($notesPath):"
        Write-Host '----'
        foreach ($line in [IO.File]::ReadAllLines($notesPath)) { Write-Host $line }
        Write-Host '----'
        Write-Host 'commands that would run:'
        if (-not $reuseTag) {
            Write-Host "  git tag -a $Tag -m `"MultiWindowShare $Tag`""
            Write-Host "  git push origin refs/tags/$Tag"
        }
        Write-Host (
            '  gh calls (printed by publish-release in dry mode, none are run; its closing ' +
            'Published line is not a real publish):'
        )
        Invoke-Script -Path $publishScript -Arguments ($publishArguments + @{ DryRun = $true })
        if (-not $isPrerelease) {
            Write-Host '  git add -- CHANGELOG.md'
            Write-Host (
                "  git commit -m `"docs(changelog): promote Unreleased to $Tag [skip " +
                "changelog]`" -m `"Promoted after publishing $Tag.`""
            )
            Write-Host '  git push origin main'
        }
        Write-Host ''
        Write-Host "release: dry run finished. Assets and notes are under $releaseDir."
    } else {
        if (-not $reuseTag) {
            Write-Section -Text "tag and push $Tag"
            $null = Invoke-Git -Arguments @('tag', '-a', $Tag, '-m', "MultiWindowShare $Tag")
            $null = Invoke-Git -Arguments @('push', 'origin', "refs/tags/$Tag")
        }

        Write-Section -Text "publish $Tag"
        Invoke-Script -Path $publishScript -Arguments $publishArguments
        $keepChangelog = -not $isPrerelease
    }
} finally {
    if (-not $keepChangelog) {
        [System.IO.File]::WriteAllBytes($changelogPath, $originalChangelog)
    }
}

if (-not $DryRun -and -not $isPrerelease) {
    Write-Section -Text 'commit the promoted changelog'
    try {
        $pending = @(Invoke-Git -Arguments @('status', '--porcelain', '--', 'CHANGELOG.md'))
        if ($pending.Count -eq 0) {
            Write-Host 'release: CHANGELOG.md is unchanged; nothing to commit.'
        } else {
            $null = Invoke-Git -Arguments @('add', '--', 'CHANGELOG.md')
            $commitArguments = @('commit', '-m', "docs(changelog): promote Unreleased to $Tag [skip changelog]",
                '-m', "Promoted after publishing $Tag.")
            $null = Invoke-Git -Arguments $commitArguments
            $null = Invoke-Git -Arguments @('push', 'origin', 'main')
        }
    } catch [System.Management.Automation.RuntimeException] {
        Write-Warning (
            'The release is published, but the changelog commit or push failed: ' +
            "$($_.Exception.Message). CHANGELOG.md holds the promoted section; commit and " +
            'push it by hand.'
        )
    }
}

if (-not $DryRun) {
    Write-Host ''
    Write-Host "release: $Tag published to https://github.com/$repo/releases/tag/$Tag"
}
exit 0
