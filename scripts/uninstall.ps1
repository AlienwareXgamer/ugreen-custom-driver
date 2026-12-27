<#
.SYNOPSIS
    Zero-residue atomic uninstaller for Ugreen custom Driver (Max5sStudio).
.DESCRIPTION
    Reverses FxProperties, HFP Stereo-Lock, AVRCP, AX210 USB sleep, and MMCSS via
    max5s-svc restore, bounces Windows Audio cleanly to unload max5s_eq_apo.dll,
    removes service, logon task, COM APO keys, and directories, and verifies zero residue.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = 'C:\Program Files\Max5sStudio',
    [string]$DataDir = 'C:\ProgramData\Max5sStudio',
    [switch]$KeepConfig,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'

$ServiceName = 'Max5sStudioSvc'
$TaskName = 'Max5sStudioTray'
$ApoClsid = '{A8F5E102-7D3B-4B9E-9F11-885544332211}'
$ClsidKey = "HKLM:\SOFTWARE\Classes\CLSID\$ApoClsid"
$ApoEngineKey = "HKLM:\SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\$ApoClsid"

function Test-IsAdministrator {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]$id
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Wait-ServiceState {
    param(
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][string]$TargetState,
        [int]$TimeoutSeconds = 15
    )
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $svc = Get-Service -Name $Name -ErrorAction SilentlyContinue
        if (-not $svc -and $TargetState -eq 'Absent') {
            return $true
        }
        if ($svc -and $svc.Status.ToString() -eq $TargetState) {
            return $true
        }
        Start-Sleep -Milliseconds 250
    }
    return $false
}

function Stop-AudioSubsystem {
    $svcAudio = Get-Service -Name 'AudioSrv' -ErrorAction SilentlyContinue
    if ($svcAudio -and $svcAudio.Status -ne 'Stopped') {
        Stop-Service -Name 'AudioSrv' -Force -ErrorAction Stop
        [void](Wait-ServiceState -Name 'AudioSrv' -TargetState 'Stopped' -TimeoutSeconds 15)
    }
    $svcBuilder = Get-Service -Name 'AudioEndpointBuilder' -ErrorAction SilentlyContinue
    if ($svcBuilder -and $svcBuilder.Status -ne 'Stopped') {
        Stop-Service -Name 'AudioEndpointBuilder' -Force -ErrorAction Stop
        [void](Wait-ServiceState -Name 'AudioEndpointBuilder' -TargetState 'Stopped' -TimeoutSeconds 15)
    }
    $deadline = (Get-Date).AddSeconds(5)
    while ((Get-Date) -lt $deadline) {
        if (-not (Get-Process -Name 'audiodg' -ErrorAction SilentlyContinue)) {
            break
        }
        Start-Sleep -Milliseconds 200
    }
}

function Start-AudioSubsystem {
    $svcBuilder = Get-Service -Name 'AudioEndpointBuilder' -ErrorAction SilentlyContinue
    if ($svcBuilder -and $svcBuilder.Status -ne 'Running') {
        Start-Service -Name 'AudioEndpointBuilder' -ErrorAction Stop
        if (-not (Wait-ServiceState -Name 'AudioEndpointBuilder' -TargetState 'Running' -TimeoutSeconds 15)) {
            throw 'AudioEndpointBuilder failed to start after uninstall.'
        }
    }
    $svcAudio = Get-Service -Name 'AudioSrv' -ErrorAction SilentlyContinue
    if ($svcAudio -and $svcAudio.Status -ne 'Running') {
        Start-Service -Name 'AudioSrv' -ErrorAction Stop
        if (-not (Wait-ServiceState -Name 'AudioSrv' -TargetState 'Running' -TimeoutSeconds 15)) {
            throw 'AudioSrv failed to start after uninstall.'
        }
    }
}

function Remove-DirWithRetry {
    param([Parameter(Mandatory = $true)][string]$PathToRemove)
    if (-not (Test-Path -LiteralPath $PathToRemove)) {
        return
    }
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        try {
            Remove-Item -LiteralPath $PathToRemove -Recurse -Force -ErrorAction Stop
            return
        }
        catch {
            if ($attempt -eq 3) {
                throw ("Failed to delete {0}: {1}" -f $PathToRemove, $_.Exception.Message)
            }
            Start-Sleep -Seconds 1
        }
    }
}

if ($DryRun) {
    Write-Host '=== DryRun Uninstall Plan ===' -ForegroundColor Cyan
    Write-Host ("  1. Stop max5s-ui and {0}" -f $ServiceName)
    Write-Host ("  2. Run max5s-svc restore on {0}\state_journal.json" -f $DataDir)
    Write-Host '  3. Bounce AudioSrv + AudioEndpointBuilder to unload max5s_eq_apo.dll'
    Write-Host ("  4. Remove task {0}, service {1}, and COM keys" -f $TaskName, $ServiceName)
    Write-Host ("  5. Delete {0} and {1} (KeepConfig={2})" -f $InstallDir, $DataDir, $KeepConfig.IsPresent)
    exit 0
}

