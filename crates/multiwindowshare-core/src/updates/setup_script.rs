use crate::process_tree::ProcessId;

#[derive(Debug)]
pub struct SetupPaths<'path> {
    pub setup: &'path str,
    pub staging: &'path str,
    pub install: &'path str,
    pub exe: &'path str,
    pub log: &'path str,
}

#[must_use]
pub fn run_setup(process_id: ProcessId, paths: &SetupPaths<'_>) -> String {
    let process_id = process_id.0;
    let setup = quote(paths.setup);
    let staging = quote(paths.staging);
    let install = quote(paths.install);
    let exe = quote(paths.exe);
    let log = quote(paths.log);
    let arguments = quote(&format!("/S /D={}", paths.install));
    format!(
        r#"#!/usr/bin/env pwsh
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$applied = $false
$logPath = {log}
$encoding = [Text.UTF8Encoding]::new($false)
$launch = @{{ PassThru = $true; WindowStyle = 'Hidden' }}
try {{
    Wait-Process -Id {process_id} -Timeout 300 -ErrorAction SilentlyContinue
    if (Get-Process -Id {process_id} -ErrorAction SilentlyContinue) {{
        throw [InvalidOperationException]::new('MultiWindowShare did not exit in time')
    }}
    $sessionId = (Get-Process -Id $PID).SessionId
    $waitUntil = [DateTime]::UtcNow.AddSeconds(5)
    while ([DateTime]::UtcNow -lt $waitUntil) {{
        if (@(Get-Process -Name 'MultiWindowShare' -ErrorAction SilentlyContinue | Where-Object {{ $_.SessionId -eq $sessionId }}).Count -eq 0) {{
            break
        }}
        Start-Sleep -Milliseconds 100
    }}
    $setup = Start-Process -FilePath {setup} -ArgumentList {arguments} -Wait @launch
    if ($setup.ExitCode -ne 0) {{
        throw [InvalidOperationException]::new("setup exited with code $($setup.ExitCode)")
    }}
    $applied = $true
}} catch {{
    $message = "$(Get-Date -Format s) update failed" + [Environment]::NewLine + ($_ | Out-String)
    [IO.File]::AppendAllText($logPath, $message, $encoding)
}} finally {{
    try {{
        if (-not (Get-Process -Id {process_id} -ErrorAction SilentlyContinue)) {{
            Start-Process -FilePath {exe} -WorkingDirectory {install}
        }}
    }} catch {{
        [IO.File]::AppendAllText($logPath, ($_ | Out-String), $encoding)
    }} finally {{
        Remove-Item -LiteralPath {staging} -Recurse -Force -ErrorAction SilentlyContinue
    }}
}}
if (-not $applied) {{
    exit 1
}}
exit 0
"#
    )
    .replace('\n', "\r\n")
}

fn quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for character in value.chars() {
        quoted.push(character);
        if matches!(
            character,
            '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}'
        ) {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}
