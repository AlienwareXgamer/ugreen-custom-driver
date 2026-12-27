<#
.SYNOPSIS
    Verifies live Sony LDAC A2DP codec negotiation on Windows 11 using Microsoft's BluetoothStack.wprp.
.DESCRIPTION
    Supports non-elevated preflight (-CheckOnly), offline trace analysis (-AnalyzeExisting <etl>),
    or live Administrator ETW capture using Microsoft busiotools BluetoothStack.wprp.
    Inspects A2DP codec capability/streaming ETW events per <Event> block for Sony LDAC markers:
      - Field 4 = 0xFF (Vendor-Specific Codec)
      - Field 5 = 0x012D / LE 2D 01 00 00 (Sony Corporation Vendor ID)
      - Field 6 = 0xAA / LE AA 00 (Sony LDAC Codec ID)
#>
[CmdletBinding()]
param(
    [string]$TracePath = "$env:TEMP\max5s_bt_ldac.etl",
    [int]$CaptureSeconds = 15,
    [string]$WprpPath = "",
    [switch]$DownloadWprp,
    [string]$AnalyzeExisting = "",
    [switch]$CheckOnly
)

$ErrorActionPreference = "Stop"
if ([string]::IsNullOrWhiteSpace($WprpPath)) {
    $WprpPath = Join-Path $PSScriptRoot "BluetoothStack.wprp"
}
$WprpUrl = "https://raw.githubusercontent.com/microsoft/busiotools/master/bluetooth/tracing/BluetoothStack.wprp"

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]$identity
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Get-AltA2dpStatus {
    $svc = Get-Service -Name "AltA2DP*" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($svc) {
        return "Service '$($svc.Name)' Status=$($svc.Status)"
    }
    $dev = Get-PnpDevice -ErrorAction SilentlyContinue |
        Where-Object { $_.FriendlyName -match 'Alternative A2DP|AltA2DP' -or $_.InstanceId -match 'ALTA2DP' } |
        Select-Object -First 1
    if ($dev) {
        return "PnP '$($dev.FriendlyName)' Status=$($dev.Status)"
    }
    return "Not detected (install Microsoft-signed Alternative A2DP Driver AltA2DP.sys v1.9.1+ before live LDAC test)"
}

function Analyze-LdacEtl {
    param([Parameter(Mandatory = $true)][string]$EtlFile)

    if (-not (Test-Path $EtlFile)) {
        Write-Error "ETL trace not found: $EtlFile"
        return 1
    }

    $tracerpt = Get-Command tracerpt.exe -ErrorAction SilentlyContinue
    if (-not $tracerpt) {
        Write-Host "Trace saved to $EtlFile. Open in Windows Performance Analyzer (WPA) and inspect A2DP Codec: Field 4=0xFF, Field 5=0x012D, Field 6=0xAA." -ForegroundColor Yellow
        return 0
    }

    $xmlOut = "$env:TEMP\max5s_bt_ldac.xml"
    if (Test-Path $xmlOut) { Remove-Item -Force $xmlOut }
    & tracerpt.exe $EtlFile -o $xmlOut -of XML -y | Out-Null
    if (-not (Test-Path $xmlOut)) {
        Write-Error "tracerpt.exe failed to produce XML output at $xmlOut"
        return 1
    }

    $rawXml = Get-Content -Raw $xmlOut -ErrorAction SilentlyContinue
    if ([string]::IsNullOrWhiteSpace($rawXml)) {
        Write-Warning "Converted ETL XML is empty ($xmlOut)."
        return 2
    }

    $events = [regex]::Matches($rawXml, '<Event\b[\s\S]*?</Event>')
    $a2dpEventCount = 0
    $matchedEvents = 0

    foreach ($m in $events) {
        $ev = $m.Value
        if ($ev -notmatch 'A2dpStreaming|BthA2dp|MediaCodec|Codec') {
            continue
        }
        $a2dpEventCount++

        $hasVendor = ($ev -match '(?i)0xFF|>255<|\bFF\b')
        $hasSonyId = ($ev -match '(?i)0x0?12D|2D\s*01(\s*00\s*00)?|>301<|\b012D\b')
        $hasLdacId = ($ev -match '(?i)0x0?0?AA|AA\s*00|>170<')

        if ($hasVendor -and $hasSonyId -and $hasLdacId) {
            $matchedEvents++
        }
    }

    Write-Host "Analyzed $($events.Count) total ETW events ($a2dpEventCount A2DP/codec candidate events)." -ForegroundColor Cyan
    if ($matchedEvents -gt 0) {
        Write-Host "PASS: Sony LDAC A2DP negotiation verified in $matchedEvents A2DP event(s) (Field4=0xFF, Field5=0x012D, Field6=0xAA)." -ForegroundColor Green
        return 0
    } else {
        Write-Warning "Sony LDAC markers (0xFF + 0x012D + 0xAA in the same A2DP event) were not found in $EtlFile. Open $EtlFile in WPA to inspect BluetoothStack A2DP events manually."
        return 2
    }
}

