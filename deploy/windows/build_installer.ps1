# Build & Publish Official Talyon Windows Installer (.exe) + Auto-Update Feed
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File deploy\windows\build_installer.ps1 -Version 1.0.2 -VersionCode 10002 -Publish
#
# Optional Authenticode Code Signing (shows "Verified publisher: Talyon" in Windows UAC / SmartScreen):
#   $env:WIN_SIGN_PFX = "C:\path\to\codesign.pfx"
#   $env:WIN_SIGN_PASS = "<password>"
#   # OR Windows Cert Store thumbprint:
#   $env:WIN_SIGN_THUMBPRINT = "<sha1-thumbprint>"
param(
    [string]$Version = "1.0.2",
    [int]$VersionCode = 10002,
    [string]$ReleaseNotes = "Official Windows Setup Installer, Talyon publisher branding, and built-in automatic updates.",
    [switch]$Mandatory = $false,
    [switch]$Publish = $false,
    [string]$OvhServer = "ubuntu@203.0.113.10",
    [string]$SignPfx = $env:WIN_SIGN_PFX,
    [string]$SignPass = $env:WIN_SIGN_PASS,
    [string]$SignThumbprint = $env:WIN_SIGN_THUMBPRINT
)
$ErrorActionPreference = "Stop"

$WinDir = $PSScriptRoot
$Root = Split-Path -Parent (Split-Path -Parent $WinDir)
$IcoPath = Join-Path $WinDir "trading-field-guide.ico"
$AppCrate = Join-Path $WinDir "tfg-win-app"
$StageDir = Join-Path $WinDir "stage"
$DistDir = Join-Path $WinDir "dist"

Write-Host "==> [1/5] Generating multi-resolution Talyon .ico" -ForegroundColor Yellow
python "$Root\tools\make_tfg_ico.py" "$IcoPath"

Write-Host "==> [2/5] Compiling native Windows Talyon.exe (v$Version, code $VersionCode)" -ForegroundColor Yellow
$env:TFG_APP_VERSION = $Version
$env:TFG_VERSION_CODE = "$VersionCode"
$CargoOut = Join-Path $WinDir "target-win-app"
cargo build --manifest-path "$AppCrate\Cargo.toml" --release --target-dir "$CargoOut"
$ExePath = Join-Path $CargoOut "release\Talyon.exe"
if (-not (Test-Path $ExePath)) { throw "Expected compiled exe at $ExePath" }

if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
New-Item -ItemType Directory -Force -Path $StageDir, $DistDir | Out-Null
Copy-Item -Force $ExePath (Join-Path $StageDir "Talyon.exe")
Copy-Item -Force $IcoPath (Join-Path $StageDir "trading-field-guide.ico")

$SignTool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName

function Invoke-AuthenticodeSign([string]$File) {
    if (-not $SignTool) { return $false }
    if ($SignPfx -and (Test-Path $SignPfx)) {
        Write-Host "    Authenticode signing $(Split-Path -Leaf $File) (PFX + DigiCert RFC3161 timestamp)..." -ForegroundColor Cyan
        & $SignTool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f $SignPfx /p $SignPass /d "Talyon" /du "https://talyon.example" $File
        return $true
    }
    if ($SignThumbprint) {
        Write-Host "    Authenticode signing $(Split-Path -Leaf $File) (Cert Store + DigiCert RFC3161 timestamp)..." -ForegroundColor Cyan
        & $SignTool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /sha1 $SignThumbprint /d "Talyon" /du "https://talyon.example" $File
        return $true
    }
    return $false
}

$SignedApp = Invoke-AuthenticodeSign (Join-Path $StageDir "Talyon.exe")

Write-Host "==> [3/5] Compiling Inno Setup 6 Windows Installer (Talyon-Setup-x64.exe)" -ForegroundColor Yellow
$Iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $Iscc) { throw "Inno Setup 6 (ISCC.exe) not found. Install via: winget install JRSoftware.InnoSetup" }

$isccArgs = @(
    "/DAppVersion=$Version",
    "/DSourceDir=$StageDir",
    "/DOutputDir=$DistDir",
    (Join-Path $WinDir "Talyon.iss")
)
& $Iscc @isccArgs

