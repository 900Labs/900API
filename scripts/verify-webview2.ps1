# Match the locked Tauri CLI's x64 NSIS cache, then compare the packaged bytes.
[CmdletBinding(DefaultParameterSetName='Prepare')]
param(
    [Parameter(Mandatory, ParameterSetName='Prepare')][switch]$Prepare,
    [Parameter(Mandatory, ParameterSetName='Verify')][string]$Installer,
    [Parameter(Mandatory, ParameterSetName='Verify')][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedHash
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows' -or
    $env:RUNNER_ARCH -ne 'X64') { throw 'Requires hosted Windows x64' }

function VerifyRuntime([string]$File) {
    if ((Get-Item -LiteralPath $File).Length -lt 100MB) { throw 'Missing standalone runtime' }
    $signature = Get-AuthenticodeSignature -LiteralPath $File
    if ($signature.Status -ne 'Valid' -or
        $signature.SignerCertificate.GetNameInfo('SimpleName', $false) -ne 'Microsoft Corporation' -or
        $signature.SignerCertificate.Subject -notmatch '(^|,\s*)O=Microsoft Corporation(,|$)') {
        throw 'Expected a valid Microsoft Corporation signature on the WebView2 runtime'
    }
    $hash = (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash
    Write-Host "PASS WebView2 Microsoft signature, signer $($signature.SignerCertificate.Thumbprint), SHA256 $hash"
    return $hash
}

if ($Prepare) {
    $source = 'https://go.microsoft.com/fwlink/?linkid=2124701'
    $uri = (Invoke-WebRequest -Method Head -Uri $source -MaximumRedirection 6).BaseResponse.RequestMessage.RequestUri
    if ($uri.AbsoluteUri -notmatch '^https://msedge\.sf\.dl\.delivery\.mp\.microsoft\.com/filestreamingservice/files/([a-f0-9-]{36})/(MicrosoftEdgeWebView2RuntimeInstallerX64\.exe)$') {
        throw 'Unexpected WebView2 download location. Review the pinned Tauri bundler before updating.'
    }
    $directory = Join-Path $env:LOCALAPPDATA "tauri\x64\$($Matches[1])"
    $runtime = Join-Path $directory $Matches[2]
    New-Item -ItemType Directory -Force -Path $directory | Out-Null
    Invoke-WebRequest -Uri $uri -OutFile $runtime -MaximumRedirection 0
    $digest = VerifyRuntime $runtime
    "WEBVIEW2_SHA256=$digest" >> $env:GITHUB_ENV
    "WebView2 x64 SHA-256 $digest" >> $env:GITHUB_STEP_SUMMARY
} else {
    $temp = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString())
    New-Item -ItemType Directory -Path $temp | Out-Null
    # Flatten the one named NSIS payload into a fresh directory without running it.
    & 7z e -aou "-o$temp" $Installer '-ir!MicrosoftEdgeWebView2RuntimeInstaller.exe' | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Cannot extract embedded runtime' }
    $files = @(Get-ChildItem -LiteralPath $temp -Force -File)
    if ($files.Count -ne 1 -or $files[0].Name -ne 'MicrosoftEdgeWebView2RuntimeInstaller.exe') {
        throw 'Expected one embedded WebView2 installer'
    }
    if ((VerifyRuntime $files[0].FullName) -ne $ExpectedHash) { throw 'Embedded WebView2 digest changed' }
    Write-Host 'PASS embedded WebView2 matches the verified download'
}
