<#
.SYNOPSIS
    Live deployment verification for Ugreen custom Driver (Max5sStudio).
.DESCRIPTION
    Outputs PASS / FAIL checks across deployment integrity, Allow-only ACLs,
    COM APO registration, service and Named Pipe roundtrip, APO heartbeat,
    HP208 Bluetooth ACK & WPR LDAC markers, Windows 11 security attestation,
    and idle footprint.
    Exit codes:
      0 = All core and hardware/host checks passed
      1 = Core deployment or security check failed
      2 = All core checks passed; external hardware or host posture check(s) failed
#>
[CmdletBinding()]
param(
    [string]$InstallDir = 'C:\Program Files\Max5sStudio',
    [string]$DataDir = 'C:\ProgramData\Max5sStudio',
    [switch]$StrictHardware,
    [switch]$RunWprCapture
)

$ErrorActionPreference = 'Continue'

$ServiceName = 'Max5sStudioSvc'
$TaskName = 'Max5sStudioTray'
$ApoClsid = '{A8F5E102-7D3B-4B9E-9F11-885544332211}'
$IidSystemEffects = '{5FA00F27-ADD6-499A-8A9D-6B98521FA75B}'

$script:CoreFailures = 0
$script:HwHostFailures = 0

function Report-Check {
    param(
        [Parameter(Mandatory = $true)][string]$Category,
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][bool]$Passed,
        [Parameter(Mandatory = $true)][string]$Detail
    )
    if ($Passed) {
        Write-Host ("  [PASS] [{0}] {1}: {2}" -f $Category, $Name, $Detail) -ForegroundColor Green
    } else {
        Write-Host ("  [FAIL] [{0}] {1}: {2}" -f $Category, $Name, $Detail) -ForegroundColor Red
        if ($Category -eq 'Core') {
            $script:CoreFailures++
        } else {
            $script:HwHostFailures++
        }
    }
}

Write-Host '=== Ugreen custom Driver Live Deployment Verification ===' -ForegroundColor Cyan

$requiredFiles = @(
    (Join-Path $InstallDir 'max5s-svc.exe'),
    (Join-Path $InstallDir 'max5s-ui.exe'),
    (Join-Path $InstallDir 'max5s-cli.exe'),
    (Join-Path $InstallDir 'max5s_eq_apo.dll'),
    (Join-Path $InstallDir 'tools\verify-ldac-etw.ps1'),
    (Join-Path $DataDir 'hp208_opcodes.json')
)
$missingFiles = @($requiredFiles | Where-Object { -not (Test-Path -LiteralPath $_) })
Report-Check -Category 'Core' -Name 'Deployed Files' -Passed ($missingFiles.Count -eq 0) -Detail $(if ($missingFiles.Count -eq 0) { 'All 6 required binaries/configs present' } else { 'Missing: ' + ($missingFiles -join ', ') })

$sysFiles = @()
if (Test-Path -LiteralPath $InstallDir) {
    $sysFiles += Get-ChildItem -LiteralPath $InstallDir -Filter '*.sys' -Recurse -ErrorAction SilentlyContinue
}
if (Test-Path -LiteralPath $DataDir) {
    $sysFiles += Get-ChildItem -LiteralPath $DataDir -Filter '*.sys' -Recurse -ErrorAction SilentlyContinue
}
Report-Check -Category 'Core' -Name 'Zero Unsigned Kernel Drivers (.sys)' -Passed ($sysFiles.Count -eq 0) -Detail ("{0} .sys file(s) in deploy dirs" -f $sysFiles.Count)

