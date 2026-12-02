[CmdletBinding()]
param(
    [Parameter(Mandatory)] [ValidateSet('msi', 'nsis')] [string] $Kind,
    [Parameter(Mandatory)] [string] $Candidate,
    [Parameter(Mandatory)] [string] $Baseline
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Run this harness on a disposable GitHub-hosted Windows runner.'
}
foreach ($installer in @($Candidate, $Baseline)) {
    if (-not [IO.Path]::IsPathFullyQualified($installer) -or -not (Test-Path -LiteralPath $installer -PathType Leaf)) {
        throw "Expected a staged installer at an absolute path: $installer"
    }
}

$profile = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'com.ninelabs.api900'
$database = Join-Path $profile '900api.db'
if (Test-Path -LiteralPath $profile) {
    throw "App profile already exists: $profile"
}

$work = Join-Path $env:RUNNER_TEMP ("900api-" + $Kind + '-' + [guid]::NewGuid())
New-Item -Path $work -ItemType Directory | Out-Null
$fixture = Join-Path $work 'fixture.py'
$snapshot = Join-Path $work 'workspace.json'
$msiexec = Join-Path $env:SystemRoot 'System32\msiexec.exe'
$python = (Get-Command python.exe -CommandType Application | Select-Object -First 1).Source

@'
import json
from pathlib import Path
import sqlite3
import sys

phase, database, snapshot = sys.argv[1:]
db_uri = Path(database).resolve().as_uri() + "?mode=rw"
with sqlite3.connect(db_uri, uri=True, timeout=10) as db:
    db.execute("PRAGMA foreign_keys=ON")
    if phase == "baseline":
        stamp = "2026-12-02T00:00:00Z"
        db.execute(
            "INSERT INTO collections (id, name, description, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
            ("fixture-collection", "Upgrade Collection", "Disposable workspace", stamp, stamp),
        )
        db.execute(
            """INSERT INTO requests (id, collection_id, name, method, url, headers, body, created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)""",
            ("fixture-request", "fixture-collection", "Saved Request", "POST", "http://127.0.0.1:8080/smoke",
             '[{"key":"X-Smoke","value":"upgrade","enabled":true}]', "upgrade fixture", stamp, stamp),
        )
        db.execute(
            "INSERT INTO environments (id, name, variables, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
            ("fixture-environment", "Saved Environment", '[{"key":"smoke","value":"v021","enabled":true}]',
             stamp, stamp),
        )

    rows = {
        table: db.execute(f"SELECT * FROM {table} ORDER BY id").fetchall()
        for table in ("collections", "requests", "environments")
    }
    encoded = json.dumps(rows, sort_keys=True)
    if phase == "baseline":
        assert all(len(table_rows) == 1 for table_rows in rows.values()), rows
        Path(snapshot).write_text(encoded, encoding="utf-8")
    elif phase == "upgraded":
        assert encoded == Path(snapshot).read_text(encoding="utf-8"), rows
    elif phase == "clean":
        assert all(not table_rows for table_rows in rows.values()), rows
    else:
        raise ValueError(phase)

    assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
    assert db.execute("PRAGMA foreign_key_check").fetchall() == []
'@ | Set-Content -LiteralPath $fixture -Encoding utf8

function Get-AppRegistration {
    $roots = @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    )
    foreach ($root in $roots) {
        if (Test-Path -LiteralPath $root) {
            Get-ChildItem -LiteralPath $root |
                ForEach-Object { Get-ItemProperty -LiteralPath $_.PSPath } |
                Where-Object { $_.DisplayName -eq '900API' }
        }
    }
}

function Invoke-InstallerProcess([string] $Executable, [string] $Arguments, [string] $Step) {
    $process = Start-Process -FilePath $Executable -ArgumentList $Arguments -PassThru
    try {
        if (-not $process.WaitForExit(300000)) {
            & taskkill.exe /PID $process.Id /T /F | Out-Host
            throw "$Step timed out after five minutes."
        }
        if ($process.ExitCode -ne 0) {
            $log = Join-Path $work "$Step.log"
            if (Test-Path -LiteralPath $log) {
                Get-Content -LiteralPath $log -Tail 80 | Out-Host
            }
            throw "$Step exited with code $($process.ExitCode)."
        }
    } finally {
        $process.Dispose()
    }
}

function Install-App([string] $Installer, [string] $Step) {
    if ($Kind -eq 'msi') {
        $log = Join-Path $work "$Step.log"
        Invoke-InstallerProcess $msiexec "/i `"$Installer`" /qn /norestart /l*v `"$log`"" $Step
    } else {
        Invoke-InstallerProcess $Installer '/S' $Step
    }
}