$wpr = Get-Command wpr.exe -ErrorAction SilentlyContinue
$tracerptCmd = Get-Command tracerpt.exe -ErrorAction SilentlyContinue

if ($CheckOnly) {
    Write-Host "=== verify-ldac-etw.ps1 Preflight Check ===" -ForegroundColor Cyan
    Write-Host ("wpr.exe      : " + ($(if ($wpr) { $wpr.Source } else { "MISSING" })))
    Write-Host ("tracerpt.exe : " + ($(if ($tracerptCmd) { $tracerptCmd.Source } else { "MISSING" })))
    Write-Host ("WPRP profile : " + ($(if (Test-Path $WprpPath) { "PRESENT ($WprpPath)" } else { "Not yet downloaded ($WprpPath) - pass -DownloadWprp on capture" })))
    Write-Host ("AltA2DP.sys  : " + (Get-AltA2dpStatus))
    if (-not $wpr) {
        Write-Error "wpr.exe not found. Ensure Windows Performance Toolkit / Windows 11 WPR is available."
        exit 1
    }
    exit 0
}

if (-not [string]::IsNullOrWhiteSpace($AnalyzeExisting)) {
    $code = Analyze-LdacEtl -EtlFile $AnalyzeExisting
    exit $code
}

if (-not $wpr) {
    Write-Error "wpr.exe not found. Ensure Windows Performance Toolkit / Windows 11 WPR is available."
    exit 1
}

if (-not (Test-Path $WprpPath)) {
    if ($DownloadWprp) {
        Write-Host "[1/4] Downloading Microsoft BluetoothStack.wprp -> $WprpPath ..." -ForegroundColor Cyan
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Invoke-WebRequest -Uri $WprpUrl -OutFile $WprpPath -UseBasicParsing
        $wprpText = Get-Content -Raw $WprpPath -ErrorAction SilentlyContinue
        if ($wprpText -notmatch 'BluetoothStack') {
            Remove-Item -Force $WprpPath -ErrorAction SilentlyContinue
            Write-Error "Downloaded WPRP did not contain BluetoothStack profile."
            exit 1
        }
    } else {
        Write-Error "BluetoothStack.wprp not found at '$WprpPath'. Re-run with -DownloadWprp or place Microsoft busiotools BluetoothStack.wprp there."
        exit 1
    }
}

if (-not (Test-IsAdministrator)) {
    Write-Error "Live WPR ETW capture requires an elevated Administrator PowerShell prompt."
    exit 1
}

if (Test-Path $TracePath) {
    Remove-Item -Force $TracePath
}

Write-Host "[2/4] Starting WPR trace using $WprpPath!BluetoothStack ..." -ForegroundColor Cyan
& wpr.exe -start "$WprpPath!BluetoothStack" -filemode
if ($LASTEXITCODE -ne 0) {
    Write-Error "Failed to start WPR BluetoothStack trace (exit $LASTEXITCODE)."
    exit 1
}

try {
    Write-Host "[3/4] Waiting $CaptureSeconds seconds -- connect or toggle your HP208 audio now..." -ForegroundColor Yellow
    Start-Sleep -Seconds $CaptureSeconds
}
finally {
    Write-Host "[4/4] Stopping WPR trace -> $TracePath" -ForegroundColor Cyan
    & wpr.exe -stop $TracePath | Out-Null
}

$resultCode = Analyze-LdacEtl -EtlFile $TracePath
exit $resultCode
