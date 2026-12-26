param(
    [Parameter(Mandatory = $true)]
    [string]$FilePath,
    [string]$PfxPath = $env:AETHER_SIGN_PFX_PATH,
    [string]$SignToolPath = $env:AETHER_SIGNTOOL_PATH,
    # DigiCert RFC 3161 TSA officially serves port 80 HTTP; custom HTTPS TSA URLs are supported.
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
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
        throw "signtool.exe not found while signing $FilePath"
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
    $TimestampUrl -ne 'http://timestamp.digicert.com' -and
    $TimestampUrl -ne 'http://timestamp.acs.microsoft.com'
)) {
    throw "Refusing unsupported RFC 3161 timestamp URL (use https:// or vendor HTTP TSA): $TimestampUrl"
}

if ([string]::IsNullOrWhiteSpace($PfxPath) -or -not (Test-Path -LiteralPath $PfxPath)) {
    throw "PFX file not found: $PfxPath"
}
if (-not (Test-Path -LiteralPath $FilePath)) {
    throw "Target executable not found for signing: $FilePath"
}

$preExisting = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
foreach ($c in (Get-ChildItem Cert:\CurrentUser\My -ErrorAction SilentlyContinue)) {
    [void]$preExisting.Add($c.Thumbprint)
}

$importedCerts = @()
$securePassword = $null
try {
    $importParams = @{
        FilePath          = $PfxPath
        CertStoreLocation = 'Cert:\CurrentUser\My'
    }
    if (-not [string]::IsNullOrEmpty($env:WINDOWS_SIGN_PASSWORD)) {
        $securePassword = ConvertTo-SecureString -String $env:WINDOWS_SIGN_PASSWORD -AsPlainText -Force
        $importParams.Password = $securePassword
    }
    $importedCerts = @(Import-PfxCertificate @importParams)
    $leafCert = $importedCerts | Where-Object { $_.HasPrivateKey } | Select-Object -First 1
    if (-not $leafCert) {
        throw "No signing certificate with private key found in PFX: $PfxPath"
    }

    # Sign by SHA-1 thumbprint from CurrentUser\My so the PFX password is never exposed on the signtool CLI.
    $signArgs = @(
        'sign',
        '/fd', 'SHA256',
        '/tr', $TimestampUrl,
        '/td', 'SHA256',
        '/sha1', $leafCert.Thumbprint,
        $FilePath
    )

    & $SignToolPath @signArgs
    if ($LASTEXITCODE -ne 0) {
        throw "signtool failed for $FilePath with exit code $LASTEXITCODE"
    }
} finally {
    if ($null -ne $securePassword) {
        $securePassword.Dispose()
    }
    foreach ($cert in $importedCerts) {
        if (-not [string]::IsNullOrWhiteSpace($cert.Thumbprint) -and -not $preExisting.Contains($cert.Thumbprint)) {
            Remove-Item -LiteralPath "Cert:\CurrentUser\My\$($cert.Thumbprint)" -DeleteKey -Force -ErrorAction SilentlyContinue
        }
    }
}
