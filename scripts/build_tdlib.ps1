param(
    [Parameter(Mandatory=$true)][string]$SourceDir,
    [Parameter(Mandatory=$true)][string]$BuildDir,
    [Parameter(Mandatory=$true)][string]$OpenSslRoot,
    [Parameter(Mandatory=$true)][string]$GperfExecutable,
    [ValidateRange(1,8)][int]$Jobs = 2,
    [string]$CCompiler = 'gcc',
    [string]$CxxCompiler = 'g++'
)
$ErrorActionPreference = 'Stop'
$pinnedRevision = 'd1085f9cebc5a62379991ae1652673954f229c1f'
$sourcePath = (Resolve-Path -LiteralPath $SourceDir).Path
$buildPath = [System.IO.Path]::GetFullPath($BuildDir)
$opensslPath = (Resolve-Path -LiteralPath $OpenSslRoot).Path
$gperfPath = (Resolve-Path -LiteralPath $GperfExecutable).Path
$revision = (& git -C $sourcePath rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or $revision -ne $pinnedRevision) {
    throw "Use the reviewed official TDLib revision $pinnedRevision. This script does not switch or modify a checkout."
}
if ($buildPath -eq $sourcePath) { throw 'Use a separate build directory.' }
$c = (Get-Command $CCompiler -ErrorAction Stop).Source
$cxx = (Get-Command $CxxCompiler -ErrorAction Stop).Source
& cmake -S $sourcePath -B $buildPath -G Ninja '-DCMAKE_BUILD_TYPE=Release' "-DCMAKE_C_COMPILER=$c" "-DCMAKE_CXX_COMPILER=$cxx" "-DOPENSSL_ROOT_DIR=$opensslPath" "-DGPERF_EXECUTABLE=$gperfPath" '-DTDUTILS_MIME_TYPE=ON'
if ($LASTEXITCODE -ne 0) { throw 'TDLib configuration failed.' }
& cmake --build $buildPath --target tdjson -j $Jobs
if ($LASTEXITCODE -ne 0) { throw 'TDLib compilation failed.' }
$libraries = Get-ChildItem -LiteralPath $buildPath -File | Where-Object { $_.Name -match '^(lib)?tdjson.*\.(dll|so|dylib)$' }
if (-not $libraries) { throw 'Build finished but the native library was not found at the build root.' }
$manifest = [ordered]@{
    source = 'https://github.com/tdlib/td'
    revision = $revision
    libraries = @($libraries | ForEach-Object { @{ name=$_.Name; sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash } })
    connected = $false
}
$manifest | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $buildPath 'native-library-manifest.json') -Encoding utf8
Write-Output 'Native library built. No TDLib client was created and no account was connected.'
$libraries | Select-Object FullName,Length
