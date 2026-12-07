# One-time, free code-signing setup for this PC.
#
# Makes a self-signed code-signing certificate in your own certificate store
# (the private key stays on this PC and cannot be exported), remembers its
# thumbprint in WIN_SIGN_THUMBPRINT so build-windows.ps1 and build-msi.ps1 sign
# automatically, and writes the public half next to the installers so someone
# who wants to trust it can.
#
# What this gives you, and what it does not:
#  - Every .exe, .dll and installer carries a signature that proves it came
#    from this certificate and has not been altered since.
#  - Windows still shows "Unknown publisher" on other people's PCs, because no
#    public authority vouches for a self-signed certificate. Removing that
#    warning needs either the Microsoft Store (which signs the MSIX package
#    itself) or a paid certificate.
param(
    [string]$Subject = "CN=Talyon (self-signed)",
    [int]$Years = 5
)
$ErrorActionPreference = "Stop"
$existing = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object { $_.Subject -eq $Subject -and $_.NotAfter -gt (Get-Date).AddDays(30) } | Select-Object -First 1
if ($existing) {
    $cert = $existing
    Write-Host "Using the certificate already on this PC, valid until $($cert.NotAfter.ToString('d MMM yyyy'))."
} else {
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $Subject -KeyAlgorithm RSA -KeyLength 3072 `
        -HashAlgorithm SHA256 -KeyExportPolicy NonExportable -CertStoreLocation Cert:\CurrentUser\My `
        -NotAfter (Get-Date).AddYears($Years)
    Write-Host "Made a new code-signing certificate, valid until $($cert.NotAfter.ToString('d MMM yyyy'))."
}
[Environment]::SetEnvironmentVariable("WIN_SIGN_THUMBPRINT", $cert.Thumbprint, "User")
$env:WIN_SIGN_THUMBPRINT = $cert.Thumbprint
$dist = Join-Path (Split-Path -Parent $PSScriptRoot) "dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$public = Join-Path $dist "signing-certificate.cer"
Export-Certificate -Cert $cert -FilePath $public | Out-Null
Write-Host "Thumbprint $($cert.Thumbprint) saved in WIN_SIGN_THUMBPRINT for your user account."
Write-Host "Public certificate: $public"