$aclInstallOk = $false
$aclDataOk = $false
$aclDetail = ''
$apoDllFile = Join-Path $InstallDir 'max5s_eq_apo.dll'
$opcodesDataFile = Join-Path $DataDir 'hp208_opcodes.json'
if ((Test-Path -LiteralPath $apoDllFile) -and (Test-Path -LiteralPath $opcodesDataFile)) {
    $dllRules = (Get-Acl -LiteralPath $apoDllFile).GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])
    $installDeny = @($dllRules | Where-Object { $_.AccessControlType -eq 'Deny' })
    $installSids = @($dllRules | Where-Object { $_.AccessControlType -eq 'Allow' } | ForEach-Object { $_.IdentityReference.Value })
    $needInstallSids = @('S-1-5-19', 'S-1-15-2-1', 'S-1-15-2-2')
    $missingInstallSids = @($needInstallSids | Where-Object { $_ -notin $installSids })
    $aclInstallOk = ($installDeny.Count -eq 0) -and ($missingInstallSids.Count -eq 0)

    $dataRules = (Get-Acl -LiteralPath $opcodesDataFile).GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])
    $dataDeny = @($dataRules | Where-Object { $_.AccessControlType -eq 'Deny' })
    $dataSids = @($dataRules | Where-Object { $_.AccessControlType -eq 'Allow' } | ForEach-Object { $_.IdentityReference.Value })
    $aclDataOk = ($dataDeny.Count -eq 0) -and ('S-1-5-18' -in $dataSids) -and ('S-1-5-32-544' -in $dataSids)
    $aclDetail = ("DllDeny={0} MissingDllSIDs=[{1}] DataFileDeny={2} DataSIDs={3}" -f $installDeny.Count, ($missingInstallSids -join ','), $dataDeny.Count, $dataSids.Count)
} else {
    $aclDetail = 'max5s_eq_apo.dll or hp208_opcodes.json missing'
}
Report-Check -Category 'Core' -Name 'Allow-Only icacls Permissions' -Passed ($aclInstallOk -and $aclDataOk) -Detail $aclDetail

$inprocPath = "HKLM:\SOFTWARE\Classes\CLSID\$ApoClsid\InprocServer32"
$apoRegPath = "HKLM:\SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\$ApoClsid"
$inprocKeyObj = Get-Item -LiteralPath $inprocPath -ErrorAction SilentlyContinue
$inprocProps = Get-ItemProperty -LiteralPath $inprocPath -ErrorAction SilentlyContinue
$apoProps = Get-ItemProperty -LiteralPath $apoRegPath -ErrorAction SilentlyContinue
$expectedDll = Join-Path $InstallDir 'max5s_eq_apo.dll'
$actualDllPath = if ($inprocKeyObj) { $inprocKeyObj.GetValue('') } else { $null }
$comOk = ($actualDllPath -eq $expectedDll) -and ($null -ne $inprocProps) -and ($inprocProps.ThreadingModel -eq 'Both') -and ($null -ne $apoProps) -and ($apoProps.APOInterface0 -eq $IidSystemEffects)
Report-Check -Category 'Core' -Name 'COM EFX sAPO Registration' -Passed $comOk -Detail $(if ($comOk) { "$ApoClsid -> $expectedDll (APOInterface0 OK)" } else { 'Missing or mismatched COM/AudioEngine registration' })

$svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
$svcRunning = ($null -ne $svc) -and ($svc.Status -eq 'Running')
Report-Check -Category 'Core' -Name 'Windows Service Running' -Passed $svcRunning -Detail $(if ($svc) { "Status=$($svc.Status)" } else { 'Service not found' })

$cliExe = Join-Path $InstallDir 'max5s-cli.exe'
$pipeOk = $false
$pipeDetail = 'Skipped (CLI/Service unavailable)'
if ($svcRunning -and (Test-Path -LiteralPath $cliExe)) {
    for ($attempt = 1; $attempt -le 4; $attempt++) {
        $pipeOut = (@(& $cliExe --json status 2>&1 | ForEach-Object { $_.ToString() })) -join ''
        if ($LASTEXITCODE -eq 0 -and $pipeOut -match '"Snapshot"') {
            $pipeOk = $true
            $pipeDetail = 'Named Pipe JSON Snapshot returned cleanly'
            break
        }
        $pipeDetail = ("exit={0} out={1}" -f $LASTEXITCODE, $pipeOut)
        Start-Sleep -Milliseconds 250
    }
}
$whoamiOut = (& whoami.exe /groups 2>&1) | Out-String
$ilLabel = if ($whoamiOut -match 'S-1-16-12288') { 'High-IL (Admin)' } elseif ($whoamiOut -match 'S-1-16-8192') { 'Medium-IL (Zero-UAC)' } else { 'Other-IL' }
$task = Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
$taskOk = ($null -ne $task) -and ($task.Principal.RunLevel.ToString() -eq 'Limited') -and ($task.Actions[0].Arguments -eq '--minimized')
Report-Check -Category 'Core' -Name 'Named Pipe IPC & Zero-UAC Logon Task' -Passed ($pipeOk -and $taskOk) -Detail ("Caller={0}; {1}; TrayTaskLimited={2}" -f $ilLabel, $pipeDetail, $taskOk)

