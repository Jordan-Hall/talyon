<#
.SYNOPSIS
  Start or stop gd-hub, and the Cloudflare Tunnel (and ntfy) in front of it.

.DESCRIPTION
  gd-hub listens on loopback only; Cloudflare Tunnel makes it reachable at
  the public host name in deploy\hub\cloudflared.yml. This script touches
  nothing else: not the desk, the bridge, the watcher or dual_desk, and not
  the GoldDesk scheduled task.

    powershell -ExecutionPolicy Bypass -File deploy\hub\hub.ps1            # start
    powershell -ExecutionPolicy Bypass -File deploy\hub\hub.ps1 -Stop
    powershell -ExecutionPolicy Bypass -File deploy\hub\hub.ps1 -Status
        [-NoTunnel] [-Ntfy] [-Binary path\to\gd-hub.exe]

  First time: copy gd-hub.toml.example and cloudflared.yml.example to the
  same names without .example, edit them, then run once:
      gd-hub.exe init --config deploy\hub\gd-hub.toml
      gd-hub.exe create-user --config deploy\hub\gd-hub.toml --email you@example.com   (a Talyon owner)
  (see docs\HUB.md). Logs: logs\gd-hub.log, logs\cloudflared-hub.log, logs\ntfy.log.

  -NoTunnel starts only the hub (reachable on this PC only).
  -Ntfy also starts a self-hosted ntfy server (deploy\hub\ntfy.yml), the
  UnifiedPush distributor backend.
#>
[CmdletBinding()]
param(
    [switch]$Stop,
    [switch]$Status,
    [switch]$NoTunnel,
    [switch]$Ntfy,
    [string]$Binary = ""
)
$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Set-Location $Root
$Config = Join-Path $PSScriptRoot "gd-hub.toml"
$Tunnel = Join-Path $PSScriptRoot "cloudflared.yml"
$NtfyConfig = Join-Path $PSScriptRoot "ntfy.yml"
$StateDir = Join-Path $Root "state"
$LogDir = Join-Path $Root "logs"
New-Item -ItemType Directory -Force $StateDir, $LogDir | Out-Null

# Each piece is tracked by a pid file and stopped only if that pid is still
# the program we started, so a recycled pid is never killed by mistake.
$Pieces = @(
    @{ Name = "gd-hub"; Pid = Join-Path $StateDir "gd-hub.pid"; Image = "gd-hub" },
    @{ Name = "cloudflared"; Pid = Join-Path $StateDir "cloudflared-hub.pid"; Image = "cloudflared" },
    @{ Name = "ntfy"; Pid = Join-Path $StateDir "ntfy-hub.pid"; Image = "ntfy" }
)

function Get-Running($piece) {
    if (-not (Test-Path $piece.Pid)) { return $null }
    $id = [int](Get-Content $piece.Pid -Raw)
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($p -and $p.ProcessName -eq $piece.Image) { return $p }
    return $null
}

function Stop-Piece($piece) {
    $p = Get-Running $piece
    if ($p) {
        Stop-Process -Id $p.Id -Force -Confirm:$false
        Write-Host "stopped $($piece.Name) (pid $($p.Id))"
    }
    if (Test-Path $piece.Pid) { Remove-Item $piece.Pid -Force -Confirm:$false }
}

if ($Status) {
    foreach ($piece in $Pieces) {
        $p = Get-Running $piece
        if ($p) { Write-Host "$($piece.Name): running (pid $($p.Id))" } else { Write-Host "$($piece.Name): stopped" }
    }
    exit 0
}

if ($Stop) {
    foreach ($piece in $Pieces) { Stop-Piece $piece }
    exit 0
}

if (-not (Test-Path $Config)) {
    throw "No $Config. Copy gd-hub.toml.example to gd-hub.toml and edit it (docs\HUB.md)."
}

if (-not $Binary) {
    $candidates = @()
    if ($env:CARGO_TARGET_DIR) { $candidates += Join-Path $env:CARGO_TARGET_DIR "release\gd-hub.exe" }
    $candidates += Join-Path $Root "transports\rust\target\release\gd-hub.exe"
    $candidates += Join-Path $env:USERPROFILE ".cargo-target\release\gd-hub.exe"
    $Binary = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $Binary) {
        throw "No gd-hub.exe found. Build it with: cd transports\rust; cargo build --release -p gd-hub (not while another release build runs: this PC runs out of memory with two)"
    }
}

if (Get-Running $Pieces[0]) {
    Write-Host "gd-hub is already running; -Stop first to restart it."
} else {
    $p = Start-Process -FilePath $Binary -ArgumentList @("serve", "--config", "`"$Config`"") -WorkingDirectory $Root `
        -RedirectStandardOutput (Join-Path $LogDir "gd-hub.log") -RedirectStandardError (Join-Path $LogDir "gd-hub.err.log") `
        -WindowStyle Hidden -PassThru
    Set-Content -Path $Pieces[0].Pid -Value $p.Id
    Start-Sleep -Milliseconds 800
    if ($p.HasExited) { throw "gd-hub exited at once; see logs\gd-hub.err.log" }
    Write-Host "gd-hub started (pid $($p.Id)); health: http://127.0.0.1:8795/health"
}

if ($Ntfy) {
    if (-not (Test-Path $NtfyConfig)) { throw "No $NtfyConfig; copy ntfy.yml.example and edit it." }
    $ntfyExe = (Get-Command ntfy -ErrorAction SilentlyContinue).Source
    if (-not $ntfyExe) { throw "ntfy is not on PATH; install it from https://ntfy.sh (docs\HUB.md)." }
    if (-not (Get-Running $Pieces[2])) {
        $p = Start-Process -FilePath $ntfyExe -ArgumentList @("serve", "--config", "`"$NtfyConfig`"") -WorkingDirectory $Root `
            -RedirectStandardOutput (Join-Path $LogDir "ntfy.log") -RedirectStandardError (Join-Path $LogDir "ntfy.err.log") `
            -WindowStyle Hidden -PassThru
        Set-Content -Path $Pieces[2].Pid -Value $p.Id
        Write-Host "ntfy started (pid $($p.Id))"
    }
}

if (-not $NoTunnel) {
    if (-not (Test-Path $Tunnel)) {
        Write-Host "No $Tunnel; the hub is reachable on this PC only. Copy cloudflared.yml.example to set up the tunnel."
        exit 0
    }
    $cf = (Get-Command cloudflared -ErrorAction SilentlyContinue).Source
    if (-not $cf) { throw "cloudflared is not on PATH; install it (winget install Cloudflare.cloudflared)." }
    if (Get-Running $Pieces[1]) {
        Write-Host "cloudflared is already running."
    } else {
        $p = Start-Process -FilePath $cf -ArgumentList @("tunnel", "--config", "`"$Tunnel`"", "run") -WorkingDirectory $Root `
            -RedirectStandardOutput (Join-Path $LogDir "cloudflared-hub.log") -RedirectStandardError (Join-Path $LogDir "cloudflared-hub.err.log") `
            -WindowStyle Hidden -PassThru
        Set-Content -Path $Pieces[1].Pid -Value $p.Id
        Write-Host "cloudflared started (pid $($p.Id))"
    }
}