$SetupExe = Join-Path $DistDir "Talyon-Setup-x64.exe"
if (-not (Test-Path $SetupExe)) { throw "Expected installer at $SetupExe" }
$SignedSetup = Invoke-AuthenticodeSign $SetupExe

Write-Host "==> [4/5] Writing SHA-256 auto-update manifest (latest.json) & Winget manifest" -ForegroundColor Yellow
$Sha256 = (Get-FileHash -Algorithm SHA256 $SetupExe).Hash.ToLowerInvariant()
$Sha256Upper = $Sha256.ToUpperInvariant()
$SizeBytes = (Get-Item $SetupExe).Length
$PublishedAt = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
$DownloadUrl = "https://api.talyon.example/pkg/windows/Talyon-Setup-x64.exe"

$ManifestObj = [ordered]@{
    brand = "tfg"
    publisher = "Talyon"
    platform = "windows"
    arch = "x64"
    version = $Version
    version_code = $VersionCode
    published_at = $PublishedAt
    mandatory = [bool]$Mandatory
    min_supported_version_code = 10000
    release_notes = $ReleaseNotes
    installer_type = "inno_exe"
    url = $DownloadUrl
    sha256 = $Sha256
    size = $SizeBytes
    authenticode_signed = [bool]$SignedSetup
}
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$LatestJsonPath = Join-Path $DistDir "latest.json"
[System.IO.File]::WriteAllText($LatestJsonPath, (($ManifestObj | ConvertTo-Json -Depth 4) + "`n"), $Utf8NoBom)

$WingetYaml = @"
PackageIdentifier: Talyon.Desktop
PackageVersion: $Version
PackageLocale: en-GB
Publisher: Talyon
PublisherUrl: https://talyon.example
PackageName: Talyon
PackageUrl: https://talyon.example/app?os=windows
License: Proprietary
ShortDescription: Multi-Asset Trading Terminal, Free Anonymous Demo & Structured Academy
InstallerType: inno
Installers:
  - Architecture: x64
    InstallerUrl: $DownloadUrl
    InstallerSha256: $Sha256Upper
ManifestType: singleton
ManifestVersion: 1.6.0
"@
$WingetPath = Join-Path $DistDir "Talyon.yaml"
[System.IO.File]::WriteAllText($WingetPath, ($WingetYaml + "`n"), $Utf8NoBom)

Write-Host "==> Built Windows Installer cleanly:" -ForegroundColor Green
Write-Host "    Installer: $SetupExe ($([math]::Round($SizeBytes / 1KB, 1)) KB)"
Write-Host "    SHA-256:   $Sha256"
Write-Host "    Signed:    $SignedSetup"

if ($Publish) {
    Write-Host "==> [5/5] Publishing Windows Installer + Auto-Update feed to $OvhServer..." -ForegroundColor Yellow
    scp -q "$SetupExe" "${OvhServer}:/tmp/Talyon-Setup-x64.exe"
    scp -q "$LatestJsonPath" "${OvhServer}:/tmp/tfg-win-latest.json"
    scp -q "$WingetPath" "${OvhServer}:/tmp/Talyon.yaml"
    ssh -o ConnectTimeout=30 $OvhServer "sudo mkdir -p /opt/gd-hub/data/pkg/windows /opt/gd-hub/data/pkg/winget && sudo mv /tmp/Talyon-Setup-x64.exe /opt/gd-hub/data/pkg/windows/Talyon-Setup-x64.exe && sudo mv /tmp/tfg-win-latest.json /opt/gd-hub/data/pkg/windows/latest.json && sudo mv /tmp/Talyon.yaml /opt/gd-hub/data/pkg/winget/Talyon.yaml && sudo chown -R 10001:10001 /opt/gd-hub/data/pkg/windows /opt/gd-hub/data/pkg/winget && ls -lh /opt/gd-hub/data/pkg/windows/"
    Write-Host "==> Published LIVE at $DownloadUrl" -ForegroundColor Green
}