if (-not (Test-IsAdministrator)) {
    Write-Error 'scripts\uninstall.ps1 requires an elevated Administrator PowerShell session.'
    exit 1
}

Write-Host '=== Ugreen custom Driver (Max5sStudio) Zero-Residue Uninstall ===' -ForegroundColor Cyan

Write-Host '[1/7] Stopping UI and service...' -ForegroundColor Gray
Get-Process -Name 'max5s-ui' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
$svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
if ($svc -and $svc.Status -ne 'Stopped') {
    Stop-Service -Name $ServiceName -Force -ErrorAction Stop
    [void](Wait-ServiceState -Name $ServiceName -TargetState 'Stopped' -TimeoutSeconds 15)
}

Write-Host '[2/7] Running atomic state_journal.json rollback...' -ForegroundColor Gray
$svcExe = Join-Path $InstallDir 'max5s-svc.exe'
$journalFile = Join-Path $DataDir 'state_journal.json'
$opcodesFile = Join-Path $DataDir 'hp208_opcodes.json'
if (Test-Path -LiteralPath $svcExe) {
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $svcExe --journal $journalFile --opcodes $opcodesFile restore 2>&1 | ForEach-Object { Write-Host ("  {0}" -f $_.ToString()) -ForegroundColor DarkGray }
        $restoreExit = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $prevEap
    }
    if ($restoreExit -ne 0) {
        Write-Warning ("max5s-svc restore returned exit code {0}" -f $restoreExit)
    }
}

Write-Host '[3/7] Bouncing AudioSrv/AudioEndpointBuilder to release APO DLL...' -ForegroundColor Gray
try {
    Stop-AudioSubsystem
}
finally {
    Start-AudioSubsystem
}

Write-Host '[4/7] Unregistering logon Scheduled Task...' -ForegroundColor Gray
if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
    Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false -ErrorAction Stop
}

Write-Host '[5/7] Deleting Windows Service and COM APO keys...' -ForegroundColor Gray
if (Get-Service -Name $ServiceName -ErrorAction SilentlyContinue) {
    & sc.exe delete $ServiceName | Out-Null
    if (-not (Wait-ServiceState -Name $ServiceName -TargetState 'Absent' -TimeoutSeconds 10)) {
        throw "Timed out waiting for $ServiceName deletion."
    }
}
if (Test-Path -LiteralPath $ClsidKey) {
    Remove-Item -LiteralPath $ClsidKey -Recurse -Force -ErrorAction Stop
}
if (Test-Path -LiteralPath $ApoEngineKey) {
    Remove-Item -LiteralPath $ApoEngineKey -Recurse -Force -ErrorAction Stop
}

Write-Host '[6/7] Deleting deployed files...' -ForegroundColor Gray
Remove-DirWithRetry -PathToRemove $InstallDir
if (-not $KeepConfig) {
    Remove-DirWithRetry -PathToRemove $DataDir
} else {
    Write-Host ("  Preserved config directory {0} (-KeepConfig)" -f $DataDir) -ForegroundColor Yellow
}

Write-Host '[7/7] Verifying zero residue and healthy Windows Audio...' -ForegroundColor Cyan
$residue = @()
if (Get-Service -Name $ServiceName -ErrorAction SilentlyContinue) { $residue += "Service $ServiceName still exists" }
if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) { $residue += "Scheduled Task $TaskName still exists" }
if (Test-Path -LiteralPath $ClsidKey) { $residue += "Registry key $ClsidKey still exists" }
if (Test-Path -LiteralPath $ApoEngineKey) { $residue += "Registry key $ApoEngineKey still exists" }
if (Test-Path -LiteralPath $InstallDir) { $residue += "Directory $InstallDir still exists" }
if ((-not $KeepConfig) -and (Test-Path -LiteralPath $DataDir)) { $residue += "Directory $DataDir still exists" }
if ((Get-Service -Name 'AudioSrv').Status -ne 'Running') { $residue += 'AudioSrv is not Running' }
if ((Get-Service -Name 'AudioEndpointBuilder').Status -ne 'Running') { $residue += 'AudioEndpointBuilder is not Running' }

if ($residue.Count -gt 0) {
    foreach ($item in $residue) {
        Write-Host ("  [FAIL] {0}" -f $item) -ForegroundColor Red
    }
    exit 1
}

Write-Host '  [PASS] Zero residue verified and Windows Audio services Running.' -ForegroundColor Green
exit 0
