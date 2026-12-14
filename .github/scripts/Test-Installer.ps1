#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string] $Setup,
    [Parameter(Mandatory = $true)][string] $Version
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Assert {
    [CmdletBinding()]
    [OutputType([void])]
    param([bool] $Condition, [string] $Message)
    if ($Condition) {
        Write-Host "ok   $Message"
    } else {
        $script:failures.Add($Message)
        Write-Host "FAIL $Message"
    }
}

function Invoke-Exe {
    [CmdletBinding()]
    [OutputType([int], [string])]
    param([string] $Path, [string] $Arguments, [int] $TimeoutSeconds = 120)
    $process = Start-Process -FilePath $Path -ArgumentList $Arguments -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
        Stop-Process -Id $process.Id -Force
        return 'timeout'
    }
    return $process.ExitCode
}

function Assert-Installed {
    [CmdletBinding()]
    [OutputType([void])]
    param([string] $Dir)
    foreach ($file in @('MultiWindowShare.exe', 'LICENSE', 'Uninstall.exe')) {
        Assert -Condition (Test-Path -LiteralPath (Join-Path $Dir $file)) -Message "installed $file in $Dir"
    }

    $arp = Get-ItemProperty -LiteralPath $arpPath
    Assert -Condition ($arp.DisplayName -eq 'MultiWindowShare') -Message "DisplayName (got $($arp.DisplayName))"
    Assert -Condition ($arp.DisplayVersion -eq $Version) -Message "DisplayVersion $Version (got $($arp.DisplayVersion))"
    Assert -Condition ($arp.Publisher -eq 'RealWhyKnot') -Message "Publisher (got $($arp.Publisher))"
    Assert -Condition ($arp.InstallLocation -eq $Dir) -Message "InstallLocation $Dir (got $($arp.InstallLocation))"
    $exe = Join-Path $Dir 'MultiWindowShare.exe'
    $uninstaller = '"' + (Join-Path $Dir 'Uninstall.exe') + '"'
    $quiet = $arp.QuietUninstallString
    Assert -Condition ($arp.DisplayIcon -eq $exe) -Message "DisplayIcon (got $($arp.DisplayIcon))"
    Assert -Condition ($arp.UninstallString -eq $uninstaller) -Message "UninstallString (got $($arp.UninstallString))"
    Assert -Condition ($quiet -eq "$uninstaller /S") -Message "QuietUninstallString (got $quiet)"
    Assert -Condition ($arp.NoModify -eq 1 -and $arp.NoRepair -eq 1) -Message 'NoModify and NoRepair'
    Assert -Condition ($arp.EstimatedSize -gt 0) -Message "EstimatedSize (got $($arp.EstimatedSize))"

    $target = ''
    if (Test-Path -LiteralPath $shortcut) {
        $target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
    }
    Assert -Condition ($target -eq $exe) -Message "start menu shortcut targets $Dir (got '$target')"
}

$script:failures = [System.Collections.Generic.List[string]]::new()

$setupPath = (Resolve-Path -LiteralPath $Setup).Path
$arpPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MultiWindowShare'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\MultiWindowShare.lnk'
$dataDir = Join-Path $env:LOCALAPPDATA 'MultiWindowShare'
$root = Join-Path $env:TEMP 'MultiWindowShare Setup Smoke'
$first = Join-Path $root 'first'
$second = Join-Path $root 'second'
$standIn = Join-Path $root 'stand-in\MultiWindowShare.exe'

if (Test-Path -LiteralPath $arpPath) {
    throw 'refusing to run: MultiWindowShare is installed on this machine and the test would remove it'
}
if (Test-Path -LiteralPath $shortcut) { throw "refusing to run: $shortcut exists and the test would remove it" }
if (@(Get-Process -Name 'MultiWindowShare' -ErrorAction SilentlyContinue).Count -gt 0) {
    throw 'refusing to run: MultiWindowShare is running, and the setup refuses to install over a running copy'
}
if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }

$createdDataDir = -not (Test-Path -LiteralPath $dataDir)
$seed = Join-Path $dataDir 'setup-smoke.txt'
$null = New-Item -ItemType File -Force -Path $seed
$holder = $null

