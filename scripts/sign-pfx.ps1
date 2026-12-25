param(
    [Parameter(Mandatory = $true)]
    [string]$FilePath,
    [string]$PfxPath = $env:AETHER_SIGN_PFX_PATH,
    [string]$SignToolPath = $env:AETHER_SIGNTOOL_PATH,
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($SignToolPath)) {
    $detected = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending |
        Select-Object -First 1
    if (-not $detected) {
        $cmd = Get-Command signtool -ErrorAction SilentlyContinue
        if ($cmd) { $detected = Get-Item $cmd.Source }
    }
    if (-not $detected) {
        throw "signtool.exe not found while signing $FilePath"
    }
    $SignToolPath = $detected.FullName
}

if ([string]::IsNullOrWhiteSpace($PfxPath) -or -not (Test-Path -LiteralPath $PfxPath)) {
    throw "PFX file not found: $PfxPath"
}
if (-not (Test-Path -LiteralPath $FilePath)) {
    throw "Target executable not found for signing: $FilePath"
}

$signArgs = @(
    'sign',
    '/fd', 'SHA256',
    '/tr', $TimestampUrl,
    '/td', 'SHA256',
    '/f', $PfxPath
)
if (-not [string]::IsNullOrEmpty($env:WINDOWS_SIGN_PASSWORD)) {
    $signArgs += @('/p', $env:WINDOWS_SIGN_PASSWORD)
}
$signArgs += $FilePath

& $SignToolPath @signArgs
if ($LASTEXITCODE -ne 0) {
    throw "signtool failed for $FilePath with exit code $LASTEXITCODE"
}
