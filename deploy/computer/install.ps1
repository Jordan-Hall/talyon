# Puts the computer program in your own profile and pairs it. No administrator rights.
#   $hub='https://your-website'; irm "$hub/pkg/computer/install.ps1" | iex
& {
    param([string]$hub)
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    if ($hub -notmatch '^https://') { throw 'Copy the whole command from the website.' }
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'This needs 64-bit Windows.' }
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $hub = $hub.TrimEnd('/')
    $dir = Join-Path $env:LOCALAPPDATA 'gd-computer'
    $exe = Join-Path $dir 'gd-computer.exe'
    $new = Join-Path $dir 'gd-computer.new.exe'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $sums = Invoke-RestMethod "$hub/pkg/computer/sums.json?t=$([DateTime]::UtcNow.Ticks)"
    $want = [string]$sums.'windows-x64'
    if (-not $want) { throw 'The download is not available yet.' }
    Invoke-WebRequest -UseBasicParsing "$hub/pkg/computer/gd-computer-windows-x64.exe?v=$want" -OutFile $new
    # Not Get-FileHash: it is missing when this was started from PowerShell 7.
    $got = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes($new))).Replace('-', '')
    if ($got -ne $want) { Remove-Item $new; throw 'The download was damaged. Try again.' }
    Get-Process gd-computer -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
    for ($i = 0; ; $i++) {
        try { Move-Item -Force $new $exe; break }
        catch { if ($i -ge 20) { throw }; Start-Sleep -Milliseconds 250 }
    }
    & $exe setup --hub $hub
} $hub
