[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string] $Setup,
    [Parameter(Mandatory=$true)][string] $Version
)

$ErrorActionPreference = 'Stop'
$script:failures = @()

function Assert([bool] $Condition, [string] $Message) {
    if ($Condition) {
        Write-Host "ok   $Message"
    }
    else {
        $script:failures += $Message
        Write-Host "FAIL $Message"
    }
}

function Invoke-Exe([string] $Path, [string] $Arguments, [int] $TimeoutSeconds = 120) {
    $process = Start-Process -FilePath $Path -ArgumentList $Arguments -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
        Stop-Process -Id $process.Id -Force
        return 'timeout'
    }
    return $process.ExitCode
}

function Assert-Installed([string] $Dir) {
    foreach ($file in @('MultiWindowShare.exe', 'LICENSE', 'Uninstall.exe')) {
        Assert (Test-Path -LiteralPath (Join-Path $Dir $file)) "installed $file in $Dir"
    }

    $arp = Get-ItemProperty -Path $arpPath
    Assert ($arp.DisplayName -eq 'MultiWindowShare') "DisplayName (got $($arp.DisplayName))"
    Assert ($arp.DisplayVersion -eq $Version) "DisplayVersion $Version (got $($arp.DisplayVersion))"
    Assert ($arp.Publisher -eq 'RealWhyKnot') "Publisher (got $($arp.Publisher))"
    Assert ($arp.InstallLocation -eq $Dir) "InstallLocation $Dir (got $($arp.InstallLocation))"
    Assert ($arp.DisplayIcon -eq (Join-Path $Dir 'MultiWindowShare.exe')) "DisplayIcon (got $($arp.DisplayIcon))"
    Assert ($arp.UninstallString -eq ('"' + (Join-Path $Dir 'Uninstall.exe') + '"')) "UninstallString (got $($arp.UninstallString))"
    Assert ($arp.QuietUninstallString -eq ('"' + (Join-Path $Dir 'Uninstall.exe') + '" /S')) "QuietUninstallString (got $($arp.QuietUninstallString))"
    Assert ($arp.NoModify -eq 1 -and $arp.NoRepair -eq 1) 'NoModify and NoRepair'
    Assert ($arp.EstimatedSize -gt 0) "EstimatedSize (got $($arp.EstimatedSize))"

    $target = ''
    if (Test-Path -LiteralPath $shortcut) { $target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath }
    Assert ($target -eq (Join-Path $Dir 'MultiWindowShare.exe')) "start menu shortcut targets $Dir (got '$target')"
}

$setupPath = (Resolve-Path -LiteralPath $Setup).Path
$arpPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MultiWindowShare'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\MultiWindowShare.lnk'
$dataDir = Join-Path $env:LOCALAPPDATA 'MultiWindowShare'
$root = Join-Path $env:TEMP 'MultiWindowShare Setup Smoke'
$first = Join-Path $root 'first'
$second = Join-Path $root 'second'
$standIn = Join-Path $root 'stand-in\MultiWindowShare.exe'

if (Test-Path -Path $arpPath) { throw 'refusing to run: MultiWindowShare is installed on this machine and the test would remove it' }
if (Test-Path -LiteralPath $shortcut) { throw "refusing to run: $shortcut exists and the test would remove it" }
if (@(Get-Process -Name 'MultiWindowShare' -ErrorAction SilentlyContinue).Count -gt 0) { throw 'refusing to run: MultiWindowShare is running, and the setup refuses to install over a running copy' }
if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }

$createdDataDir = -not (Test-Path -LiteralPath $dataDir)
$seed = Join-Path $dataDir 'setup-smoke.txt'
New-Item -ItemType File -Force -Path $seed | Out-Null
$holder = $null

