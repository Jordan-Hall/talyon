# Build the Windows Installer (.msi) for the native Windows desktop app from a
# folder that `dotnet publish` produced (build-windows.ps1 makes one), and sign
# it when a certificate is set up (see signing\setup-signing.ps1).
#
#   pwsh desktop\windows\build-msi.ps1 -SourceDir desktop\windows\publish\win-x64-kedge
#
# Needs the WiX 5 tool:  dotnet tool install --global wix --version 5.0.2
# WiX 5 is used on purpose: later versions ask commercial users for a
# maintenance fee, and the rule here is that building costs nothing.
param(
    [Parameter(Mandatory)][string]$SourceDir,
    [string]$Arch = "x64",
    [string]$AppName = "Kedge Desktop",
    [string]$Publisher = "Kedge",
    [string]$PublisherUrl = "https://talyon.example",
    [string]$AppVersion = "1.0.2",
    [string]$ExeName = "KedgeDesktop.exe",
    [string]$InstallDirName = "",
    # Fixed per brand. Never change it for a brand that has shipped: upgrades stop working.
    [string]$UpgradeCode = "5C0E2B6E-6F3B-4E4E-9B5E-3D0B5C7A9F21",
    [string]$OutputBase = "",
    [string]$SignThumbprint = $env:WIN_SIGN_THUMBPRINT
)
$ErrorActionPreference = "Stop"
$SourceDir = (Resolve-Path -LiteralPath $SourceDir).Path
if (-not (Test-Path (Join-Path $SourceDir $ExeName))) { throw "No $ExeName in $SourceDir. Run build-windows.ps1 first." }
if (-not ($AppVersion -match '^\d+\.\d+\.\d+(\.\d+)?$')) { throw "AppVersion must be numbers like 1.0.2 (a Windows Installer rule)." }
if (-not $InstallDirName) { $InstallDirName = $AppName }
if (-not $OutputBase) { $OutputBase = ($AppName -replace '[^A-Za-z0-9]', '') + "-$AppVersion-$Arch" }

$wix = (Get-Command wix -ErrorAction SilentlyContinue).Source
if (-not $wix) { $wix = Join-Path $env:USERPROFILE ".dotnet\tools\wix.exe" }
if (-not (Test-Path $wix)) { throw "WiX is not installed. Run: dotnet tool install --global wix --version 5.0.2" }

$dist = Join-Path $PSScriptRoot "dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$msi = Join-Path $dist "$OutputBase.msi"
Write-Host "==> Building $msi"
& $wix build (Join-Path $PSScriptRoot "installer.wxs") -arch $Arch -o $msi `
    -d "SourceDir=$SourceDir" -d "AppName=$AppName" -d "Publisher=$Publisher" -d "PublisherUrl=$PublisherUrl" `
    -d "AppVersion=$AppVersion" -d "ExeName=$ExeName" -d "InstallDirName=$InstallDirName" -d "UpgradeCode=$UpgradeCode"
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $msi)) { throw "WiX did not produce the installer." }

if ($SignThumbprint) {
    & (Join-Path $PSScriptRoot "signing\sign.ps1") -Path $msi -Thumbprint $SignThumbprint -Description $AppName
} else {
    Write-Host "Not signed: no certificate is set up. Run signing\setup-signing.ps1 once, then build again."
}
Get-Item $msi | Select-Object Name, Length
