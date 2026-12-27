# Track B WHCP / HLK Signing & Isolated Dev VHDX Audit Runbook

## 1. Prerequisites for Retail Windows 11 Kernel Distribution
- **Hardware-Backed EV Code Signing Certificate Required:** Standard OV certificates and **Azure Trusted Signing are ineligible** for Windows 11 kernel-mode driver signing and Microsoft Partner Center Hardware Dashboard submissions.
- **WHCP / HLK Certification:**
  1. Boot an isolated **dual-boot Windows 11 Dev VHDX** with Windows Driver Kit (WDK) installed and `bcdedit /set testsigning on` enabled **only on that Dev VHDX** (never on the daily-driver FA506IC OS volume).
  2. Build `drivers\max5s-ldac-a2dp\max5s_ldac_a2dp.vcxproj` (`Release|x64`).
  3. Run `powershell -ExecutionPolicy Bypass -File .\tools\audit-track-b.ps1` to verify:
     - `infverif.exe /u /w drivers\max5s-ldac-a2dp\max5s_ldac_a2dp.inf` (Universal + Declarative).
     - `dumpbin /headers` shows **zero RWX sections** (`NX/DEP` + `Control Flow Guard` enabled).
  4. Enable Driver Verifier HVCI Code Integrity checks on the Dev VHDX:
     ```powershell
     verifier.exe /flags 0x02000000 /driver max5s_ldac_a2dp.sys
     ```
  5. Verify live Sony LDAC A2DP negotiation on the Dev VHDX using `.\tools\verify-ldac-etw.ps1` (`BluetoothStack.wprp`: `Field 4 = 0xFF`, `Field 5 = 0x012D`, `Field 6 = 0xAA`).
  6. Run the Windows Hardware Lab Kit (HLK) Bluetooth Audio & Device.Fundamentals playlist, sign the HLK `.hlkx` package with your HSM-backed EV certificate, and submit to Microsoft Partner Center for attestation/WHCP counter-signing.

## 2. Clean-Room & Daily-Driver Isolation Guarantees
- Root `Cargo.toml` excludes `crates/max5s-ldac-worker` from default daily-driver builds.
- Daily-driver installer deploys **zero** `.sys` drivers, preserving UEFI Secure Boot, HVCI, and Riot Vanguard (`vgk.sys`).
- `crates/max5s-ldac-worker` contains zero decoder code and uses only the Apache-2.0 Sony AOSP `libldac` encoder ABI.