try {
    $setupVersion = (Get-Item -LiteralPath $setupPath).VersionInfo.ProductVersion
    Assert -Condition ($setupVersion -eq $Version) -Message "setup ProductVersion $Version (got $setupVersion)"

    $code = Invoke-Exe -Path $setupPath -Arguments "/S /D=$first"
    Assert -Condition ("$code" -eq '0') -Message "fresh install exit code 0 (got $code)"
    Assert-Installed -Dir $first

    $code = Invoke-Exe -Path (Join-Path $first 'MultiWindowShare.exe') -Arguments '--devices' -TimeoutSeconds 60
    Assert -Condition ("$code" -eq '0') -Message "installed MultiWindowShare.exe runs (--devices exit $code)"

    $code = Invoke-Exe -Path $setupPath -Arguments "/S /D=$second"
    Assert -Condition ("$code" -eq '0') -Message "install into a new folder exit code 0 (got $code)"
    Assert -Condition (-not (Test-Path -LiteralPath $first)) -Message 'moving the install removed the old folder'
    Assert-Installed -Dir $second

    $code = Invoke-Exe -Path $setupPath -Arguments "/S /D=$second"
    Assert -Condition ("$code" -eq '0') -Message "reinstall over the same folder exit code 0 (got $code)"
    Assert-Installed -Dir $second

    $null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $standIn)
    Copy-Item -LiteralPath (Join-Path $env:SystemRoot 'System32\ping.exe') -Destination $standIn -Force
    $holder = Start-Process -FilePath $standIn -ArgumentList '-n 120 127.0.0.1' -WindowStyle Hidden -PassThru
    $code = Invoke-Exe -Path $setupPath -Arguments "/S /D=$second"
    Assert -Condition ("$code" -eq '5') -Message "setup refuses while MultiWindowShare.exe runs (exit $code)"
    $code = Invoke-Exe -Path (Join-Path $second 'Uninstall.exe') -Arguments "/S _?=$second"
    Assert -Condition ("$code" -eq '5') -Message "uninstaller refuses while MultiWindowShare.exe runs (exit $code)"
    $check = @{
        Condition = (Test-Path -LiteralPath (Join-Path $second 'MultiWindowShare.exe'))
        Message   = 'refused uninstall left the install alone'
    }
    Assert @check
    Stop-Process -Id $holder.Id -Force
    $holder.WaitForExit()
    $holder = $null

    $code = Invoke-Exe -Path (Join-Path $second 'Uninstall.exe') -Arguments "/S _?=$second"
    Assert -Condition ("$code" -eq '0') -Message "uninstaller exit code 0 (got $code)"
    Assert -Condition (-not (Test-Path -LiteralPath $arpPath)) -Message 'uninstall entry removed'
    Assert -Condition (-not (Test-Path -LiteralPath $shortcut)) -Message 'start menu shortcut removed'
    $left = @()
    if (Test-Path -LiteralPath $second) {
        $left = @(Get-ChildItem -LiteralPath $second -Recurse -Force | Where-Object { $_.Name -ne 'Uninstall.exe' })
    }
    $check = @{
        Condition = ($left.Count -eq 0)
        Message   = "install folder emptied (left: $(@(foreach ($entry in $left) { $entry.Name }) -join ', '))"
    }
    Assert @check
    Assert -Condition (Test-Path -LiteralPath $seed) -Message 'silent uninstall kept the settings folder'
} finally {
    if ($holder -and -not $holder.HasExited) { Stop-Process -Id $holder.Id -Force; $holder.WaitForExit() }
    if (Test-Path -LiteralPath $arpPath) {
        $location = (Get-ItemProperty -LiteralPath $arpPath).InstallLocation
        if ($location -and $location.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) {
            $uninstaller = Join-Path $location 'Uninstall.exe'
            if (Test-Path -LiteralPath $uninstaller) {
                $null = Invoke-Exe -Path $uninstaller -Arguments "/S _?=$location"
            }
            if (Test-Path -LiteralPath $arpPath) { Remove-Item -LiteralPath $arpPath -Recurse -Force }
            if (Test-Path -LiteralPath $shortcut) { Remove-Item -LiteralPath $shortcut -Force }
        }
    }
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
    if (Test-Path -LiteralPath $seed) { Remove-Item -LiteralPath $seed -Force }
    if ($createdDataDir -and (Test-Path -LiteralPath $dataDir) -and
        @(Get-ChildItem -LiteralPath $dataDir -Force).Count -eq 0) {
        Remove-Item -LiteralPath $dataDir -Force
    }
}

if ($script:failures.Count -gt 0) {
    throw "installer test failed: $($script:failures -join '; ')"
}
Write-Host 'installer test passed'
exit 0
