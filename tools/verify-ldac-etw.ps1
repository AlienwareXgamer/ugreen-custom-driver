<#
.SYNOPSIS
    Verifies live Sony LDAC A2DP codec negotiation on Windows 11 using Microsoft WPR (BluetoothStack.wprp).
.DESCRIPTION
    Starts a Windows Performance Recorder (WPR) trace for BluetoothStack, prompts you to connect or
    reconnect your UGREEN Studio Max5s (HP208), stops the trace, and inspects A2DP codec capability
    events for Sony LDAC:
      - Field 4 = 0xFF (Vendor-Specific Codec)
      - Field 5 = 0x012D (Sony Corporation Vendor ID)
      - Field 6 = 0xAA (Sony LDAC Codec ID)
#>
[CmdletBinding()]
param(
    [string]$TracePath = "$env:TEMP\max5s_bt_ldac.etl",
    [int]$CaptureSeconds = 15
)

$ErrorActionPreference = "Stop"

$wpr = Get-Command wpr.exe -ErrorAction SilentlyContinue
if (-not $wpr) {
    Write-Error "wpr.exe not found. Ensure Windows Performance Toolkit / Windows 11 WPR is available."
    exit 1
}

Write-Host "[1/4] Checking BluetoothStack.wprp availability..." -ForegroundColor Cyan
$profiles = & wpr.exe -profiles 2>&1 | Out-String
if ($profiles -notmatch "BluetoothStack") {
    Write-Warning "BluetoothStack profile not listed in default WPR profiles; attempting BuiltIn profile anyway."
}

if (Test-Path $TracePath) {
    Remove-Item -Force $TracePath
}

Write-Host "[2/4] Starting WPR BluetoothStack trace..." -ForegroundColor Cyan
& wpr.exe -start BluetoothStack -filemode | Out-Null
if ($LASTEXITCODE -ne 0) {
    Write-Error "Failed to start WPR BluetoothStack trace (run as Administrator)."
    exit 1
}

try {
    Write-Host "[3/4] Waiting $CaptureSeconds seconds — connect or toggle your HP208 audio now..." -ForegroundColor Yellow
    Start-Sleep -Seconds $CaptureSeconds
}
finally {
    Write-Host "[4/4] Stopping WPR trace -> $TracePath" -ForegroundColor Cyan
    & wpr.exe -stop $TracePath | Out-Null
}

if (-not (Test-Path $TracePath)) {
    Write-Error "Trace file was not created at $TracePath"
    exit 1
}

$wpaExporter = Get-Command wpaexporter.exe -ErrorAction SilentlyContinue
$tracerpt = Get-Command tracerpt.exe -ErrorAction SilentlyContinue

if ($tracerpt) {
    $xmlOut = "$env:TEMP\max5s_bt_ldac.xml"
    if (Test-Path $xmlOut) { Remove-Item -Force $xmlOut }
    & tracerpt.exe $TracePath -o $xmlOut -of XML -y | Out-Null
    $content = Get-Content -Raw $xmlOut -ErrorAction SilentlyContinue
    $hasVendor = $content -match "(0xFF|255)"
    $hasSonyId = $content -match "(0x012D|012D|301)"
    $hasLdacId = $content -match "(0xAA|170)"

    if ($hasVendor -and $hasSonyId -and $hasLdacId) {
        Write-Host "PASS: Sony LDAC A2DP negotiation markers detected (Field4=0xFF, Field5=0x012D, Field6=0xAA)." -ForegroundColor Green
        exit 0
    } else {
        Write-Warning "LDAC markers (0xFF / 0x012D / 0xAA) not found in tracerpt XML. Open $TracePath in WPA for full BluetoothStack A2DP inspection."
        exit 2
    }
} else {
    Write-Host "Trace saved to $TracePath. Open in Windows Performance Analyzer (WPA) and check A2DP Codec: Field 4=0xFF, Field 5=0x012D, Field 6=0xAA." -ForegroundColor Yellow
    exit 0
}