try {
    Assert ((Get-Item -LiteralPath $setupPath).VersionInfo.ProductVersion -eq $Version) "setup ProductVersion $Version (got $((Get-Item -LiteralPath $setupPath).VersionInfo.ProductVersion))"

    $code = Invoke-Exe $setupPath "/S /D=$first"
    Assert ("$code" -eq '0') "fresh install exit code 0 (got $code)"
    Assert-Installed $first

    $code = Invoke-Exe (Join-Path $first 'MultiWindowShare.exe') '--devices' 60
    Assert ("$code" -eq '0') "installed MultiWindowShare.exe runs (--devices exit $code)"

    $code = Invoke-Exe $setupPath "/S /D=$second"
    Assert ("$code" -eq '0') "install into a new folder exit code 0 (got $code)"
    Assert (-not (Test-Path -LiteralPath $first)) 'moving the install removed the old folder'
    Assert-Installed $second

    $code = Invoke-Exe $setupPath "/S /D=$second"
    Assert ("$code" -eq '0') "reinstall over the same folder exit code 0 (got $code)"
    Assert-Installed $second

    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $standIn) | Out-Null
    Copy-Item -LiteralPath (Join-Path $env:SystemRoot 'System32\ping.exe') -Destination $standIn -Force
    $holder = Start-Process -FilePath $standIn -ArgumentList '-n 120 127.0.0.1' -WindowStyle Hidden -PassThru
    $code = Invoke-Exe $setupPath "/S /D=$second"
    Assert ("$code" -eq '5') "setup refuses while MultiWindowShare.exe runs (exit $code)"
    $code = Invoke-Exe (Join-Path $second 'Uninstall.exe') "/S _?=$second"
    Assert ("$code" -eq '5') "uninstaller refuses while MultiWindowShare.exe runs (exit $code)"
    Assert (Test-Path -LiteralPath (Join-Path $second 'MultiWindowShare.exe')) 'refused uninstall left the install alone'
    Stop-Process -Id $holder.Id -Force
    $holder.WaitForExit()
    $holder = $null

    $code = Invoke-Exe (Join-Path $second 'Uninstall.exe') "/S _?=$second"
    Assert ("$code" -eq '0') "uninstaller exit code 0 (got $code)"
    Assert (-not (Test-Path -Path $arpPath)) 'uninstall entry removed'
    Assert (-not (Test-Path -LiteralPath $shortcut)) 'start menu shortcut removed'
    $left = @()
    if (Test-Path -LiteralPath $second) {
        $left = @(Get-ChildItem -LiteralPath $second -Recurse -Force | Where-Object { $_.Name -ne 'Uninstall.exe' })
    }
    Assert ($left.Count -eq 0) "install folder emptied (left: $(($left | ForEach-Object Name) -join ', '))"
    Assert (Test-Path -LiteralPath $seed) 'silent uninstall kept the settings folder'
}
finally {
    if ($holder -and -not $holder.HasExited) { Stop-Process -Id $holder.Id -Force; $holder.WaitForExit() }
    if (Test-Path -Path $arpPath) {
        $location = (Get-ItemProperty -Path $arpPath).InstallLocation
        if ($location -and $location.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) {
            $uninstaller = Join-Path $location 'Uninstall.exe'
            if (Test-Path -LiteralPath $uninstaller) { $null = Invoke-Exe $uninstaller "/S _?=$location" }
            if (Test-Path -Path $arpPath) { Remove-Item -Path $arpPath -Recurse -Force }
            if (Test-Path -LiteralPath $shortcut) { Remove-Item -LiteralPath $shortcut -Force }
        }
    }
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
    if (Test-Path -LiteralPath $seed) { Remove-Item -LiteralPath $seed -Force }
    if ($createdDataDir -and (Test-Path -LiteralPath $dataDir) -and @(Get-ChildItem -LiteralPath $dataDir -Force).Count -eq 0) {
        Remove-Item -LiteralPath $dataDir -Force
    }
}

if ($script:failures.Count -gt 0) {
    throw "installer test failed: $($script:failures -join '; ')"
}
Write-Host 'installer test passed'
