<#
.SYNOPSIS
One-time initial crates.io publish for the 5 new open-source Talyon crates.
crates.io Trusted Publishing requires brand-new crates to be created once with a personal API token.
After running this script once (and adding GitHub Actions Trusted Publishing on crates.io for each crate),
.github/workflows/release-sdk.yml (release-plz) automates all future releases.

.USAGE
  $env:CARGO_REGISTRY_TOKEN = "cio..."
  .\tools\publish_new_crates.ps1
#>
param(
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"
$phase1 = @("talyon-ai", "talyon-otel", "talyon-chart-gpu", "talyon-ai-harness")
$phase2 = @("talyon-computer")

foreach ($crate in $phase1) {
    Write-Host "=== Publishing $crate ===" -ForegroundColor Cyan
    if ($DryRun) {
        cargo publish -p $crate --dry-run
    } else {
        cargo publish -p $crate
    }
    if ($LASTEXITCODE -ne 0) { throw "Failed to publish $crate" }
}

if (-not $DryRun) {
    Write-Host "Waiting 20s for crates.io index propagation before publishing talyon-computer..." -ForegroundColor Yellow
    Start-Sleep -Seconds 20
}

foreach ($crate in $phase2) {
    Write-Host "=== Publishing $crate ===" -ForegroundColor Cyan
    if ($DryRun) {
        cargo publish -p $crate --dry-run --no-verify
    } else {
        cargo publish -p $crate
    }
    if ($LASTEXITCODE -ne 0) { throw "Failed to publish $crate" }
}

Write-Host "All 5 new open-source crates published cleanly!" -ForegroundColor Green
