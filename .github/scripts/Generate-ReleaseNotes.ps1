#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string] $Tag,

    [Parameter(Mandatory = $true)]
    [string] $Repo,

    [Parameter(Mandatory = $true)]
    [string] $SetupName,

    [Parameter(Mandatory = $true)]
    [string] $ZipName,

    [Parameter(Mandatory = $true)]
    [string] $IntegrityName,

    [string] $RepoRoot,

    [string] $Ref
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Get-PriorTag {
    [CmdletBinding()]
    [OutputType([string])]
    param([string] $Ref, [string] $RepoRoot)

    $ErrorActionPreference = 'Continue'
    Push-Location -LiteralPath $RepoRoot
    try {
        $described = & git describe --tags --abbrev=0 $Ref 2>$null
        $found = $LASTEXITCODE -eq 0
        $global:LASTEXITCODE = 0
        if ($found -and -not [string]::IsNullOrWhiteSpace($described)) {
            return ([string]$described).Trim()
        }
        return ''
    } finally {
        Pop-Location
    }
}

if (-not $RepoRoot) {
    $RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
}

$version = $Tag -replace '^v', ''
$changes = & (Join-Path $PSScriptRoot 'Update-Changelog.ps1') -Mode Notes -ForVersion -Version $Tag -RepoRoot $RepoRoot
if ($LASTEXITCODE -ne 0) { throw "changelog script failed ($LASTEXITCODE)" }
$changeText = ($changes -join "`n").Trim()
if ([string]::IsNullOrWhiteSpace($changeText)) {
    $changeText = 'No changelog entries recorded for this tag.'
}





if (-not $Ref) { $Ref = "$Tag^" }
$priorTag = Get-PriorTag -Ref $Ref -RepoRoot $RepoRoot

$lines = New-Object System.Collections.Generic.List[string]
$null = $lines.Add("MultiWindowShare $version")
$null = $lines.Add('')
$null = $lines.Add('## Changes')
$null = $lines.Add('')
$null = $lines.Add($changeText)
$null = $lines.Add('')
$null = $lines.Add('## Install')
$null = $lines.Add('')
$null = $lines.Add(
    "1. Download ``$SetupName`` below and run it. It installs for your Windows user only, " +
    "with no admin prompt, into ``%LocalAppData%\Programs\MultiWindowShare`` and adds " +
    'MultiWindowShare to the Start menu. Run it again to update. Uninstall from Windows ' +
    'Settings, Apps.'
)
$null = $lines.Add(
    '2. Pick the windows you want, click Start Sharing, then share the window named ' +
    '"MultiWindowShare Output" with sound in Discord. App sound works out of the box without a ' +
    'virtual audio cable.'
)
$null = $lines.Add('')
$null = $lines.Add(
    "To run it without installing, download ``$ZipName`` instead, unblock it (right-click " +
    "the zip, Properties, Unblock), extract anywhere and run ``MultiWindowShare.exe``. " +
    "Either way, settings live in ``%LocalAppData%\MultiWindowShare``."
)
$null = $lines.Add('')
$null = $lines.Add('Windows 11, or Windows 10 2004 and later.')
$null = $lines.Add('')
$null = $lines.Add('## Verify the download')
$null = $lines.Add('')
$null = $lines.Add("``$IntegrityName`` lists the SHA256 and byte size of every asset. Check yours with:")
$null = $lines.Add('')
$null = $lines.Add('```powershell')
$null = $lines.Add("Get-FileHash -Algorithm SHA256 .\$SetupName")
$null = $lines.Add('```')
$null = $lines.Add('')
$null = $lines.Add('## Links')
$null = $lines.Add('')
if ($priorTag) {
    $null = $lines.Add("- [Full commit log since $priorTag](https://github.com/$Repo/compare/$priorTag...$Tag)")
}
$null = $lines.Add("- [Changelog](https://github.com/$Repo/blob/main/CHANGELOG.md)")
$null = $lines.Add("- [Report a bug](https://github.com/$Repo/issues/new)")

$lines -join "`n"
exit 0
