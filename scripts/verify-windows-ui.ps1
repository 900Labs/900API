param([int]$TargetPid, [ValidateSet('first','restart')][string]$Phase)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_JOB -ne 'offline' -or $env:GITHUB_REPOSITORY -ne '900Labs/900API') {
    throw 'Only run on the disposable hosted VM'
}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$proc = Get-Process -Id $TargetPid
if ($proc.Path -notlike "$env:RUNNER_TEMP\offline-install\*.exe") { throw 'Wrong target' }
function ReadControls {
    $proc.Refresh()
    if (!$proc.MainWindowHandle) { return }
    $window = [Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
    if (!$window) { return }
    $items = $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    foreach ($item in $items) {
        try {
            $info = $item.Current
            if ($info.Name) {
                [pscustomobject]@{
                    Name = $info.Name.Trim()
                    Kind = $info.ControlType.ProgrammaticName
                    Left = $info.BoundingRectangle.Left
                    Node = $item
                }
            }
        } catch [Windows.Automation.ElementNotAvailableException] { continue }
    }
}
function FindControl([string]$pattern, [switch]$button, [switch]$last, [switch]$leftmost) {
    $end = (Get-Date).AddSeconds(25)
    do {
        $items = @(ReadControls)
        $matchesFound = @($items | Where-Object { $_.Name -match $pattern -and (!$button -or $_.Kind -eq 'ControlType.Button') })
        if ($matchesFound.Count) {
            if ($last) { return $matchesFound[-1].Node }
            if ($leftmost) { return ($matchesFound | Sort-Object Left | Select-Object -First 1).Node }
            return $matchesFound[0].Node
        }
        Start-Sleep -Milliseconds 450
    } while ((Get-Date) -lt $end)
    Write-Host "Matching stage $pattern controls=$($items.Count)"
    # Only known test labels and control types, never field values.
    $items | Where-Object Name -Match '^(Send|Save|GET|Try offline|Getting Started|Local example|Expand collection|200|REST|New request|Request actions)' |
        ForEach-Object { Write-Host "$($_.Kind) $($_.Name.Substring(0,[Math]::Min(45,$_.Name.Length)))" }
    throw "Control missing: $pattern"
}
function PressControl($element) {
    $pattern = $element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
    $pattern.Invoke()
    Start-Sleep -Milliseconds 550
}
if ($Phase -eq 'first') {
    PressControl (FindControl '^Try offline' -button)
    Write-Host 'Opened Try offline'
} else {
    $null = FindControl 'Getting Started'
    PressControl (FindControl '^Expand collection$' -button)
    $null = FindControl '^Request actions$' -button
    PressControl (FindControl '^(GET\s*)?Local example' -button -leftmost)
    Write-Host 'Reopened saved request from Getting Started'
}
if (ReadControls | Where-Object Name -Match '^200\s+OK') { throw 'Stale response before Send' }
PressControl (FindControl '^Send$' -button)
$null = FindControl '^200\s+OK'
Write-Host "PASS $Phase local response 200 OK"
if ($Phase -eq 'first') {
    PressControl (FindControl '^Save( to collection)?$' -button)
    $null = FindControl '^Save Request$'
    PressControl (FindControl '^Save$' -button -last)
    $null = FindControl 'Getting Started'
    Write-Host 'PASS saved to Getting Started'
}