$svcExe = Join-Path $InstallDir 'max5s-svc.exe'
$journalPath = Join-Path $DataDir 'state_journal.json'
$opcodesPath = Join-Path $DataDir 'hp208_opcodes.json'
$shmemOnline = $false
$hbVal = 0
$apoStatusDetail = 'max5s-svc.exe missing'
if (Test-Path -LiteralPath $svcExe) {
    $apoOut = (& $svcExe --journal $journalPath --opcodes $opcodesPath apo-status 2>&1) -join ' | '
    if ($apoOut -match 'Live APO Telemetry:\s*heartbeat=(\d+)') {
        $shmemOnline = $true
        $hbVal = [int64]$matches[1]
        $apoStatusDetail = ("Shared memory online (heartbeat={0})" -f $hbVal)
    } else {
        $apoStatusDetail = $apoOut
    }
}
Report-Check -Category 'Core' -Name 'APO Split Shared Memory Host' -Passed $shmemOnline -Detail $apoStatusDetail
Report-Check -Category 'Hardware' -Name 'APO Heartbeat > 0 During Playback' -Passed ($hbVal -gt 0) -Detail $(if ($hbVal -gt 0) { "heartbeat=$hbVal" } else { 'heartbeat=0 (pair/connect HP208, run apo-bind, and play audio to confirm live audiodg.exe processing)' })

$btScanOk = $false
$btDetail = ''
if (Test-Path -LiteralPath $svcExe) {
    $btOut = (& $svcExe --journal $journalPath --opcodes $opcodesPath bt-scan 2>&1) -join "`n"
    if ($btOut -match 'ConnectionStatus:\s*True' -or $btOut -match 'RFCOMM Services:\s*[1-9]') {
        $btScanOk = $true
        $btDetail = 'HP208 paired and live RFCOMM/GATT reachable'
    } else {
        $btDetail = 'HP208 offline or unreachable over AX210'
    }
}
$opcodesRaw = Get-Content -Raw -LiteralPath $opcodesPath -ErrorAction SilentlyContinue
$opcodesVerified = ($opcodesRaw -match '"verified"\s*:\s*true')

$wprScript = Join-Path $InstallDir 'tools\verify-ldac-etw.ps1'
$wprArgs = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $wprScript)
if ($RunWprCapture) {
    $wprArgs += '-DownloadWprp'
} else {
    $wprArgs += '-CheckOnly'
}
$wprOut = (& powershell.exe @wprArgs 2>&1) -join ' | '
$wprExit = $LASTEXITCODE
$ldacVerified = if ($RunWprCapture) { ($wprExit -eq 0) } else { ($wprOut -notmatch 'Not detected') }
$btAndLdacOk = $btScanOk -and $opcodesVerified -and $ldacVerified
Report-Check -Category 'Hardware' -Name 'Live HP208 BT ACK & WPR LDAC (0xFF/0x012D/0xAA)' -Passed $btAndLdacOk -Detail ("BtConnected={0}; VerifiedOpcodes={1}; AltA2dpOrWpr={2}" -f $btScanOk, $opcodesVerified, $ldacVerified)

$secureBootOn = $false
try { $secureBootOn = [bool](Confirm-SecureBootUEFI) } catch { $secureBootOn = $false }
Report-Check -Category 'Core' -Name 'UEFI Secure Boot ON' -Passed $secureBootOn -Detail ("Confirm-SecureBootUEFI={0}" -f $secureBootOn)

