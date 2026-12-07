<#
.SYNOPSIS
  Cleanup helper for the retired terminal-bridge mobile stack (`-Stop` only).
#>
[CmdletBinding()]
param(
    [string]$Account = "",
    [switch]$Stop
)

$ErrorActionPreference = "Stop"
if (-not $Stop) {
    throw "This terminal-bridge stack launcher is retired. Run gd-cored with CORE_TRANSPORT=native or webterm; do not start a broker bridge. -Stop remains available for cleanup."
}
$repo = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $repo
$suffix = if ($Account) { "-$Account" } else { "" }
$pidFile = Join-Path $repo "state\mobile_stack$suffix.pids"

function Test-StackPid([string]$id, [string]$kind) {
    if ($id -notmatch '^\d+$') { return $false }
    $p = Get-CimInstance Win32_Process -Filter "ProcessId = $id" -ErrorAction SilentlyContinue
    if (-not $p) { return $false }
    if ($kind -eq "bridge") { return ([string]$p.CommandLine) -match 'run_bridge\.py' }
    return $p.Name -eq "gd-cored.exe"
}

if (Test-Path $pidFile) {
    $ids = @(Get-Content $pidFile | Where-Object { $_ -match '^\d+$' })
    for ($i = 0; $i -lt $ids.Count; $i++) {
        if (Test-StackPid $ids[$i] $(if ($i -eq 0) { "bridge" } else { "engine" })) {
            & taskkill /T /F /PID $ids[$i] 2>$null | Out-Null
        }
    }
    Remove-Item $pidFile -Force
    Write-Host "mobile stack stopped"
} else {
    Write-Host "nothing recorded as running"
}
