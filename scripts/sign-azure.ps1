param(
    [Parameter(Mandatory = $true)]
    [string]$FilePath,
    [string]$DlibPath = $env:AETHER_AZURE_DLIB_PATH,
    [string]$MetadataPath = $env:AETHER_AZURE_METADATA_PATH,
    [string]$SignToolPath = $env:AETHER_SIGNTOOL_PATH,
    [string]$TimestampUrl = 'http://timestamp.acs.microsoft.com'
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
        throw "signtool.exe not found while Azure-signing $FilePath"
    }
    $SignToolPath = $detected.FullName
}

if ([string]::IsNullOrWhiteSpace($DlibPath) -or -not (Test-Path -LiteralPath $DlibPath)) {
    throw "Azure.CodeSigning.Dlib.dll not found: $DlibPath"
}
if ([string]::IsNullOrWhiteSpace($MetadataPath) -or -not (Test-Path -LiteralPath $MetadataPath)) {
    throw "Azure Trusted Signing metadata JSON not found: $MetadataPath"
}
if (-not (Test-Path -LiteralPath $FilePath)) {
    throw "Target executable not found for Azure signing: $FilePath"
}

$signArgs = @(
    'sign',
    '/v',
    '/fd', 'SHA256',
    '/tr', $TimestampUrl,
    '/td', 'SHA256',
    '/dlib', $DlibPath,
    '/dmdf', $MetadataPath,
    $FilePath
)

& $SignToolPath @signArgs
if ($LASTEXITCODE -ne 0) {
    throw "Azure Trusted Signing signtool failed for $FilePath with exit code $LASTEXITCODE"
}
