<#
.SYNOPSIS
  What the GoldDesk-DayReview scheduled task runs: tools\day_review.py for the
  latest weekday whose close (21:05 UTC) has passed, at below-normal priority.

.DESCRIPTION
    powershell -ExecutionPolicy Bypass -File deploy\day_review_task.ps1 [-Day 2026-09-25] [-Python path]

  The day is worked out in UTC, never local time. Started up to two hours
  before 21:05 UTC (a trigger an hour early after a clock change), it waits
  for 21:05 and reviews today; started later, after a missed run or on a
  weekend, it reviews the latest weekday already due.

  The review reads the desk's ledger (read-only), MT5 history and the replay.
  It never opens a Telegram client or session file, so it runs alongside the
  watcher. Output goes to data\review\<day>\ and logs\day_review.log.
#>
[CmdletBinding()]
param(
    [string]$Day = "",
    [string]$Python = "",
    [string]$At = "21:05"
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $repo
# Children (python, the replay) inherit this.
[System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = "BelowNormal"
$logDir = Join-Path $repo "logs"; New-Item -ItemType Directory -Force $logDir | Out-Null
$log = Join-Path $logDir "day_review.log"

if (-not $Day) {
    $now = [DateTime]::UtcNow
    $due = [DateTime]::SpecifyKind($now.Date.Add([TimeSpan]::Parse($At)), "Utc")
    if ($now -lt $due -and ($due - $now).TotalHours -le 2 -and $now.DayOfWeek -notin "Saturday", "Sunday") {
        Start-Sleep -Seconds ([int][Math]::Ceiling(($due - $now).TotalSeconds))
        $d = $due.Date
    } else {
        $d = if ($now -ge $due) { $now.Date } else { $now.Date.AddDays(-1) }
        while ($d.DayOfWeek -in "Saturday", "Sunday") { $d = $d.AddDays(-1) }
    }
    $Day = $d.ToString("yyyy-MM-dd")
}

if (-not $Python) {
    $Python = if (Test-Path (Join-Path $repo ".venv-bridge\Scripts\python.exe")) { Join-Path $repo ".venv-bridge\Scripts\python.exe" } else { (Get-Command python).Source }
}
$env:PYTHONUTF8 = "1"
$utf8 = [Text.UTF8Encoding]::new($false)
[IO.File]::AppendAllText($log, "---- $([DateTime]::UtcNow.ToString('yyyy-MM-dd HH:mm:ss'))Z review $Day`r`n", $utf8)
# Through cmd so python's UTF-8 output reaches the log as bytes: Windows
# PowerShell would re-encode it, and under Stop treat any stderr line as a failure.
$script = Join-Path $repo "tools\day_review.py"
& cmd.exe /c "`"`"$Python`" `"$script`" $Day >> `"$log`" 2>&1`""
$code = $LASTEXITCODE
[IO.File]::AppendAllText($log, "---- exit $code`r`n", $utf8)
exit $code
