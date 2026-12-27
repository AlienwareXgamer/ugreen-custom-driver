<#
.SYNOPSIS
    Atomic elevated deployer for Ugreen custom Driver (Max5sStudio) on Windows 11.
.DESCRIPTION
    Deploys pure user-mode release binaries to C:\Program Files\Max5sStudio and
    runtime configuration to C:\ProgramData\Max5sStudio with Allow-only ACLs,
    COM APO registration, LocalSystem Windows Service, Medium-IL tray logon task,
    and post-deploy verification with automatic rollback on core failure.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = 'C:\Program Files\Max5sStudio',
    [string]$DataDir = 'C:\ProgramData\Max5sStudio',
    [string]$RepoRoot = '',
    [switch]$DryRun,
    [switch]$SkipRestorePoint,
    [switch]$RequireRestorePoint,
    [switch]$StrictHardware,
    [switch]$ForceOverwriteConfig
)

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($RepoRoot)) {
    $RepoRoot = Split-Path -Parent $PSScriptRoot
}

$ServiceName = 'Max5sStudioSvc'
$TaskName = 'Max5sStudioTray'
$ApoClsid = '{A8F5E102-7D3B-4B9E-9F11-885544332211}'
$IidSystemEffects = '{5FA00F27-ADD6-499A-8A9D-6B98521FA75B}'

function Test-IsAdministrator {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]$id
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Get-Sha256Hex {
    param([Parameter(Mandatory = $true)][string]$FilePath)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $fs = [System.IO.File]::OpenRead($FilePath)
    try {
        $hashBytes = $sha.ComputeHash($fs)
        return ([BitConverter]::ToString($hashBytes)).Replace('-', '').ToLowerInvariant()
    }
    finally {
        $fs.Dispose()
        $sha.Dispose()
    }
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
        Write-Host '  Stopping AudioSrv...' -ForegroundColor Gray
        Stop-Service -Name 'AudioSrv' -Force -ErrorAction Stop
        [void](Wait-ServiceState -Name 'AudioSrv' -TargetState 'Stopped' -TimeoutSeconds 15)
    }
    $svcBuilder = Get-Service -Name 'AudioEndpointBuilder' -ErrorAction SilentlyContinue
    if ($svcBuilder -and $svcBuilder.Status -ne 'Stopped') {
        Write-Host '  Stopping AudioEndpointBuilder...' -ForegroundColor Gray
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
        Write-Host '  Starting AudioEndpointBuilder...' -ForegroundColor Gray
        Start-Service -Name 'AudioEndpointBuilder' -ErrorAction Stop
        if (-not (Wait-ServiceState -Name 'AudioEndpointBuilder' -TargetState 'Running' -TimeoutSeconds 15)) {
            throw 'AudioEndpointBuilder failed to return to Running state.'
        }
    }
    $svcAudio = Get-Service -Name 'AudioSrv' -ErrorAction SilentlyContinue
    if ($svcAudio -and $svcAudio.Status -ne 'Running') {
        Write-Host '  Starting AudioSrv...' -ForegroundColor Gray
        Start-Service -Name 'AudioSrv' -ErrorAction Stop
        if (-not (Wait-ServiceState -Name 'AudioSrv' -TargetState 'Running' -TimeoutSeconds 15)) {
            throw 'AudioSrv failed to return to Running state.'
        }
    }
}

$ReleaseDir = Join-Path $RepoRoot 'target\release'
$PayloadFiles = @(
    @{ Src = (Join-Path $ReleaseDir 'max5s-svc.exe'); Dst = (Join-Path $InstallDir 'max5s-svc.exe') },
    @{ Src = (Join-Path $ReleaseDir 'max5s-ui.exe'); Dst = (Join-Path $InstallDir 'max5s-ui.exe') },
    @{ Src = (Join-Path $ReleaseDir 'max5s-cli.exe'); Dst = (Join-Path $InstallDir 'max5s-cli.exe') },
    @{ Src = (Join-Path $ReleaseDir 'max5s_eq_apo.dll'); Dst = (Join-Path $InstallDir 'max5s_eq_apo.dll') },
    @{ Src = (Join-Path $RepoRoot 'tools\verify-ldac-etw.ps1'); Dst = (Join-Path $InstallDir 'tools\verify-ldac-etw.ps1') },
    @{ Src = (Join-Path $RepoRoot 'config\hp208_opcodes.json'); Dst = (Join-Path $DataDir 'hp208_opcodes.json') }
)

