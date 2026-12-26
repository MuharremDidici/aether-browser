param(
    [Parameter(Mandatory = $true)]
    [string]$FilePath,
    [string]$DlibPath = $env:AETHER_AZURE_DLIB_PATH,
    [string]$MetadataPath = $env:AETHER_AZURE_METADATA_PATH,
    [string]$SignToolPath = $env:AETHER_SIGNTOOL_PATH,
    # Microsoft ACS RFC 3161 TSA officially serves port 80 HTTP; custom HTTPS TSA URLs are supported.
    [string]$TimestampUrl = 'http://timestamp.acs.microsoft.com'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Test-MicrosoftAuthenticode {
    param([Parameter(Mandatory = $true)][string]$Path, [Parameter(Mandatory = $true)][string]$Label)
    $sig = Get-AuthenticodeSignature -LiteralPath $Path
    $signerSubject = if ($sig.SignerCertificate) { $sig.SignerCertificate.Subject } else { '<none>' }
    if ($sig.Status -ne 'Valid' -or -not $sig.SignerCertificate -or $signerSubject -notmatch '(^|, )CN=Microsoft Corporation(, |$)' -or $signerSubject -notmatch '(^|, )O=Microsoft Corporation(, |$)') {
        throw "Refusing to use $Label with invalid Authenticode signature (status=$($sig.Status), signer=$signerSubject): $Path"
    }
}

# Prefer verified full Windows Kits SDK path; Authenticode-check any PATH fallback or explicit override.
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
if (-not (Test-Path -LiteralPath $SignToolPath)) {
    throw "signtool.exe not found: $SignToolPath"
}
Test-MicrosoftAuthenticode -Path $SignToolPath -Label 'signtool.exe'

$tsUri = $null
if (-not [Uri]::TryCreate($TimestampUrl, [UriKind]::Absolute, [ref]$tsUri) -or (
    $tsUri.Scheme -ne 'https' -and
    $TimestampUrl -ne 'http://timestamp.acs.microsoft.com' -and
    $TimestampUrl -ne 'http://timestamp.digicert.com'
)) {
    throw "Refusing unsupported RFC 3161 timestamp URL (use https:// or vendor HTTP TSA): $TimestampUrl"
}

if ([string]::IsNullOrWhiteSpace($DlibPath) -or -not (Test-Path -LiteralPath $DlibPath)) {
    throw "Azure.CodeSigning.Dlib.dll not found: $DlibPath"
}
Test-MicrosoftAuthenticode -Path $DlibPath -Label 'Azure.CodeSigning.Dlib.dll'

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
