# Single-use test for the pinned preflight build on a fresh hosted runner only.
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows' -or
    $env:RUNNER_ARCH -ne 'X64' -or $env:GITHUB_REPOSITORY -ne '900Labs/900API' -or
    $env:GITHUB_REF -ne 'refs/heads/codex/preflight-0.4.0' -or $env:GITHUB_ACTIONS -ne 'true') {
    throw 'Requires disposable hosted Windows x64 preflight job'
}
Get-CimInstance Win32_OperatingSystem | Format-List Caption,Version,BuildNumber,OSArchitecture
$setup = (Get-Item 'package/900API_0.4.0_x64-offline-setup.exe').FullName
$sha = (Get-FileHash $setup -Algorithm SHA256).Hash
if ($sha -ne '178394d28c62795e0bae812bba0a2a3dac05768ac8977cec1d0484cd30c110f5') {
    throw 'Wrong installer digest'
}
Write-Host "PASS offline setup SHA256 $sha"
$target = Join-Path $env:RUNNER_TEMP 'offline-install'
$dbPath = Join-Path $env:APPDATA 'com.ninelabs.api900/900api.db'
if ((Test-Path $target) -or (Test-Path $dbPath)) { throw 'Expected an empty profile' }

$client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$machine = "HKLM:\SOFTWARE\WOW6432Node\$client"
$user = "HKCU:\Software\$client"
function RuntimeVersion($key) {
    $pv = Get-ItemPropertyValue -Path $key -Name pv -ErrorAction SilentlyContinue
    if ($pv -and [version]$pv -gt [version]'0.0.0.0') { return [version]$pv }
}
function RuntimeFiles {
    foreach ($root in @(${env:ProgramFiles(x86)}, $env:ProgramFiles, $env:LOCALAPPDATA)) {
        Get-Item "$root\Microsoft\EdgeWebView\Application\*\msedgewebview2.exe" -ErrorAction SilentlyContinue
    }
}
function RunInstaller($file, $options, $limit) {
    $proc = Start-Process -FilePath $file -ArgumentList $options -PassThru
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (!$proc.WaitForExit(15000)) {
        $children = Get-Process -Name 'MicrosoftEdgeWebView2RuntimeInstaller*','MicrosoftEdgeUpdate*','setup' -ErrorAction SilentlyContinue
        Write-Host "Elapsed $($timer.Elapsed.Seconds + 60 * $timer.Elapsed.Minutes)s, setup UI $($proc.MainWindowTitle), children $($children.Name), engines $(@(RuntimeFiles).Count)"
        if ($timer.ElapsedMilliseconds -ge $limit) { throw 'Installer timeout' }
    }
    Write-Host "Exit code $($proc.ExitCode)"
    if ($file -eq $uninstaller -and $proc.ExitCode -eq 19) { return } # Chromium UNINSTALL_SUCCESSFUL
    if ($proc.ExitCode -ne 0) { throw 'Installer failure' }
}
Write-Host "Initial runtime machine=$(RuntimeVersion $machine) user=$(RuntimeVersion $user) engines=$(@(RuntimeFiles).Count)"
$pv = RuntimeVersion $machine
if ($pv) {
    $uninstaller = "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application\$pv\Installer\setup.exe"
    if ((Get-AuthenticodeSignature $uninstaller).Status -ne 'Valid') { throw 'Unsigned WebView2 setup' }
    Write-Host 'Removing preinstalled WebView2 via its own setup in this disposable VM'
    RunInstaller $uninstaller '--uninstall --msedgewebview --system-level --force-uninstall' 60000
    Start-Sleep 3
}
function RequireAbsent {
    if ((RuntimeVersion $machine) -or (RuntimeVersion $user) -or @(RuntimeFiles).Count -or
        (Get-Process msedgewebview2 -ErrorAction SilentlyContinue)) { throw 'WebView2 is still present' }
    Write-Host 'PASS no machine or user runtime, no installed WebView2 engines or running processes'
}
RequireAbsent

$probe = [Net.Dns]::GetHostAddresses('github.com') | Where-Object AddressFamily -eq InterNetwork | Select-Object -First 1
function Connected {
    $tcp = [Net.Sockets.TcpClient]::new()
    try { return $tcp.ConnectAsync($probe, 443).Wait(3000) -and $tcp.Connected }
    catch { return $false }
    finally { $tcp.Dispose() }
}
function RequireOffline {
    if ((Connected) -or (Get-NetFirewallProfile -PolicyStore ActiveStore | Where-Object {
        $_.Enabled -ne 'True' -or $_.DefaultOutboundAction -ne 'Block'
    })) { throw 'Outbound isolation not established' }
    $extra = Get-NetFirewallRule -PolicyStore ActiveStore -Direction Outbound -Enabled True -Action Allow |
        Where-Object { $_.Name -notlike "$rule-*" }
    if ($extra) { throw 'Unexpected outbound permission during the offline check' }
    Write-Host 'PASS external HTTPS blocked, only CI management and the DNS service exempt'
}
if (!(Connected)) { throw 'Cannot establish baseline HTTPS connection' }
$rule = "OfflineSmoke-$([guid]::NewGuid())"
$managers = @(Get-Process -Name Runner.Worker,Runner.Listener -ErrorAction SilentlyContinue |
    Select-Object -ExpandProperty Path -Unique)