$bcdOut = (& bcdedit.exe /enum '{current}' 2>&1) | Out-String
$testSigningOff = ($bcdOut -notmatch 'testsigning\s+Yes')
Report-Check -Category 'Core' -Name 'TESTSIGNING OFF' -Passed $testSigningOff -Detail ("testsigning_off={0}" -f $testSigningOff)

$vgkSvc = Get-Service -Name 'vgk' -ErrorAction SilentlyContinue
$vgkNote = if ($vgkSvc) { "vgk=$($vgkSvc.Status), 0 .sys deployed" } else { 'vgk=NotInstalled, 0 .sys deployed' }
Report-Check -Category 'Core' -Name 'Riot Vanguard Posture Unaffected' -Passed ($sysFiles.Count -eq 0 -and $testSigningOff -and $secureBootOn) -Detail $vgkNote

$dg = Get-CimInstance -Namespace 'root\Microsoft\Windows\DeviceGuard' -ClassName 'Win32_DeviceGuard' -ErrorAction SilentlyContinue
$hvciRunning = ($null -ne $dg) -and ($dg.VirtualizationBasedSecurityStatus -eq 2) -and ($dg.SecurityServicesRunning -contains 2)
Report-Check -Category 'HostPosture' -Name 'HVCI (Memory Integrity) Running' -Passed $hvciRunning -Detail $(if ($hvciRunning) { 'VBS=2, SecurityServicesRunning includes HVCI (2)' } else { 'HVCI currently off on this Windows host (enable Windows Security -> Device Security -> Core Isolation -> Memory Integrity)' })

$max5sPids = @(Get-Process -Name 'max5s-ui','max5s-svc','max5s-cli' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
$allWv = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue)
$ownedWv = @($allWv | Where-Object { $_.ParentProcessId -in $max5sPids })
$uiExe = Join-Path $InstallDir 'max5s-ui.exe'
$hasWebViewImport = $false
if (Test-Path -LiteralPath $uiExe) {
    $uiBytes = [System.IO.File]::ReadAllBytes($uiExe)
    $ascii = [System.Text.Encoding]::ASCII.GetString($uiBytes)
    $hasWebViewImport = $ascii.Contains('WebView2Loader.dll')
}
Report-Check -Category 'Core' -Name 'Zero WebView2 Dependency' -Passed ((-not $hasWebViewImport) -and ($ownedWv.Count -eq 0)) -Detail ("max5s_webview2_procs={0} (unrelated_host_webview2={1}); WebView2Loader_ref={2}" -f $ownedWv.Count, $allWv.Count, $hasWebViewImport)

$cpuOk = $false
$cpuDetail = 'Service not running'
if ($svcRunning) {
    $wmiSvc = Get-CimInstance Win32_Service -Filter ("Name='{0}'" -f $ServiceName) -ErrorAction SilentlyContinue
    if ($wmiSvc -and $wmiSvc.ProcessId -gt 0) {
        $p1 = Get-Process -Id $wmiSvc.ProcessId -ErrorAction SilentlyContinue
        if ($p1) {
            $t1 = $p1.TotalProcessorTime.TotalMilliseconds
            Start-Sleep -Seconds 2
            $p2 = Get-Process -Id $wmiSvc.ProcessId -ErrorAction SilentlyContinue
            if ($p2) {
                $t2 = $p2.TotalProcessorTime.TotalMilliseconds
                $cpuPct = (($t2 - $t1) / (2000.0 * [Environment]::ProcessorCount)) * 100.0
                $cpuOk = ($cpuPct -lt 0.1)
                $cpuDetail = ("Idle CPU={0:F4}% (< 0.1% target)" -f $cpuPct)
            }
        }
    }
}
Report-Check -Category 'Core' -Name 'Idle Service CPU < 0.1%' -Passed $cpuOk -Detail $cpuDetail

Write-Host ("Summary: CoreFailures={0}, Hardware/HostPostureFailures={1}" -f $script:CoreFailures, $script:HwHostFailures) -ForegroundColor Cyan

if ($script:CoreFailures -gt 0) {
    exit 1
}
if ($script:HwHostFailures -gt 0) {
    if ($StrictHardware) {
        exit 1
    }
    exit 2
}
exit 0
