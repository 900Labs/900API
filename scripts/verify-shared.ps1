param([int]$AppPid)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows' -or
    $env:GITHUB_REF -ne 'refs/heads/codex/preflight-0.4.0' -or
    $env:GITHUB_REPOSITORY -ne '900Labs/900API') { throw 'Requires disposable hosted Windows preflight' }

# Seed one intentionally saved local request and use the exact candidate's UI helpers.
. ./source/scripts/verify-windows-ui.ps1 -TargetPid $AppPid -Phase first
function ClickButton([string]$name) {
    PressControl (FindControl $name -button -leftmost)
}
function SuiteUrl([string]$expected) {
    $win = [Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
    $edits = $win.FindAll([Windows.Automation.TreeScope]::Descendants,
        [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Edit))
    foreach ($edit in $edits) {
        $value = $null
        if ($edit.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern, [ref]$value) -and $value.Current.Value -eq $expected) {
            return $value
        }
    }
    throw "Expected a single suite URL field (controls $($edits.Count))"
}
function ChangeUrl([string]$expected, [string]$newValue) {
    $field = SuiteUrl $expected
    $field.SetValue($newValue)
    Start-Sleep -Milliseconds 450
    $null = SuiteUrl $newValue
}
function AcceptRequest([string]$path) {
    $task = $listener.AcceptTcpClientAsync()
    if (!$task.Wait(8000)) { throw "Missing $path" }
    $client = $task.Result
    $stream = $client.GetStream()
    $stream.ReadTimeout = 4000
    $reader = [IO.StreamReader]::new($stream,[Text.Encoding]::ASCII,$false,1024,$true)
    if ($reader.ReadLine() -notlike "GET $path HTTP/*") { throw 'Wrong request order' }
    while ($reader.ReadLine()) {}
    $reader.Dispose()
    return $client
}

# Only interact with the native dialog belonging to the test process.
$body = FindControl '^Body$' -button
PressControl $body
$binary = FindControl '^binary$'
$toggle = $null
if ($binary.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
    $toggle.Toggle()
    Start-Sleep -Milliseconds 600
} else { PressControl $binary }
$fixture = Join-Path $env:USERPROFILE 'attachment-check.bin'
[IO.File]::WriteAllBytes($fixture,[byte[]]@(0,128,255,37))
$ownerWindow = $proc.MainWindowHandle
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class TestWindow {
    [DllImport("user32.dll")] public static extern IntPtr GetLastActivePopup(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd, uint flag);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
}
'@
ClickButton '^Add file$'
Add-Type -AssemblyName System.Windows.Forms
$dialog = [TestWindow]::GetLastActivePopup($ownerWindow)
function ConfirmFileDialog {
    if (!$dialog -or $dialog -eq $ownerWindow -or [TestWindow]::GetForegroundWindow() -ne $dialog) { throw 'Test popup is not in front' }
    $appOwner = [uint32]0
    $null = [TestWindow]::GetWindowThreadProcessId($dialog,[ref]$appOwner)
    if ($appOwner -ne $proc.Id -and [TestWindow]::GetAncestor($dialog,3) -ne $ownerWindow) { throw 'Dialog owner mismatch' }
    $win = [Windows.Automation.AutomationElement]::FromHandle($dialog)
    if ($win.Current.ClassName -ne '#32770') { throw 'Expected dialog window' }
    $searchBox = $win.FindFirst([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::AutomationIdProperty,'SearchEditBox'))
    if (!$searchBox) { throw 'Expected a file chooser' }
}
Start-Sleep -Seconds 2
$dialog = [TestWindow]::GetLastActivePopup($ownerWindow)
if ($fixture -notmatch '^[A-Za-z]:\\[A-Za-z0-9._\\ -]+$') { throw 'Unexpected test path' }
foreach ($key in @('%n','^a',$fixture,'{ENTER}')) {
    ConfirmFileDialog
    [System.Windows.Forms.SendKeys]::SendWait($key)
    Start-Sleep -Milliseconds 350
}
$null = FindControl 'attachment-check.bin'
Write-Host 'PASS native chooser selected a synthetic attachment'
Start-Sleep 2
$exe = $proc.Path
if (!$proc.CloseMainWindow() -or !$proc.WaitForExit(12000)) { throw 'Could not close the first process' }
Start-Sleep 2
$proc = Start-Process -FilePath $exe -PassThru
try {
    Start-Sleep 8
    ClickButton '^Body$'
    $null = FindControl 'File needs reattachment'
    if (ReadControls | Where-Object Name -Match 'attachment-check.bin') { throw 'Old filename restored' }
    ClickButton '^Send$'
    $null = FindControl 'Reattach every file'
    Write-Host 'PASS fresh process restored only the placeholder and refused Send until reattachment'

    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
    $listener.Start()
    try {
        $base = "http://127.0.0.1:$($listener.LocalEndpoint.Port)"
        $sample = 'https://jsonplaceholder.typicode.com/posts/1'
        ClickButton '^Settings$'
        ClickButton '^Turn on shared-computer mode$'
        ClickButton '^Turn on and reset$'
        $null = FindControl 'Shared-computer mode on'
        ClickButton '^Tests$'
        $null = FindControl '^Run All$'
        ChangeUrl $sample "$base/first"
        ClickButton '^Add suite$'
        ChangeUrl 'https://api.example.com/endpoint' "$base/second"
        ClickButton '^GET /posts/1'
        $null = SuiteUrl "$base/first"
        ClickButton '^New Test Suite'
        $null = SuiteUrl "$base/second"
        Write-Host 'PASS both request destinations confirmed on loopback'
        ClickButton '^Run All$'
        $held = AcceptRequest '/first'
        ClickButton '^Settings$'
        ClickButton '^Clear session$'
        ClickButton '^Clear session and history$'
        $null = FindControl 'Shared-computer mode on'
        Start-Sleep 2
        $held.ReceiveTimeout = 4000
        try { $closed = $held.GetStream().ReadByte() -eq -1 }
        catch [IO.IOException] {
            $closed = $_.Exception.InnerException.SocketErrorCode -eq [Net.Sockets.SocketError]::ConnectionReset
        }
        $held.Close()
        if (!$closed -or $listener.Pending()) { throw 'Held connection or queue survived reset' }
        Write-Host 'PASS reset closed the held connection and the queued suite never started'
        ClickButton '^Tests$'
        $null = FindControl '^Run All$'
        ChangeUrl $sample "$base/fresh"
        ClickButton '^Run All$'
        $fresh = AcceptRequest '/fresh'
        $reply = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Length: 12`r`nContent-Type: application/json`r`nConnection: close`r`n`r`n{`"userId`":1}")
        $fresh.GetStream().Write($reply,0,$reply.Length)
        $fresh.Close()
        Start-Sleep 2
        if ($listener.Pending()) { throw 'Unexpected late suite' }
        Write-Host 'PASS a new suite can run after reset'
    } finally {
        $listener.Stop()
    }
    if (!$proc.CloseMainWindow() -or !$proc.WaitForExit(12000)) { throw 'Could not close restarted app' }
} finally {
    if (!$proc.HasExited) { $proc.Kill() }
}