if (!$managers.Count -or ($managers | Where-Object { !(Test-Path $_) })) { throw 'Runner process missing' }
$profiles = Get-NetFirewallProfile
$prior = @(Get-NetFirewallRule -Direction Outbound -Enabled True -Action Allow)
try {
    # Keep only runner management reachable while denying egress to setup,
    # Edge Update, the installed app, WebView2, and other VM applications.
    $i = 0
    foreach ($program in $managers) {
        $i++
        New-NetFirewallRule -Name "$rule-$i" -DisplayName "$rule-$i" -Direction Outbound -Action Allow -Profile Any -Program $program -Protocol TCP -RemotePort 443 | Out-Null
    }
    foreach ($protocol in @('TCP','UDP')) {
        New-NetFirewallRule -Name "$rule-$protocol" -DisplayName "$rule-$protocol" -Direction Outbound -Action Allow -Profile Any -Service Dnscache -Protocol $protocol -RemotePort 53 | Out-Null
    }
    Set-NetFirewallProfile -Profile Domain,Private,Public -Enabled True -DefaultOutboundAction Block
    $prior | Disable-NetFirewallRule | Out-Null
    Start-Sleep 1
    RequireOffline
    RequireAbsent
    Write-Host 'Starting offline NSIS setup'
    RunInstaller $setup "/S /D=$target" 240000
    RequireOffline
    $pv = (RuntimeVersion $machine), (RuntimeVersion $user) | Where-Object { $_ }
    if (!$pv -or !@(RuntimeFiles).Count) { throw 'Setup did not install WebView2' }
    Write-Host "PASS installed WebView2 $pv"
    $bins = @(Get-ChildItem $target -Recurse -File | Where-Object Name -in @('api900.exe','900API.exe'))
    if ($bins.Count -ne 1) { throw "Expected one executable, found $($bins.Count)" }
    $exe = $bins[0]
    if ($exe.VersionInfo.ProductVersion -notmatch '^0\.4\.0(\D|$)') { throw 'Wrong app version' }
    Write-Host "PASS installed $($exe.Name) $($exe.VersionInfo.ProductVersion)"
    foreach ($phase in @('first','restart')) {
        RequireOffline
        $port = if ($phase -eq 'first') { 9311 } else { 9312 }
        $start = [Diagnostics.ProcessStartInfo]::new($exe.FullName)
        $start.UseShellExecute = $false
        $start.Environment['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = "--force-renderer-accessibility --remote-debugging-port=$port"
        $app = [Diagnostics.Process]::Start($start)
        try {
            Write-Host "$phase native PID $($app.Id)"
            Start-Sleep 8
            $wv = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'")
            $portConfigured = @($wv | Where-Object { $_.CommandLine -match "--remote-debugging-port=$port" }).Count
            Write-Host "Runtime processes $($wv.Count), debugging port configured on $portConfigured"
            if ($portConfigured -and (Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)) {
                node scripts/verify-webview.cjs $phase $port
            } else {
                Write-Host 'Testing through native Windows UI Automation'
                powershell.exe -NoProfile -NonInteractive -STA -File scripts/verify-windows-ui.ps1 -TargetPid $app.Id -Phase $phase
            }
            if ($LASTEXITCODE -ne 0) {
                $app.Refresh()
                Write-Host "Exited=$($app.HasExited) ExitCode=$($app.ExitCode) Window=$($app.MainWindowHandle) DB=$(Test-Path $dbPath)"
                $wv = @(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue)
                $listener = @(Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)
                Write-Host "WebView2 processes=$($wv.Count), listeners=$($listener.Count)"
                throw "WebView check failed during $phase"
            }
            $app.Refresh()
            if (!$app.CloseMainWindow() -or !$app.WaitForExit(12000)) { throw 'Could not exit normally' }
        } finally {
            if (!$app.HasExited) { $app.Kill() }
        }
        RequireOffline
        Start-Sleep 1
    }
    @'
import pathlib, sqlite3, sys
url = "900api://local-example/hello"
with sqlite3.connect(pathlib.Path(sys.argv[1]).as_uri() + "?mode=ro", uri=True) as db:
    assert db.execute("pragma integrity_check").fetchall() == [("ok",)]
    assert db.execute("select c.name,r.name,r.url from collections c join requests r on c.id=r.collection_id").fetchall() == [("Getting Started","Local example",url)]
    assert db.execute("select url,status from history").fetchall() == [(url,200),(url,200)]
print("PASS SQLite integrity, saved local request and exactly two 200 responses")
'@ | python - $dbPath
    if ($LASTEXITCODE -ne 0) { throw 'Persistence check failed' }
    RequireOffline
} finally {
    $prior | Enable-NetFirewallRule | Out-Null
    foreach ($profile in $profiles) {
        Set-NetFirewallProfile -Profile $profile.Name -DefaultOutboundAction $profile.DefaultOutboundAction
    }
    Get-NetFirewallRule -Name "$rule-*" -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    if (!(Connected)) { throw 'Connectivity not restored' }
    Write-Host 'PASS temporary outbound restrictions removed and connectivity restored'
}
