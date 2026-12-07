$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
$Py = Join-Path $Root ".venv\Scripts\python.exe"
if (-not (Test-Path $Py)) {
    throw "Missing .venv. Run scripts\bootstrap_dual_windows.ps1 first."
}
if (-not (Test-Path "harness.env")) {
    throw "Missing harness.env. Copy harness.env.example and configure the MT5 account first."
}
& $Py -m src.dual_desk
exit $LASTEXITCODE
