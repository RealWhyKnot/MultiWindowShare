[CmdletBinding()]
param(
    [string] $Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
)

$ErrorActionPreference = 'Stop'
$errors = New-Object System.Collections.Generic.List[string]

$tracked = @(& git -C $Root ls-files '*.ps1' '*.psm1' '*.psd1')
if ($LASTEXITCODE -ne 0) { throw "git ls-files failed in $Root ($LASTEXITCODE)" }

foreach ($relative in $tracked) {
    if (-not $relative) { continue }
    $path = Join-Path $Root $relative
    if (-not (Test-Path -LiteralPath $path)) { continue }
    $parseErrors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($path, [ref]$null, [ref]$parseErrors)
    foreach ($e in @($parseErrors)) {
        if (-not $e) { continue }
        $errors.Add("$relative (line $($e.Extent.StartLineNumber):$($e.Extent.StartColumnNumber)): $($e.Message)") | Out-Null
    }
}

if ($errors.Count -gt 0) {
    Write-Host 'PowerShell syntax errors:'
    foreach ($e in $errors) { Write-Host "  $e" }
    throw "Found $($errors.Count) PowerShell syntax error(s)."
}

Write-Host "Parsed $($tracked.Count) tracked PowerShell file(s) cleanly."