Write-Host '=== Ugreen custom Driver (Max5sStudio) Atomic Deployment ===' -ForegroundColor Cyan
Write-Host ("InstallDir : {0}" -f $InstallDir)
Write-Host ("DataDir    : {0}" -f $DataDir)

foreach ($item in $PayloadFiles) {
    if ($item.Src -match '\.sys$' -or $item.Dst -match '\.sys$') {
        throw ("Policy violation: unsigned/kernel .sys payload forbidden ({0})" -f $item.Src)
    }
    if (-not (Test-Path -LiteralPath $item.Src)) {
        throw ("Missing required build/config artifact: {0}. Run 'cargo build --workspace --release' first." -f $item.Src)
    }
}

if ($DryRun) {
    Write-Host '[DryRun] Verified all 6 required release/config artifacts and 0 .sys files.' -ForegroundColor Green
    foreach ($item in $PayloadFiles) {
        $hash = Get-Sha256Hex -FilePath $item.Src
        Write-Host ("  [DryRun] {0} -> {1} (SHA256={2})" -f $item.Src, $item.Dst, $hash.Substring(0, 16))
    }
    Write-Host '[DryRun] Planned steps: RestorePoint -> Audio bounce -> Copy -> Allow-only icacls -> COM APO -> Max5sStudioSvc -> Max5sStudioTray -> apo-bind -> verify-live-deploy.ps1' -ForegroundColor Yellow
    exit 0
}

if (-not (Test-IsAdministrator)) {
    Write-Error 'scripts\deploy.ps1 requires an elevated Administrator PowerShell session.'
    exit 1
}

Write-Host '[1/6] Creating Windows System Restore Point...' -ForegroundColor Cyan
if ($SkipRestorePoint) {
    Write-Host '  Skipped (-SkipRestorePoint specified).' -ForegroundColor Yellow
} else {
    try {
        Checkpoint-Computer -Description 'Ugreen custom Driver Max5sStudio Install' -RestorePointType 'MODIFY_SETTINGS' -ErrorAction Stop
        Write-Host '  System Restore Point created.' -ForegroundColor Green
    }
    catch {
        if ($RequireRestorePoint) {
            throw ("System Restore Point failed and -RequireRestorePoint is set: {0}" -f $_.Exception.Message)
        }
        Write-Host ("  Warning: System Restore Point skipped/throttled ({0}); continuing because -RequireRestorePoint is not set." -f $_.Exception.Message) -ForegroundColor Yellow
    }
}

Write-Host '[2/6] Releasing existing service and APO locks...' -ForegroundColor Cyan
Get-Process -Name 'max5s-ui' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

$existingSvc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
$existingApoDll = Join-Path $InstallDir 'max5s_eq_apo.dll'
$existingSvcExe = Join-Path $InstallDir 'max5s-svc.exe'
$needAudioBounce = ($null -ne $existingSvc) -or (Test-Path -LiteralPath $existingApoDll)

if ($existingSvc) {
    if ($existingSvc.Status -ne 'Stopped') {
        Stop-Service -Name $ServiceName -Force -ErrorAction Stop
        [void](Wait-ServiceState -Name $ServiceName -TargetState 'Stopped' -TimeoutSeconds 15)
    }
}

