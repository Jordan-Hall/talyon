# Talyon — Self-Hosted Windows Installer (PowerShell)
# Usage:
#   irm https://api.talyon.example/pkg/install.ps1 | iex
$ErrorActionPreference = "Stop"

$AppName = "Talyon"
$InstallDir = Join-Path $env:LOCALAPPDATA "Talyon"
$LauncherPath = Join-Path $InstallDir "Talyon.cmd"
$StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$DesktopDir = [Environment]::GetFolderPath("Desktop")

Write-Host "==> Installing $AppName into $InstallDir..." -ForegroundColor Yellow
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$launcher = @'
@echo off
setlocal
set "NATIVE=%LOCALAPPDATA%\Talyon\Talyon.exe"
if exist "%NATIVE%" (
  start "" "%NATIVE%" %*
  exit /b 0
)
set "URL=https://talyon.example/chart"
for %%B in (
  "%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe"
  "%ProgramFiles%\Microsoft\Edge\Application\msedge.exe"
  "%ProgramFiles%\Google\Chrome\Application\chrome.exe"
  "%LocalAppData%\Google\Chrome\Application\chrome.exe"
  "%ProgramFiles%\BraveSoftware\Brave-Browser\Application\brave.exe"
) do (
  if exist %%~B (
    start "" %%~B --app="%URL%"
    exit /b 0
  )
)
start "" "%URL%"
'@

Set-Content -Path $LauncherPath -Value $launcher -Encoding ASCII

$WshShell = New-Object -ComObject WScript.Shell
foreach ($dir in @($StartMenuDir, $DesktopDir)) {
  if (Test-Path $dir) {
    $lnk = $WshShell.CreateShortcut((Join-Path $dir "$AppName.lnk"))
    $lnk.TargetPath = $LauncherPath
    $lnk.WorkingDirectory = $InstallDir
    $lnk.WindowStyle = 7
    $lnk.Description = "Talyon — Free Live Charts, Paper Practice Desk & Training Academy"
    $lnk.Save()
  }
}

Write-Host "==> Installed! Launch '$AppName' from your Desktop or Start Menu." -ForegroundColor Green
Start-Process $LauncherPath
