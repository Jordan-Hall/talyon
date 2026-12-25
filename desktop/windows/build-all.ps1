# One command: compile the native Windows desktop app and make both signed
# installers (.exe and .msi). Stops at the first step that fails.
#
#   pwsh desktop\windows\build-all.ps1                 # x64, version 1.0.2
#   pwsh desktop\windows\build-all.ps1 -AppVersion 1.0.3
#
# Needs, once per PC (none of it costs anything or needs admin):
#   - .NET 9 SDK        https://dot.net/v1/dotnet-install.ps1 -Channel 9.0
#   - Visual C++ build tools and the Windows SDK (already here for Rust)
#   - Inno Setup 6      winget install JRSoftware.InnoSetup --scope user
#   - WiX 5             dotnet tool install --global wix --version 5.0.2
#   - a signing certificate: signing\setup-signing.ps1
#
# Only one heavy build at a time on this PC: do not run it beside Gradle or
# another cargo release build.
param(
    [string]$Arch = "x64",
    [string]$AppVersion = "0.1.0",
    [string]$AppName = "Talyon Desktop",
    [string]$Publisher = "Talyon",
    [string]$PublisherUrl = "https://github.com/Jordan-Hall/talyon",
    [string]$BrandId = "talyon",
    # A brand's overlay folder (deploy/desktop/brand_desktop.py makes one): its
    # name, colours, hub and update feed. Version and code are stamped from here.
    [string]$BrandDir = "",
    [string]$ExeName = "TalyonDesktop",
    [string]$AppIdGuid = "",
    # What the app was called before, so an update takes the old program and shortcuts away.
    [string]$OldName = "",
    [string]$OldExeName = "",
    [string]$Icon = "",
    [int]$VersionCode = 0,
    # One per brand, and never changed once that brand has shipped an .msi.
    [string]$MsiUpgradeCode = "5C0E2B6E-6F3B-4E4E-9B5E-3D0B5C7A9F21",
    # Nobody can trade a broker account from this build. Its engine library refuses.
    [switch]$ViewOnlyBrokers,
    [switch]$SkipRust
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

if (-not $Icon) {
    # The brand's own: from its overlay folder, or drawn in design/brands.
    foreach ($dir in @($BrandDir, (Join-Path $Root "design\brands\$BrandId"))) {
        if ($dir -and (Test-Path (Join-Path $dir "app.ico"))) { $Icon = (Resolve-Path (Join-Path $dir "app.ico")).Path; break }
    }
}

function Step([string]$what) { Write-Host ""; Write-Host "==> $what" }
function Check([string]$what) { if ($LASTEXITCODE -ne 0) { throw "$what failed (exit $LASTEXITCODE)." } }

# Tools installed per user are not always on PATH.
$dotnetDir = Join-Path $env:LOCALAPPDATA "Microsoft\dotnet"
if (Test-Path (Join-Path $dotnetDir "dotnet.exe")) { $env:DOTNET_ROOT = $dotnetDir; $env:PATH = "$dotnetDir;$env:PATH" }
$env:PATH = "$env:USERPROFILE\.dotnet\tools;C:\Program Files (x86)\Microsoft Visual Studio\Installer;$env:PATH"
$env:DOTNET_CLI_TELEMETRY_OPTOUT = "1"
if (-not $env:WIN_SIGN_THUMBPRINT) { $env:WIN_SIGN_THUMBPRINT = [Environment]::GetEnvironmentVariable("WIN_SIGN_THUMBPRINT", "User") }
if (-not (Get-Command dotnet -ErrorAction SilentlyContinue)) { throw "The .NET 9 SDK is not installed." }

if (-not $SkipRust) {
    Step "Engine library (Rust, release)"
    cargo build --manifest-path "$Root\Cargo.toml" -p talyon-desktop-ffi -p talyon-ai-harness --release -j 2 @(if ($ViewOnlyBrokers) { "--features", "talyon-desktop-ffi/view-only-brokers" })
    Check "The engine library build"
}
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$Root\target" }
$dll = Join-Path $target "release\talyon_desktop_ffi.dll"
if (-not (Test-Path $dll)) { throw "No engine library at $dll. Set CARGO_TARGET_DIR to where cargo builds, or run without -SkipRust." }
New-Item -ItemType Directory -Force -Path "$PSScriptRoot\NativeBin" | Out-Null
Copy-Item -Force $dll "$PSScriptRoot\NativeBin\talyon_desktop_ffi.dll"
$mcp = Join-Path $target "release\talyon-mcp.exe"
if (Test-Path $mcp) { Copy-Item -Force $mcp "$PSScriptRoot\NativeBin\talyon-mcp.exe" }

Step "Unit tests (price axis, colours, feed parsing, window layout, chart scene)"
# With it set, the tests fail unless the library being packed refuses to trade a broker account.
$env:TALYON_EXPECT_VIEW_ONLY = if ($ViewOnlyBrokers) { "1" } else { $null }
dotnet test "$PSScriptRoot\tests\Kedge.Desktop.Tests.csproj" --nologo
Check "The unit tests"

Step "Windows app (WinUI 3, .NET 9)"
$pub = Join-Path $PSScriptRoot "publish\win-$Arch-$BrandId"
if (Test-Path $pub) { Remove-Item -Recurse -Force $pub }
# Ahead-of-time compilation is off: the app built with it crashed on start
# inside Microsoft.UI.Xaml (29 Nov 2026). Turn it back on only with a build
# that has been started and used.
dotnet publish "$PSScriptRoot\Kedge.Desktop.Windows.csproj" -c Release -r "win-$Arch" "-p:Platform=$Arch" `
    "-p:BrandId=$BrandId" "-p:BrandName=$AppName" "-p:BrandPublisher=$Publisher" "-p:AppVersion=$AppVersion" `
    "-p:BrandIconPath=$Icon" -p:PublishAot=false -p:PublishTrimmed=false -o $pub --self-contained true
Check "The Windows app build"
if ($BrandDir) {
    Copy-Item -Force (Join-Path $BrandDir "brand*.png") $pub -ErrorAction SilentlyContinue
    $doc = Get-Content (Join-Path $BrandDir "brand.json") -Raw | ConvertFrom-Json
    $doc | Add-Member -Force app_version $AppVersion
    if ($VersionCode) { $doc | Add-Member -Force app_version_code $VersionCode }
    [System.IO.File]::WriteAllText((Join-Path $pub "brand.json"), (($doc | ConvertTo-Json -Depth 8) + "`n"), (New-Object System.Text.UTF8Encoding($false)))
}
if ($ExeName -ne "KedgeDesktop") {
    # Windows looks for the resources under the program's own name.
    Move-Item -Force (Join-Path $pub "KedgeDesktop.exe") (Join-Path $pub "$ExeName.exe")
    $pri = Join-Path $pub "KedgeDesktop.pri"
    if (Test-Path $pri) { Copy-Item -Force $pri (Join-Path $pub "$ExeName.pri") }
}
$exe = Join-Path $pub "$ExeName.exe"
if (-not (Test-Path $exe)) { throw "The build reported success but there is no $exe." }
if (-not (Test-Path (Join-Path $pub "talyon_desktop_ffi.dll"))) { throw "The engine library is missing from the app folder." }
$modelsSrc = Join-Path $Root "web\public\models"
if (Test-Path $modelsSrc) {
    Copy-Item -Recurse -Force $modelsSrc (Join-Path $pub "models")
}
Get-ChildItem $pub -Filter *.pdb | Remove-Item -Force

Step "Does it start?"
$p = Start-Process -FilePath $exe -PassThru
Start-Sleep -Seconds 8
$p.Refresh()
if ($p.HasExited) { throw "The app exited within 8 seconds of starting (exit code $($p.ExitCode)). Not packaging a build that does not run." }
Write-Host "Running: '$($p.MainWindowTitle)'"
$null = $p.CloseMainWindow(); Start-Sleep -Seconds 2
if (-not $p.HasExited) { $p.Kill() }

$sign = Join-Path $PSScriptRoot "signing\sign.ps1"
if ($env:WIN_SIGN_THUMBPRINT) {
    Step "Signing the app"
    foreach ($f in "$ExeName.exe", "talyon_desktop_ffi.dll") { & $sign -Path (Join-Path $pub $f) -Description $AppName }
} else {
    Write-Host "Not signing: run signing\setup-signing.ps1 once."
}

Step "Installer (.exe, Inno Setup)"
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "C:\Program Files (x86)\Inno Setup 6\ISCC.exe", "C:\Program Files\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 is not installed." }
$base = "$ExeName-Setup-$Arch"
$extra = @("/DAppExeName=$ExeName.exe")
if ($AppIdGuid) { $extra += "/DAppIdGuid=$AppIdGuid" }
if ($Icon) { $extra += "/DSetupIcon=$Icon" }
if ($OldName -and $OldExeName -and $OldExeName -ne $ExeName) { $extra += "/DOldName=$OldName", "/DOldExeName=$OldExeName.exe" }
& $iscc @extra "/DAppName=$AppName" "/DAppPublisher=$Publisher" "/DAppPublisherURL=$PublisherUrl" "/DAppVersion=$AppVersion" `
    "/DSourceDir=$pub" "/DOutputBaseFilename=$base" "$PSScriptRoot\installer.iss" | Select-Object -Last 2
Check "Inno Setup"
$setup = Join-Path $PSScriptRoot "dist\$base.exe"
if ($env:WIN_SIGN_THUMBPRINT) { & $sign -Path $setup -Description $AppName }

Step "Installer (.msi, WiX)"
& (Join-Path $PSScriptRoot "build-msi.ps1") -SourceDir $pub -Arch $Arch -AppName $AppName -Publisher $Publisher `
    -PublisherUrl $PublisherUrl -AppVersion $AppVersion -OutputBase "$ExeName-$AppVersion-$Arch" -ExeName "$ExeName.exe" -UpgradeCode $MsiUpgradeCode

Step "Done"
Get-ChildItem (Join-Path $PSScriptRoot "dist") -Include *.exe, *.msi -Recurse |
    Select-Object Name, @{ n = "MB"; e = { [math]::Round($_.Length / 1MB, 1) } }, @{ n = "Signed by"; e = { (Get-AuthenticodeSignature $_.FullName).SignerCertificate.Subject } }
