<#
.SYNOPSIS
    Audits Track B kernel driver (drivers/max5s-ldac-a2dp) and libldac worker (crates/max5s-ldac-worker).
.DESCRIPTION
    Checks daily-driver isolation (0 .sys files in workspace), strict NonPagedPoolNx usage,
    clean-room zero-decoder compliance, and conditional WDK infverif / dumpbin checks on Dev VHDX.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot

Write-Host "=== Track B Kernel & libldac Clean-Room Audit ===" -ForegroundColor Cyan

# 1. Zero .sys files in default workspace
$sysFiles = Get-ChildItem -Path $RepoRoot -Recurse -Filter "*.sys" -ErrorAction SilentlyContinue
if ($sysFiles.Count -gt 0) {
    Write-Error "FAIL: Found unsigned/unexpected .sys files in repository: $($sysFiles.FullName -join ', ')"
    exit 1
}
Write-Host "[PASS] 0 .sys files present in default repository tree." -ForegroundColor Green

# 2. Strict NonPagedPoolNx / POOL_FLAG_NON_PAGED check in drivers/max5s-ldac-a2dp
$driverDir = Join-Path $RepoRoot "drivers\max5s-ldac-a2dp"
$badPool = Select-String -Path (Get-ChildItem -Path $driverDir -Recurse -Include *.c,*.cpp,*.h) -Pattern "\bNonPagedPool\b|\bNonPagedPoolExecute\b|ExAllocatePoolWithTag"
if ($badPool) {
    Write-Error "FAIL: Legacy/executable pool allocation found in Track B kernel source!"
    $badPool | Format-Table Path, LineNumber, Line
    exit 1
}
Write-Host "[PASS] Kernel source uses strictly POOL_FLAG_NON_PAGED / NonPagedPoolNx (zero executable pools)." -ForegroundColor Green

# 3. Clean-room zero-decoder check in crates/max5s-ldac-worker
$workerDir = Join-Path $RepoRoot "crates\max5s-ldac-worker"
$badDec = Select-String -Path (Get-ChildItem -Path $workerDir -Recurse -Include *.rs,*.c,*.h) -Pattern "ldacBT_decode|ldac_decode"
if ($badDec) {
    Write-Error "FAIL: Proprietary decoder symbol reference detected in max5s-ldac-worker!"
    exit 1
}
Write-Host "[PASS] Zero decoder symbols in max5s-ldac-worker (Apache-2.0 encoder only)." -ForegroundColor Green

# 4. Conditional WDK infverif & binary section checks (Dev VHDX only)
$infVerif = Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\Tools" -Recurse -Filter "infverif.exe" -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName
$infPath = Join-Path $driverDir "max5s_ldac_a2dp.inf"
if ($infVerif) {
    & $infVerif /u /w $infPath
    if ($LASTEXITCODE -ne 0) {
        Write-Error "FAIL: infverif.exe rejected $infPath"
        exit 1
    }
    Write-Host "[PASS] infverif.exe universal/declarative check passed." -ForegroundColor Green
} else {
    Write-Host "[SKIPPED] infverif.exe not installed on daily-driver host (run on isolated Dev VHDX with WDK)." -ForegroundColor Yellow
}

$sysOut = Get-ChildItem -Path $driverDir -Recurse -Filter "max5s_ldac_a2dp.sys" -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName
$dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
if ($sysOut -and $dumpbin) {
    $headers = & $dumpbin.Source /headers $sysOut | Out-String
    if ($headers -match "Execute Read Write") {
        Write-Error "FAIL: RWX section detected in $sysOut!"
        exit 1
    }
    Write-Host "[PASS] Zero RWX sections in compiled max5s_ldac_a2dp.sys." -ForegroundColor Green
} else {
    Write-Host "[SKIPPED] WDK .sys binary header audit (run on Dev VHDX after MSBuild)." -ForegroundColor Yellow
}
