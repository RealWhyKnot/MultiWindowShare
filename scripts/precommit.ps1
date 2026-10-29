[CmdletBinding()]
param(
    [switch] $All
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $repoRoot

$shell = (Get-Process -Id $PID).Path
$total = [System.Diagnostics.Stopwatch]::StartNew()

function Stop-Blocked {
    param([string] $Step, [string] $Reason)
    Write-Host ''
    Write-Host "pre-commit BLOCKED at step '$Step': $Reason"
    exit 1
}

function Invoke-Step {
    param(
        [Parameter(Mandatory=$true)][string] $Name,
        [Parameter(Mandatory=$true)][scriptblock] $Command
    )

    Write-Host "pre-commit: $Name"
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $global:LASTEXITCODE = 0
    try {
        & $Command
    }
    catch {
        Stop-Blocked -Step $Name -Reason $_.Exception.Message
    }
    if ($LASTEXITCODE -ne 0) {
        Stop-Blocked -Step $Name -Reason "exit code $LASTEXITCODE"
    }
    Write-Host ("pre-commit: {0} ok ({1:N1}s)" -f $Name, $clock.Elapsed.TotalSeconds)
}

function Get-GitLines {
    param([string[]] $Arguments)
    $lines = @(& git @Arguments)
    if ($LASTEXITCODE -ne 0) { throw "git $($Arguments -join ' ') failed with exit code $LASTEXITCODE" }
    return @($lines | Where-Object { $_ })
}

$staged = @(Get-GitLines -Arguments @('diff', '--cached', '--name-only', '--diff-filter=ACMRTD'))
$unstaged = @(Get-GitLines -Arguments @('diff', '--name-only'))
if ($unstaged.Count -gt 0) {
    Write-Host 'pre-commit: warning: tracked files have unstaged changes. The checks run against the working tree, not the index:'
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
    Write-Host ("pre-commit: passed in {0:N1}s" -f $total.Elapsed.TotalSeconds)
    exit 0
}

Invoke-Step -Name 'lint (script checks, format, warnings as errors)' -Command {
    & $shell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $repoRoot '.github/lint/lint.ps1') -Check -ChangedOnly
}

Invoke-Step -Name 'restore, build and tests' -Command {
    & $shell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $repoRoot 'build.ps1')
}

$smokeDir = Join-Path $repoRoot 'build\precommit-publish'
Invoke-Step -Name 'publish smoke' -Command {
    if (Test-Path -LiteralPath $smokeDir) {
        Remove-Item -LiteralPath $smokeDir -Recurse -Force
    }
    try {
        dotnet publish src/MultiWindowShare/MultiWindowShare.csproj `
            --configuration Release `
            --runtime win-x64 `
            --self-contained true `
            --output $smokeDir `
            -p:PublishSingleFile=true `
            -p:EnableCompressionInSingleFile=true `
            -p:IncludeNativeLibrariesForSelfExtract=true `
            -p:PublishReadyToRun=false `
            -p:DebugType=None `
            -p:DebugSymbols=false
        if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed with exit $LASTEXITCODE" }
        $files = @(Get-ChildItem -LiteralPath $smokeDir -File)
        if ($files.Count -ne 1 -or $files[0].Name -ne 'MultiWindowShare.exe') {
            throw 'Publish output must contain exactly MultiWindowShare.exe.'
        }
    }
    finally {
        if (Test-Path -LiteralPath $smokeDir) {
            Remove-Item -LiteralPath $smokeDir -Recurse -Force
        }
    }
}

Write-Host ("pre-commit: passed in {0:N1}s" -f $total.Elapsed.TotalSeconds)
exit 0
