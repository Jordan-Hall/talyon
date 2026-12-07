# Sign one file with the certificate set up by setup-signing.ps1 (or any
# code-signing certificate in your store), and check the signature.
param(
    [Parameter(Mandatory)][string]$Path,
    [string]$Thumbprint = $env:WIN_SIGN_THUMBPRINT,
    [string]$Description = "Talyon",
    [string]$TimestampUrl = "http://timestamp.digicert.com"
)
$ErrorActionPreference = "Stop"
if (-not $Thumbprint) { throw "No certificate. Run setup-signing.ps1 first." }
$signtool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
if (-not $signtool) { throw "signtool.exe was not found. Install the Windows SDK." }
Write-Host "==> Signing $Path"
& $signtool sign /fd SHA256 /tr $TimestampUrl /td SHA256 /sha1 $Thumbprint /d $Description $Path
if ($LASTEXITCODE -ne 0) { throw "Signing failed." }
$sig = Get-AuthenticodeSignature -LiteralPath $Path
Write-Host "Signed by $($sig.SignerCertificate.Subject); timestamped: $([bool]$sig.TimeStamperCertificate); Windows says: $($sig.Status)"
