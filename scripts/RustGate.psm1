$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-GateCommand {
    [CmdletBinding()]
    [OutputType([void])]
    param([string] $Name, [scriptblock] $Command)
    Write-Host "lint: $Name"
    $global:LASTEXITCODE = 0
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "$Name failed with exit code $LASTEXITCODE" }
}

function Invoke-RustGate {
    [CmdletBinding()]
    [OutputType([void])]
    param(
        [ValidateSet('Debug', 'Release')][string] $Configuration = 'Debug',
        [switch] $SkipTests
    )
    $root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
    $lintDir = if ($env:LINT_DIR) { $env:LINT_DIR } else { 'D:/Github/_tests/_lint' }
    $shell = (Get-Process -Id $PID).Path
    Push-Location -LiteralPath $root
    try {
        Invoke-GateCommand -Name 'script syntax and tests' -Command {
            foreach ($name in @('Test-ScriptSyntax', 'Test-UpdateChangelog', 'Test-GenerateReleaseNotes')) {
                & $shell -NoProfile -File (Join-Path $root ".github/scripts/$name.ps1")
                if ($LASTEXITCODE -ne 0) { throw "$name failed with exit code $LASTEXITCODE" }
            }
        }
        Invoke-GateCommand -Name 'cargo fmt' -Command {
            cargo fmt --check
            if ($LASTEXITCODE -ne 0) { throw "cargo fmt failed with exit code $LASTEXITCODE" }
        }
        $cargoProfile = @()
        if ($Configuration -eq 'Release') { $cargoProfile = @('--release') }
        Invoke-GateCommand -Name 'warnings as errors' -Command {
            cargo clippy --workspace --all-targets --locked @cargoProfile -- -D warnings
            if ($LASTEXITCODE -ne 0) { throw "cargo clippy failed with exit code $LASTEXITCODE" }
        }
        if (-not $SkipTests) {
            Invoke-GateCommand -Name 'tests' -Command { cargo test --workspace --all-targets --locked @cargoProfile }
        }
        Invoke-GateCommand -Name 'rust-style.awk' -Command {
            $git = @(Get-Command -Name git -CommandType Application)[0].Source
            $folder = Split-Path -Parent $git
            while ($folder) {
                $bash = Join-Path $folder 'bin/bash.exe'
                if (Test-Path -LiteralPath $bash -PathType Leaf) { break }
                $folder = Split-Path -Parent $folder
            }
            if (-not $folder) { throw 'Git Bash was not found.' }
            $scan = 'git ls-files -z --others --cached --exclude-standard -- ''*.rs'''
            $lintUnix = $lintDir -replace '\\', '/'
            $awk = "$lintUnix/rust-style.awk"
            $shared = "$lintUnix/vendored-paths.txt"
            & $bash -c "set -euo pipefail; $scan | xargs -0 -r awk -v shared_list='$shared' -f '$awk'"
            if ($LASTEXITCODE -ne 0) { throw "rust-style.awk failed with exit code $LASTEXITCODE" }
        }
        Invoke-GateCommand -Name 'style_check.py' -Command {
            python -B "$lintDir/style_check.py"
            if ($LASTEXITCODE -ne 0) { throw "style_check.py failed with exit code $LASTEXITCODE" }
        }
    } finally {
        Pop-Location
    }
}

Export-ModuleMember -Function Invoke-RustGate
