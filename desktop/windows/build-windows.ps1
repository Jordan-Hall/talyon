# Build Native Windows Desktop (Rust gd_desktop_ffi.dll + WinUI 3 .NET 9 NativeAOT + Inno Setup .exe)
# Pass -BrandDir <overlay-dir> (containing brand.json, windows-brand.json, optional icon/logo)
# to stamp publisher identity, auto-update feed, and optional Authenticode signing cleanly.
param(
    [string]$Arch = "x64",
    [string]$BrandId = "talyon",
    [string]$BrandDir = "",
    [string]$AppVersion = "0.1.0",
    [string]$SignPfx = $env:WIN_SIGN_PFX,
    [string]$SignPass = $env:WIN_SIGN_PASS,
    [string]$SignThumbprint = $env:WIN_SIGN_THUMBPRINT
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

$BrandName = "Talyon Desktop"
$BrandPublisher = "Talyon"
$BrandUrl = "https://github.com/Jordan-Hall/talyon"
$OutputBase = "TalyonDesktop-Setup-$Arch"
$IconPath = ""

if (-not [string]::IsNullOrWhiteSpace($BrandDir) -and (Test-Path (Join-Path $BrandDir "windows-brand.json"))) {
    $meta = Get-Content (Join-Path $BrandDir "windows-brand.json") -Raw | ConvertFrom-Json
    if ($meta.AppName) { $BrandName = $meta.AppName }
    if ($meta.Publisher) { $BrandPublisher = $meta.Publisher }
    if ($meta.PublisherUrl) { $BrandUrl = $meta.PublisherUrl }
    if ($meta.OutputBaseFilename) { $OutputBase = $meta.OutputBaseFilename }
    if ($meta.BrandId) { $BrandId = $meta.BrandId }
    $candIcon = Join-Path $BrandDir "app.ico"
    if (Test-Path $candIcon) { $IconPath = $candIcon }
}

if (-not $IconPath) {
    $own = Join-Path $Root "design\brands\$BrandId\app.ico"
    if (Test-Path $own) { $IconPath = $own }
}

Write-Host "==> Building Rust native library (talyon-desktop-ffi, Direct3D Instanced 240fps + Auto-Updater)"
cargo build --manifest-path "$Root\Cargo.toml" -p talyon-desktop-ffi -p talyon-ai-harness --release
$CargoTarget = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$Root\target" }
$DllPath = Join-Path $CargoTarget "release\talyon_desktop_ffi.dll"
if (-not (Test-Path $DllPath)) { throw "Expected native library at $DllPath" }
New-Item -ItemType Directory -Force -Path "$PSScriptRoot\NativeBin" | Out-Null
Copy-Item -Force $DllPath "$PSScriptRoot\NativeBin\talyon_desktop_ffi.dll"
$McpPath = Join-Path $CargoTarget "release\talyon-mcp.exe"
if (Test-Path $McpPath) { Copy-Item -Force $McpPath "$PSScriptRoot\NativeBin\talyon-mcp.exe" }

Write-Host "==> Building WinUI 3 Native Windows app ($Arch, brand=$BrandId, publisher=$BrandPublisher)"
$PubDir = "$PSScriptRoot\publish\win-$Arch-$BrandId"
$dotnetArgs = @(
    "publish", "$PSScriptRoot\Kedge.Desktop.Windows.csproj",
    "-c", "Release",
    "-r", "win-$Arch",
    "-p:Platform=$Arch",
    "-p:BrandId=$BrandId",
    "-p:BrandName=$BrandName",
    "-p:BrandPublisher=$BrandPublisher",
    "-p:AppVersion=$AppVersion",
    "-o", $PubDir,
    "--self-contained", "true"
)
if ($IconPath) { $dotnetArgs += "-p:BrandIconPath=$IconPath" }
& dotnet @dotnetArgs

if (-not [string]::IsNullOrWhiteSpace($BrandDir) -and (Test-Path $BrandDir)) {
    Write-Host "==> Stamping white-label brand overlay from $BrandDir"
    foreach ($file in @("brand.json", "brand-logo.png", "brand-wordmark.png")) {
        $src = Join-Path $BrandDir $file
        if (Test-Path $src) { Copy-Item -Force $src (Join-Path $PubDir $file) }
    }
}

function Invoke-CodeSign([string]$TargetPath) {
    $signtool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
    if (-not $signtool) { return }
    if ($SignPfx -and (Test-Path $SignPfx)) {
        Write-Host "==> Authenticode signing $TargetPath with PFX"
        & $signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f $SignPfx /p $SignPass /d $BrandName $TargetPath
    } elseif ($SignThumbprint) {
        Write-Host "==> Authenticode signing $TargetPath with Cert Store thumbprint"
        & $signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /sha1 $SignThumbprint /d $BrandName $TargetPath
    }
}

Invoke-CodeSign (Join-Path $PubDir "KedgeDesktop.exe")

$iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1

if ($iscc) {
    Write-Host "==> Building Inno Setup Windows Installer ($OutputBase.exe)"
    $isccArgs = @(
        "/DAppName=$BrandName",
        "/DAppPublisher=$BrandPublisher",
        "/DAppPublisherURL=$BrandUrl",
        "/DAppVersion=$AppVersion",
        "/DSourceDir=$PubDir",
        "/DOutputBaseFilename=$OutputBase"
    )
    if ($IconPath) { $isccArgs += "/DSetupIcon=$IconPath" }
    $isccArgs += "$PSScriptRoot\installer.iss"
    & $iscc @isccArgs
    $setupExe = Join-Path $PSScriptRoot "dist\$OutputBase.exe"
    if (Test-Path $setupExe) { Invoke-CodeSign $setupExe }
}

Write-Host "==> Native Windows build complete at $PubDir (zero Electron, zero WebView2)."
