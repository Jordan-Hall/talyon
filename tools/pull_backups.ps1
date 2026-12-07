# Copies the OVH server's newest database backup to this PC, so losing the
# server loses at most a day. Run daily by the GoldDeskBackupPull task
# (Windows scheduled task, 09:30, catches up after the PC was off); keeps 30 days.
$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot '..\backups'
New-Item -ItemType Directory -Force $root | Out-Null
$tmp = Join-Path $root 'incoming.tgz'
$p = Start-Process -FilePath ssh -ArgumentList '-o','BatchMode=yes','ubuntu@203.0.113.10','sudo tar -C /opt/backups -chzf - latest' -RedirectStandardOutput $tmp -NoNewWindow -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "backup pull failed ($($p.ExitCode))" }
$day = (Get-Date).ToUniversalTime().ToString('yyyy-MM-dd')
$dest = Join-Path $root $day
New-Item -ItemType Directory -Force $dest | Out-Null
& (Join-Path $env:SystemRoot 'System32\tar.exe') -xzf $tmp -C $dest
if ($LASTEXITCODE -ne 0) { throw "unpacking the backup failed ($LASTEXITCODE)" }
Remove-Item $tmp
Get-ChildItem $root -Directory | Where-Object { $_.Name -match '^\d{4}-\d{2}-\d{2}$' -and $_.Name -lt (Get-Date).AddDays(-30).ToString('yyyy-MM-dd') } | Remove-Item -Recurse -Force
Write-Output "pulled $day"
