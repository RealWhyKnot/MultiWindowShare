<#
.SYNOPSIS
  Builds the GitHub release body for a tag from the promoted CHANGELOG section.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)]
    [string] $Tag,

    [Parameter(Mandatory=$true)]
    [string] $Repo,

    [Parameter(Mandatory=$true)]
    [string] $SetupName,

    [Parameter(Mandatory=$true)]
    [string] $ZipName,

    [Parameter(Mandatory=$true)]
    [string] $IntegrityName,

    [string] $RepoRoot,

    [string] $Ref
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if (-not $RepoRoot) {
    $RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
}

$version = $Tag -replace '^v', ''
$changes = & (Join-Path $PSScriptRoot 'Update-Changelog.ps1') -Mode Notes -ForVersion -Version $Tag -RepoRoot $RepoRoot
$changeText = ($changes -join "`n").Trim()
if ([string]::IsNullOrWhiteSpace($changeText)) {
    $changeText = 'No changelog entries recorded for this tag.'
}

# A first release has no prior tag, so this probe is expected to fail. Keep the failure soft and
# clear the exit code, or the workflow step inherits it and fails after the notes are written.
function Get-PriorTag {
    param([string] $Ref, [string] $RepoRoot)

    $ErrorActionPreference = 'Continue'
    Push-Location $RepoRoot
    try {
        $described = & git describe --tags --abbrev=0 $Ref 2>$null
        $found = $LASTEXITCODE -eq 0
        $global:LASTEXITCODE = 0
        if ($found -and -not [string]::IsNullOrWhiteSpace($described)) {
            return ([string]$described).Trim()
        }
        return ''
    }
    finally {
        Pop-Location
    }
}

if (-not $Ref) { $Ref = "$Tag^" }
$priorTag = Get-PriorTag -Ref $Ref -RepoRoot $RepoRoot

$lines = New-Object System.Collections.Generic.List[string]
$lines.Add("MultiWindowShare $version") | Out-Null
$lines.Add('') | Out-Null
$lines.Add('## Changes') | Out-Null
$lines.Add('') | Out-Null
$lines.Add($changeText) | Out-Null
$lines.Add('') | Out-Null
$lines.Add('## Install') | Out-Null
$lines.Add('') | Out-Null
$lines.Add("1. Download ``$SetupName`` below and run it. It installs for your Windows user only, with no admin prompt, into ``%LocalAppData%\Programs\MultiWindowShare`` and adds MultiWindowShare to the Start menu. Run it again to update. Uninstall from Windows Settings, Apps.") | Out-Null
$lines.Add('2. In Discord, turn on "Use an experimental method to capture audio from applications" under Voice & Video, Screen Share.') | Out-Null
$lines.Add('') | Out-Null
$lines.Add("To run it without installing, download ``$ZipName`` instead, unblock it (right-click the zip, Properties, Unblock), extract anywhere and run ``MultiWindowShare.exe``. Either way, settings live in ``%LocalAppData%\MultiWindowShare``.") | Out-Null
$lines.Add('') | Out-Null
$lines.Add('Windows 11, or Windows 10 2004 and later. The build is self-contained; no .NET runtime install is needed.') | Out-Null
$lines.Add('') | Out-Null
$lines.Add('## Verify the download') | Out-Null
$lines.Add('') | Out-Null
$lines.Add("``$IntegrityName`` lists the SHA256 and byte size of every asset. Check yours with:") | Out-Null
$lines.Add('') | Out-Null
$lines.Add('```powershell') | Out-Null
$lines.Add("Get-FileHash -Algorithm SHA256 .\$SetupName") | Out-Null
$lines.Add('```') | Out-Null
$lines.Add('') | Out-Null
$lines.Add('## Links') | Out-Null
$lines.Add('') | Out-Null
if ($priorTag) {
    $lines.Add("- [Full commit log since $priorTag](https://github.com/$Repo/compare/$priorTag...$Tag)") | Out-Null
}
$lines.Add("- [Changelog](https://github.com/$Repo/blob/main/CHANGELOG.md)") | Out-Null
$lines.Add("- [Report a bug](https://github.com/$Repo/issues/new/choose)") | Out-Null

$lines -join "`n"
