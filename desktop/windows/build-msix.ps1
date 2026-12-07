# Build the MSIX package for the Microsoft Store from the published app folder
# (build-all.ps1 makes it). The Store signs the package itself, which is the
# free way to a Windows install with no "unknown publisher" warning.
#
# For the Store: pass the three values Partner Center shows under
# "Product identity" for the reserved app name, and upload the .msix unsigned.
#
#   pwsh desktop\windows\build-msix.ps1 -SourceDir desktop\windows\publish\win-x64-kedge `
#       -IdentityName "12345Publisher.Talyon" -Publisher "CN=XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX" `
#       -PublisherDisplayName "Your name as registered"
#
# To try the package on this PC before a Store account exists: pass -TestSign.
# It uses the self-signed certificate from signing\setup-signing.ps1 as the
# publisher; Windows installs it only where that certificate is trusted.
param(
    [Parameter(Mandatory)][string]$SourceDir,
    [string]$Arch = "x64",
    [string]$AppVersion = "1.0.2",
    [string]$DisplayName = "Talyon",
    [string]$Description = "Charts, trading and practice desk, connected directly to your broker.",
    [string]$ExeName = "KedgeDesktop.exe",
    [string]$IdentityName = "Talyon.Desktop",
    [string]$Publisher = "",
    [string]$PublisherDisplayName = "Talyon",
    [string]$Icon = "",
    [switch]$TestSign
)
$ErrorActionPreference = "Stop"
$SourceDir = (Resolve-Path -LiteralPath $SourceDir).Path
if (-not (Test-Path (Join-Path $SourceDir $ExeName))) { throw "No $ExeName in $SourceDir. Run build-all.ps1 first." }
if (-not ($AppVersion -match '^\d+\.\d+\.\d+$')) { throw "AppVersion must be three numbers like 1.0.2." }

$thumb = if ($env:WIN_SIGN_THUMBPRINT) { $env:WIN_SIGN_THUMBPRINT } else { [Environment]::GetEnvironmentVariable("WIN_SIGN_THUMBPRINT", "User") }
if ($TestSign) {
    if (-not $thumb) { throw "-TestSign needs the certificate from signing\setup-signing.ps1." }
    $Publisher = (Get-ChildItem "Cert:\CurrentUser\My\$thumb").Subject
}
if (-not $Publisher) { throw "Pass -Publisher with the value from Partner Center (Product identity), or use -TestSign to try it locally." }

$kit = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
if (-not $kit) { throw "makeappx.exe was not found. Install the Windows SDK." }

$stage = Join-Path $env:TEMP ("tfg-msix-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $stage | Out-Null
try {
    Copy-Item -Recurse -Force (Join-Path $SourceDir "*") $stage
    Get-ChildItem $stage -Recurse -Filter *.pdb | Remove-Item -Force

    # Store and Start menu logos, drawn from the app icon.
    $assets = Join-Path $stage "Assets"
    New-Item -ItemType Directory -Force -Path $assets | Out-Null
    if (-not $Icon) { $Icon = Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) "deploy\windows\trading-field-guide.ico" }
    if (-not (Test-Path $Icon)) { throw "No icon at $Icon. Pass -Icon with a .ico or .png." }
    Add-Type -AssemblyName System.Drawing
    $src = if ($Icon -like "*.ico") { (New-Object System.Drawing.Icon $Icon, 256, 256).ToBitmap() } else { [System.Drawing.Image]::FromFile($Icon) }
    foreach ($logo in @(@("StoreLogo.png", 50), @("Square44x44Logo.png", 44), @("Square150x150Logo.png", 150))) {
        $bmp = New-Object System.Drawing.Bitmap $logo[1], $logo[1]
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.DrawImage($src, 0, 0, $logo[1], $logo[1])
        $g.Dispose()
        $bmp.Save((Join-Path $assets $logo[0]), [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
    }
    $src.Dispose()

    $manifest = Get-Content (Join-Path $PSScriptRoot "msix\AppxManifest.template.xml") -Raw
    $values = @{
        IdentityName = $IdentityName; Publisher = $Publisher; Version = "$AppVersion.0"; Arch = $Arch
        DisplayName = $DisplayName; PublisherDisplayName = $PublisherDisplayName; ExeName = $ExeName; Description = $Description
    }
    foreach ($k in $values.Keys) { $manifest = $manifest.Replace("{{$k}}", [System.Security.SecurityElement]::Escape($values[$k])) }
    Set-Content -LiteralPath (Join-Path $stage "AppxManifest.xml") -Value $manifest -Encoding UTF8

    $dist = Join-Path $PSScriptRoot "dist"
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    $msix = Join-Path $dist ("Talyon-$AppVersion-$Arch" + $(if ($TestSign) { "-test" } else { "" }) + ".msix")
    if (Test-Path $msix) { Remove-Item -Force $msix }
    Write-Host "==> Packing $msix"
    & $kit pack /d $stage /p $msix /o | Select-Object -Last 2
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $msix)) { throw "makeappx did not produce the package." }

    if ($TestSign) {
        & (Join-Path $PSScriptRoot "signing\sign.ps1") -Path $msix -Thumbprint $thumb -Description $DisplayName
    } else {
        Write-Host "Left unsigned on purpose: upload it to Partner Center and the Store signs it."
    }
    Get-Item $msix | Select-Object Name, @{ n = "MB"; e = { [math]::Round($_.Length / 1MB, 1) } }
} finally {
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
}
