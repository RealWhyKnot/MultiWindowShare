#!/usr/bin/env pwsh
#Requires -Version 7.6
[CmdletBinding()]
param(
    [switch] $All
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Stop-Blocked {
    [CmdletBinding()]
    [OutputType([void])]
    param([string] $Step, [string] $Reason)
    Write-Host ''
    Write-Host "pre-commit BLOCKED at step '$Step': $Reason"
    throw [InvalidOperationException]::new($Reason)
}

function Invoke-Step {
    [CmdletBinding()]
    [OutputType([void])]
    param(
        [Parameter(Mandatory = $true)][string] $Name,
        [Parameter(Mandatory = $true)][scriptblock] $Command
    )

    Write-Host "pre-commit: $Name"
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $global:LASTEXITCODE = 0
    try {
        & $Command
    } catch [System.Management.Automation.RuntimeException] {
        Stop-Blocked -Step $Name -Reason $_.Exception.Message
    }
    if ($LASTEXITCODE -ne 0) {
        Stop-Blocked -Step $Name -Reason "exit code $LASTEXITCODE"
    }
    Write-Host ('pre-commit: {0} ok ({1:N1}s)' -f $Name, $clock.Elapsed.TotalSeconds)
}

function Get-GitLine {
    [CmdletBinding()]
    [OutputType([string[]])]
    param([string[]] $Arguments)
    $lines = @(& git @Arguments)
    if ($LASTEXITCODE -ne 0) { throw "git $($Arguments -join ' ') failed with exit code $LASTEXITCODE" }
    return [string[]]@($lines | Where-Object { $_ })
}

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $repoRoot

$shell = (Get-Process -Id $PID).Path
$total = [System.Diagnostics.Stopwatch]::StartNew()

$staged = @(Get-GitLine -Arguments @('diff', '--cached', '--name-only', '--diff-filter=ACMRTD'))
$unstaged = @(Get-GitLine -Arguments @('diff', '--name-only'))
if ($unstaged.Count -gt 0) {
    Write-Host ('pre-commit: warning: tracked files have unstaged changes. ' +
        'The checks run against the working tree, not the index:')
    foreach ($file in $unstaged) { Write-Host "  $file" }
}

$docsOnly = $false
if (-not $All -and $staged.Count -gt 0) {
    $code = @($staged | Where-Object {
            $_ -notmatch '\.md$' -and $_ -notin @('LICENSE', '.gitignore', '.gitattributes')
        })
    $docsOnly = $code.Count -eq 0
}

if ($docsOnly) {
    Write-Host 'pre-commit: only docs and repo metadata are staged; skipping the build checks.'
    Write-Host ('pre-commit: passed in {0:N1}s' -f $total.Elapsed.TotalSeconds)
    exit 0
}

try {
    Invoke-Step -Name 'lint (script checks, format, warnings as errors)' -Command {
        $lintDir = if ($env:LINT_DIR) { $env:LINT_DIR } else { 'D:/Github/_tests/_lint' }
        $lint = Join-Path $lintDir 'repos/MultiWindowShare/lint.ps1'
        & $shell -NoProfile -ExecutionPolicy Bypass -File $lint -Check -ChangedOnly -RepoRoot $repoRoot
    }

    Invoke-Step -Name 'build and tests' -Command {
        & $shell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $repoRoot 'build.ps1')
    }

    Invoke-Step -Name 'release build' -Command {
        $previousVersion = $env:MWS_VERSION
        try {
            $env:MWS_VERSION = [IO.File]::ReadAllText((Join-Path $repoRoot 'version.txt')).Trim()
            cargo build --release --locked
            if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit $LASTEXITCODE" }
        } finally {
            $env:MWS_VERSION = $previousVersion
        }
        $exe = Join-Path $repoRoot 'target/x86_64-pc-windows-msvc/release/MultiWindowShare.exe'
        if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
            throw 'The release build did not produce MultiWindowShare.exe.'
        }
    }

} catch [InvalidOperationException] {
    exit 1
}

Write-Host ('pre-commit: passed in {0:N1}s' -f $total.Elapsed.TotalSeconds)
exit 0
