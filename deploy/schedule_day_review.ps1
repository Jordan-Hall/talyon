<#
.SYNOPSIS
  Register (or remove) the scheduled task that reviews each trading day at
  21:05 UTC, Monday to Friday, at below-normal priority.

.DESCRIPTION
    powershell -ExecutionPolicy Bypass -File deploy\schedule_day_review.ps1 [-Print] [-WhatIf] [-Remove]
        [-TaskName GoldDesk-DayReview] [-At 21:05]

  The task runs deploy\day_review_task.ps1, which picks the day in UTC and
  runs tools\day_review.py for it; the report lands in
  data\review\<day>\report.html and the log in logs\day_review.log.

  -Print shows what would be registered and changes nothing. -WhatIf does the
  same through PowerShell's own confirmation. -Remove unregisters the task.

  Time: task triggers are local time unless their start boundary carries a
  UTC offset. The trigger is given one in UTC ("...T21:05:00Z", Task
  Scheduler's "synchronize across time zones"), so it keeps to 21:05 UTC
  through BST and GMT. Should it ever fire an hour early after a clock change,
  the wrapper waits for 21:05 UTC; an hour late, it still reviews the right
  day, because the day is worked out in UTC.

  Priority 7 is below normal; the wrapper also sets its own process below
  normal, and python and the replay inherit it. A run is stopped after three
  hours (up to two of them waiting for 21:05 UTC), so a stuck MT5 start
  cannot linger.

  Telegram: the review reads only files and databases the desk has already
  written (the ledger read-only, data\review\<day>\) plus MT5 history. It
  never opens a Telegram client or session file, so it cannot collide with
  the watcher. It does attach to the MT5 terminal on this machine for the
  day's deals, as tools\day_review.py always has.

  Register from the main checkout: the task points at this script's folder,
  and a worktree's folder goes away when the worktree is removed.
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    [string]$TaskName = "GoldDesk-DayReview",
    [ValidatePattern('^\d{2}:\d{2}$')]
    [string]$At = "21:05",
    [switch]$Print,
    [switch]$Remove
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$wrapper = Join-Path $repo "deploy\day_review_task.ps1"

if ($Remove) {
    if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
        if ($PSCmdlet.ShouldProcess($TaskName, "Unregister scheduled task")) {
            Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
            Write-Host "removed $TaskName"
        }
    } else { Write-Host "no task called $TaskName" }
    return
}

$py = if (Test-Path (Join-Path $repo ".venv-bridge\Scripts\python.exe")) { Join-Path $repo ".venv-bridge\Scripts\python.exe" } else { (Get-Command python).Source }

# The first weekday on or after today whose 21:05 UTC is still ahead; the
# weekly trigger repeats from it.
$now = [DateTime]::UtcNow
$first = [DateTime]::SpecifyKind($now.Date.Add([TimeSpan]::Parse($At)), "Utc")
if ($first -le $now) { $first = $first.AddDays(1) }
while ($first.DayOfWeek -in "Saturday", "Sunday") { $first = $first.AddDays(1) }
$boundary = $first.ToString("yyyy-MM-ddTHH:mm:ss") + "Z"
$localNow = $first.ToLocalTime()

$arg = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$wrapper`" -Python `"$py`" -At $At"

if ($Print) {
    Write-Host "task      $TaskName"
    Write-Host "runs      powershell.exe $arg"
    Write-Host "in        $repo"
    Write-Host "when      Mon-Fri $At UTC, first $boundary (that is $($localNow.ToString('HH:mm')) local on that day)"
    Write-Host "priority  7 (below normal), stopped after 3 hours, one run at a time"
    Write-Host "as        $env:USERNAME, only while logged on, not elevated"
    if ($repo -match '\\\.claude\\worktrees\\') { Write-Warning "this is a worktree; register from the main checkout" }
    return
}

if ($repo -match '\\\.claude\\worktrees\\') {
    if (-not $WhatIfPreference) { throw "$repo is a worktree; register from the main checkout" }
    Write-Warning "this is a worktree; register from the main checkout"
}
& $py -c "import MetaTrader5" 2>$null
if ($LASTEXITCODE -ne 0) { Write-Warning "$py cannot import MetaTrader5; the review will fail to read the desk's deals" }

$action = New-ScheduledTaskAction -Execute "powershell.exe" -Argument $arg -WorkingDirectory $repo
$trigger = New-ScheduledTaskTrigger -Weekly -DaysOfWeek Monday, Tuesday, Wednesday, Thursday, Friday -At $localNow
$trigger.StartBoundary = $boundary
$settings = New-ScheduledTaskSettingsSet -Priority 7 -ExecutionTimeLimit (New-TimeSpan -Hours 3) `
    -MultipleInstances IgnoreNew -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
$principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Limited

if ($PSCmdlet.ShouldProcess($TaskName, "Register scheduled task (Mon-Fri $At UTC, first $boundary)")) {
    if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
    }
    Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger $trigger -Settings $settings `
        -Principal $principal -Description "Daily review of each channel against the desk and the replay (deploy\schedule_day_review.ps1)" | Out-Null
    Write-Host "registered ${TaskName}: Mon-Fri $At UTC, first $boundary"
}