if ((Test-Path -LiteralPath $existingSvcExe) -and (Test-Path -LiteralPath (Join-Path $DataDir 'state_journal.json'))) {
    Write-Host '  Running prior apo-unbind before upgrade...' -ForegroundColor Gray
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $existingSvcExe --journal (Join-Path $DataDir 'state_journal.json') apo-unbind 2>&1 | ForEach-Object { Write-Host ("    {0}" -f $_.ToString()) -ForegroundColor DarkGray }
    }
    finally {
        $ErrorActionPreference = $prevEap
    }
}

if ($needAudioBounce) {
    try {
        Stop-AudioSubsystem
    }
    finally {
        Start-AudioSubsystem
    }
} else {
    Write-Host '  Fresh install detected; audio bounce not required before copy.' -ForegroundColor Gray
}

Write-Host '[3/6] Deploying user-mode release binaries and config...' -ForegroundColor Cyan
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $InstallDir 'tools') -Force | Out-Null
New-Item -ItemType Directory -Path $DataDir -Force | Out-Null
& icacls.exe $DataDir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' /C | Out-Null
Get-ChildItem -LiteralPath $DataDir -Force -ErrorAction SilentlyContinue | ForEach-Object {
    & icacls.exe $_.FullName /reset /T /C | Out-Null
}
New-Item -ItemType Directory -Path (Join-Path $DataDir 'devices') -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $DataDir 'presets') -Force | Out-Null

foreach ($binName in @('max5s-svc.exe', 'max5s-ui.exe', 'max5s-cli.exe', 'max5s_eq_apo.dll')) {
    $src = Join-Path $ReleaseDir $binName
    $dst = Join-Path $InstallDir $binName
    Copy-Item -LiteralPath $src -Destination $dst -Force
    $sha = Get-Sha256Hex -FilePath $dst
    Write-Host ("  Deployed {0} (SHA256={1})" -f $dst, $sha)
}

Copy-Item -LiteralPath (Join-Path $RepoRoot 'tools\verify-ldac-etw.ps1') -Destination (Join-Path $InstallDir 'tools\verify-ldac-etw.ps1') -Force
Write-Host ("  Deployed {0}" -f (Join-Path $InstallDir 'tools\verify-ldac-etw.ps1'))

$opcodesDst = Join-Path $DataDir 'hp208_opcodes.json'
$preserveVerifiedOpcodes = $false
if ((Test-Path -LiteralPath $opcodesDst) -and (-not $ForceOverwriteConfig)) {
    $existingJson = Get-Content -Raw -LiteralPath $opcodesDst -ErrorAction SilentlyContinue
    if ($existingJson -match '"verified"\s*:\s*true') {
        $preserveVerifiedOpcodes = $true
    }
}
if ($preserveVerifiedOpcodes) {
    Write-Host ("  Preserved existing verified opcode map at {0}" -f $opcodesDst) -ForegroundColor Yellow
} else {
    Copy-Item -LiteralPath (Join-Path $RepoRoot 'config\hp208_opcodes.json') -Destination $opcodesDst -Force
    Write-Host ("  Deployed {0}" -f $opcodesDst)
}