function Uninstall-App($Registration) {
    if ($Kind -eq 'msi') {
        if ($Registration.PSChildName -notmatch '^\{[0-9A-Fa-f-]{36}\}$') {
            throw "Unexpected MSI product code: $($Registration.PSChildName)"
        }
        $log = Join-Path $work 'uninstall.log'
        Invoke-InstallerProcess $msiexec "/x $($Registration.PSChildName) /qn /norestart /l*v `"$log`"" 'uninstall'
    } else {
        $command = $Registration.UninstallString
        if ($command -match '^"([^"]+\.exe)"(?:\s|$)') {
            $uninstaller = $Matches[1]
        } elseif ($command -match '^(.+?\.exe)(?:\s|$)') {
            $uninstaller = $Matches[1]
        } else {
            throw "Unexpected NSIS uninstall command: $command"
        }
        if (-not (Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
            throw "Missing installed NSIS uninstaller: $uninstaller"
        }
        # _?= must be the final argument. Running in place lets us wait for the real uninstaller.
        $directory = Split-Path -LiteralPath $uninstaller
        Invoke-InstallerProcess $uninstaller "/S _?=$directory" 'uninstall'
    }
}

function Get-InstalledApp([string] $Version) {
    $registrations = @(Get-AppRegistration)
    if ($registrations.Count -ne 1 -or $registrations[0].DisplayVersion -ne $Version) {
        throw "Expected exactly one registered 900API installation at version $Version. Found $($registrations.DisplayVersion -join ', ')."
    }
    $registration = $registrations[0]
    if (($registration.WindowsInstaller -eq 1) -ne ($Kind -eq 'msi')) {
        throw "Windows Installer registration does not match $Kind."
    }
    $directories = @(
        $registration.InstallLocation,
        (Join-Path $env:LOCALAPPDATA '900API'),
        (Join-Path $env:LOCALAPPDATA 'Programs\900API'),
        (Join-Path $env:ProgramFiles '900API'),
        (Join-Path ${env:ProgramFiles(x86)} '900API')
    )
    if ($registration.DisplayIcon -match '^\s*"?(.+?\.exe)"?(?:,[-\d]+)?\s*$') {
        $directories += Split-Path -Path $Matches[1]
    }
    $executables = @(
        foreach ($directory in $directories | Where-Object { $_ } | Select-Object -Unique) {
            foreach ($name in @('api900.exe', '900API.exe')) {
                $executable = Join-Path $directory.Trim('"') $name
                if (Test-Path -LiteralPath $executable -PathType Leaf) {
                    (Get-Item -LiteralPath $executable).FullName
                }
            }
        }
    ) | Sort-Object -Unique
    if (@($executables).Count -ne 1) {
        throw "Expected one installed 900API executable. Found: $executables"
    }
    $executable = @($executables)[0]
    $versionInfo = [Diagnostics.FileVersionInfo]::GetVersionInfo($executable)
    $versionPattern = "^" + [regex]::Escape($Version) + "(?:\.0)?$"
    if ($versionInfo.ProductVersion -notmatch $versionPattern -and $versionInfo.FileVersion -notmatch $versionPattern) {
        throw "Installed executable has unexpected product/file versions $($versionInfo.ProductVersion)/$($versionInfo.FileVersion). Expected $Version."
    }
    [pscustomobject]@{ Executable = $executable; Registration = $registration }
}

function Test-AppLaunch([string] $Executable, [string] $Phase) {
    $process = Start-Process -FilePath $Executable -PassThru
    try {
        $deadline = [Diagnostics.Stopwatch]::StartNew()
        $hasWindow = $false
        $ready = $false
        while ($deadline.Elapsed.TotalSeconds -lt 60) {
            $process.Refresh()
            if ($process.HasExited) {
                throw "$Phase launched process exited with code $($process.ExitCode)."
            }
            if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
                if ($process.MainWindowTitle -notlike '900API*') {
                    throw "$Phase reported an unexpected window title: $($process.MainWindowTitle)"
                }
                $hasWindow = $true
            }
            if ((Test-Path -LiteralPath $database -PathType Leaf) -and ($hasWindow -or $deadline.Elapsed.TotalSeconds -ge 15)) {
                $ready = $true
                break
            }
            Start-Sleep -Milliseconds 500
        }
        if (-not $ready -or $process.Path -ne $Executable) {
            throw "$Phase did not initialize the database with the expected installed process."
        }
        & $python -I $fixture $Phase $database $snapshot
        if ($LASTEXITCODE -ne 0) {
            throw "$Phase failed SQLite workspace or integrity verification."
        }
        $process.Refresh()
        if ($process.HasExited) {
            throw "$Phase process exited during SQLite verification."
        }
        if ($hasWindow) {
            Write-Host "PASS $Kind $Phase - installed process, 900API window and SQLite checks."
        } else {
            Write-Host "PASS $Kind $Phase - installed process and SQLite checks. Runner did not expose a main window."
        }
    } finally {
        try {
            if (-not $process.HasExited) {
                $closed = $process.CloseMainWindow() -and $process.WaitForExit(5000)
                if (-not $closed) {
                    $process.Kill($true)
                    if (-not $process.WaitForExit(10000)) {
                        throw "$Phase process did not stop."
                    }
                }
            }
        } finally {
            $process.Dispose()
        }
    }
}

if (@(Get-AppRegistration).Count -ne 0) {
    throw '900API is already registered on this runner.'
}
Install-App $Baseline 'baseline-install'
$installedBaseline = Get-InstalledApp '0.2.1'
Test-AppLaunch $installedBaseline.Executable 'baseline'

Install-App $Candidate 'upgrade'
$installedUpgrade = Get-InstalledApp '0.2.2'
if ($installedUpgrade.Executable -ne $installedBaseline.Executable) {
    throw 'The upgrade changed the installed executable location.'
}
Test-AppLaunch $installedUpgrade.Executable 'upgraded'

Uninstall-App $installedUpgrade.Registration
if (@(Get-AppRegistration).Count -ne 0 -or (Test-Path -LiteralPath $installedUpgrade.Executable)) {
    throw 'The package remains installed after uninstall.'
}
if (Test-Path -LiteralPath $profile) {
    Remove-Item -LiteralPath $profile -Recurse -Force
}
Install-App $Candidate 'clean-install'
$installedClean = Get-InstalledApp '0.2.2'
if (Test-Path -LiteralPath $profile) {
    throw 'A profile unexpectedly exists before launching the clean installation.'
}
Test-AppLaunch $installedClean.Executable 'clean'