Get-ChildItem -Path (Join-Path $RepoRoot 'config\devices') -Filter '*.json' -ErrorAction SilentlyContinue | ForEach-Object {
    Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $DataDir ("devices\" + $_.Name)) -Force
}
Get-ChildItem -Path (Join-Path $RepoRoot 'config\presets') -Filter '*.txt' -ErrorAction SilentlyContinue | ForEach-Object {
    Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $DataDir ("presets\" + $_.Name)) -Force
}

Write-Host '[4/6] Applying Allow-only icacls ACLs (zero Deny ACEs)...' -ForegroundColor Cyan
& icacls.exe $InstallDir /grant:r '*S-1-5-19:(OI)(CI)RX' '*S-1-15-2-1:(OI)(CI)RX' '*S-1-15-2-2:(OI)(CI)RX' /C | Out-Null
if ($LASTEXITCODE -ne 0) {
    throw ("icacls on {0} failed with exit code {1}" -f $InstallDir, $LASTEXITCODE)
}
Get-ChildItem -LiteralPath $InstallDir -Force -ErrorAction SilentlyContinue | ForEach-Object {
    & icacls.exe $_.FullName /reset /T /C | Out-Null
}
& icacls.exe $DataDir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' /C | Out-Null
if ($LASTEXITCODE -ne 0) {
    throw ("icacls on {0} failed with exit code {1}" -f $DataDir, $LASTEXITCODE)
}
Get-ChildItem -LiteralPath $DataDir -Force -ErrorAction SilentlyContinue | ForEach-Object {
    & icacls.exe $_.FullName /reset /T /C | Out-Null
}
Write-Host '  ACLs verified on InstallDir and DataDir.' -ForegroundColor Green

Write-Host '[5/6] Registering COM APO, LocalSystem service, Medium-IL logon task, and endpoints...' -ForegroundColor Cyan
$clsidBase = "HKLM:\SOFTWARE\Classes\CLSID\$ApoClsid"
$clsidBaseWin32 = "HKEY_LOCAL_MACHINE\SOFTWARE\Classes\CLSID\$ApoClsid"
$inprocKey = "$clsidBase\InprocServer32"
$inprocWin32 = "$clsidBaseWin32\InprocServer32"
New-Item -Path $clsidBase -Force | Out-Null
[Microsoft.Win32.Registry]::SetValue($clsidBaseWin32, '', 'Ugreen custom Driver Max5s EFX sAPO', [Microsoft.Win32.RegistryValueKind]::String)
New-Item -Path $inprocKey -Force | Out-Null
[Microsoft.Win32.Registry]::SetValue($inprocWin32, '', (Join-Path $InstallDir 'max5s_eq_apo.dll'), [Microsoft.Win32.RegistryValueKind]::String)
Set-ItemProperty -LiteralPath $inprocKey -Name 'ThreadingModel' -Value 'Both' -Type String

$apoRegPath = "HKLM:\SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\$ApoClsid"
$apoRegWin32 = "HKEY_LOCAL_MACHINE\SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\$ApoClsid"
New-Item -Path $apoRegPath -Force | Out-Null
Set-ItemProperty -LiteralPath $apoRegPath -Name 'FriendlyName' -Value 'Ugreen custom Driver Max5s EFX sAPO' -Type String
Set-ItemProperty -LiteralPath $apoRegPath -Name 'Copyright' -Value 'Ugreen custom Driver' -Type String
Set-ItemProperty -LiteralPath $apoRegPath -Name 'MajorVersion' -Value 1 -Type DWord
Set-ItemProperty -LiteralPath $apoRegPath -Name 'MinorVersion' -Value 0 -Type DWord
Set-ItemProperty -LiteralPath $apoRegPath -Name 'Flags' -Value 1 -Type DWord
Set-ItemProperty -LiteralPath $apoRegPath -Name 'MinInputConnections' -Value 1 -Type DWord
Set-ItemProperty -LiteralPath $apoRegPath -Name 'MaxInputConnections' -Value 1 -Type DWord
Set-ItemProperty -LiteralPath $apoRegPath -Name 'MinOutputConnections' -Value 1 -Type DWord
Set-ItemProperty -LiteralPath $apoRegPath -Name 'MaxOutputConnections' -Value 1 -Type DWord
[Microsoft.Win32.Registry]::SetValue($apoRegWin32, 'MaxInstances', -1, [Microsoft.Win32.RegistryValueKind]::DWord)
Set-ItemProperty -LiteralPath $apoRegPath -Name 'NumAPOInterfaces' -Value 1 -Type DWord
Set-ItemProperty -LiteralPath $apoRegPath -Name 'APOInterface0' -Value $IidSystemEffects -Type String

if (Get-Service -Name $ServiceName -ErrorAction SilentlyContinue) {
    & sc.exe delete $ServiceName | Out-Null
    if (-not (Wait-ServiceState -Name $ServiceName -TargetState 'Absent' -TimeoutSeconds 10)) {
        throw "Timed out waiting for prior $ServiceName service deletion."
    }
}

$svcExe = Join-Path $InstallDir 'max5s-svc.exe'
$journalArg = Join-Path $DataDir 'state_journal.json'
$opcodesArg = Join-Path $DataDir 'hp208_opcodes.json'
$svcBinPath = ('"{0}" --journal "{1}" --opcodes "{2}" run-service' -f $svcExe, $journalArg, $opcodesArg)

New-Service `
    -Name $ServiceName `
    -BinaryPathName $svcBinPath `
    -DisplayName 'Ugreen custom Driver (Max5s Studio Service)' `
    -Description 'Bidirectional Bluetooth LDAC, Audio Overdrive, and EFX sAPO controller for UGREEN Studio Max5s (HP208).' `
    -StartupType Automatic | Out-Null

& sc.exe failure $ServiceName reset= 86400 actions= restart/5000/restart/10000/""/0 | Out-Null
Start-Service -Name $ServiceName -ErrorAction Stop
if (-not (Wait-ServiceState -Name $ServiceName -TargetState 'Running' -TimeoutSeconds 15)) {
    throw "$ServiceName failed to enter Running state."
}
Write-Host ("  Started service {0} (LocalSystem)." -f $ServiceName) -ForegroundColor Green

$taskAction = New-ScheduledTaskAction -Execute (Join-Path $InstallDir 'max5s-ui.exe') -Argument '--minimized' -WorkingDirectory $InstallDir
$taskTrigger = New-ScheduledTaskTrigger -AtLogOn
$taskPrincipal = New-ScheduledTaskPrincipal -GroupId 'BUILTIN\Users' -RunLevel Limited
$taskSettings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Seconds 0) -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskName $TaskName -Action $taskAction -Trigger $taskTrigger -Principal $taskPrincipal -Settings $taskSettings -Force | Out-Null
Write-Host ("  Registered Medium-IL logon task {0} (zero UAC prompt)." -f $TaskName) -ForegroundColor Green

Write-Host '  Attempting EFX sAPO binding on active HP208 endpoints...' -ForegroundColor Gray
$prevEap = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
$bindOut = @()
try {
    $bindOut = @(& $svcExe --journal $journalArg --opcodes $opcodesArg apo-bind --slot composite15 2>&1 | ForEach-Object { $_.ToString() })
    $bindExit = $LASTEXITCODE
}
finally {
    $ErrorActionPreference = $prevEap
}
if ($bindExit -eq 0) {
    $bindOut | ForEach-Object { Write-Host ("  {0}" -f $_) -ForegroundColor Green }
} else {
    Write-Host ("  Notice: HP208 not active for APO binding right now ({0}). Re-run 'max5s-svc apo-bind' or bind from UI once HP208 connects." -f ($bindOut -join ' ')) -ForegroundColor Yellow
}

Write-Host '[6/6] Running post-deployment live verification...' -ForegroundColor Cyan
$verifyScript = Join-Path $PSScriptRoot 'verify-live-deploy.ps1'
& $verifyScript -InstallDir $InstallDir -DataDir $DataDir -StrictHardware:$StrictHardware
$verifyExit = $LASTEXITCODE

if ($verifyExit -eq 1 -or ($verifyExit -ne 0 -and $StrictHardware)) {
    Write-Host ("Verification failed (exit {0}) -- executing automatic rollback via uninstall.ps1..." -f $verifyExit) -ForegroundColor Red
    $uninstallScript = Join-Path $PSScriptRoot 'uninstall.ps1'
    & $uninstallScript -InstallDir $InstallDir -DataDir $DataDir
    exit 1
}

if ($verifyExit -eq 2) {
    Write-Host 'Core deployment and security checks PASSED; see [FAIL] hardware/host diagnostics above before daily LDAC use.' -ForegroundColor Yellow
    exit 0
}

Write-Host 'Deployment and all verification checks PASSED.' -ForegroundColor Green
exit 0
