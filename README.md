# Ugreen custom Driver (`v5.2.0`)

Windows 11–accepted **LDAC Audio Controller**, **Automatic Bidirectional Bluetooth Firmware Manager**, **Real-Time 16-Band Parametric EQ EFX sAPO**, **Safe Audio Overdrive Engine**, **Session 1 AOC 24G50Z DDC/CI Monitor Sync**, **Multi-Vendor Protocol SDK**, and **Native `eframe`/`egui` (`glow`) Desktop Console** for the **UGREEN Studio Max5s (`HP208`, JieLi `JL7083F`)** over **Intel AX210 (`AX210NGW`)**.

---

## Architecture & Workspace Layout

### Default Daily-Driver Workspace (`Cargo.toml`)
100% pure Rust (`x86_64-pc-windows-msvc`, `+crt-static`, `panic = "abort"`, LTO):
- `crates/max5s-proto` — `UG1` RFCOMM, JieLi `RCSP`, `UsbHidFeatureFramer` & Multi-Vendor `ProtocolFramer` SDK (`schema_version: 2`).
- `crates/max5s-ipc` — Closed IPC schema, SDDL ACL constants, `StateJournal` atomic rollback, `PortableProfile`, and Ed25519 + SHA-256 updater verification.
- `crates/max5s-dsp` — Zero-allocation `f64` 16-band Cytomic TPT SVF PEQ, Auto-Preamp, BS2B Crossfeed, Dynamic Loudness shelves, L/R trim, Acoustic Overdrive, piecewise `tanh` soft-clipper, NaN/Inf safety tripwire, and cache-aligned Seqlock blocks.
- `crates/max5s-apo` — User-mode Windows 11 EFX sAPO COM DLL (`max5s_eq_apo.dll`, `/MANIFEST:NO`, static CRT, `VirtualLock` pinned state, zero RWX sections).
- `crates/max5s-svc` — Privileged service (`max5s-svc.exe`): Classic A2DP LDAC + Windows 11 LE Audio (`LC3`/`TMAP`) + USB-C transport detection, adaptive HFP Stereo-Lock, `audiodg.exe` 2-fault/60s watchdog, Windows 11 24H2–27H2+ Drift Guard, PII-scrubbed diagnostics, WASAPI loopback calibrator, and `bt-scan` / `decode-btsnoop`.
- `crates/max5s-ui` — Pure-Rust `eframe`/`egui` (`glow`, `0 Hz` idle repaints, zero WebView2) console + Session 1 DDC/CI monitor worker (`dxva2.dll`).
- `crates/max5s-cli` — Headless automation CLI (`max5s-cli.exe`) over `\\.\pipe\Max5sStudioSvc`, including `device validate` and `eq validate`.

### Isolated Track B Kernel Architecture *(Excluded from Default Builds)*
- `drivers/max5s-ldac-a2dp/` — Clean-room C++20 WDK KMDF + ACX + `BthPort` L2CAP (`PSM 0x0019`) source (strictly `POOL_FLAG_NON_PAGED`).
- `crates/max5s-ldac-worker/` — Isolated Rust + C11 Apache-2.0 Sony AOSP `libldac` encoder/ABR worker (`990 <-> 660 kbps` 3-DH5 SDU packetizer).

---

## Windows 11 Security & Acceptance
- **Daily-driver builds ship ZERO `.sys` kernel drivers**, never enable `testsigning on`, and never modify `AltA2DP.sys`, `ibtusb.sys`, `BthUSB.sys`, `BthPort.sys`, or `VALORANT-Win64-Shipping.exe`.
- Designed for full compatibility with **UEFI Secure Boot**, **HVCI (Memory Integrity)**, and **Riot Vanguard (`vgk.sys`)**. *(Note: Ensure Memory Integrity / VBS is enabled in Windows Security on hosts where it is currently off; retail Track B `.sys` distribution requires isolated Dev VHDX WDK verification, HSM EV Code Signing, and Microsoft WHCP/HLK certification.)*

---

## Quick Start

```powershell
# Build release binaries
cargo build --workspace --release

# Read-only Bluetooth (Classic + BLE) & Core Audio endpoint scan
.\target\release\max5s-svc.exe bt-scan

# Decode an Android UgreenAudio btsnoop_hci.log capture to verify HP208 opcodes
.\target\release\max5s-svc.exe decode-btsnoop C:\path\to\btsnoop_hci.log

# Check Intel AX210 Wi-Fi band, USB power, and AVRCP hygiene
.\target\release\max5s-svc.exe ax210-check

# Verify loopback transfer accuracy (target <= +-0.05 dB)
.\target\release\max5s-svc.exe audio-calibrate

# Validate schema v2 device profile or AutoEQ preset
.\target\release\max5s-cli.exe device validate config/devices/ugreen_max5s_hp208.json
.\target\release\max5s-cli.exe eq validate config/presets/max5s_reference_flat.txt

# Launch native desktop console (0 Hz idle, OpenGL)
.\target\release\max5s-ui.exe

# Emergency atomic rollback of all OS/HFP/FX/monitor changes
.\target\release\max5s-svc.exe restore
```

---

## Production Deployment & Verification (`scripts/`)

```powershell
# Atomic elevated deploy to C:\Program Files\Max5sStudio (add -DryRun to preview)
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\deploy.ps1

# Re-run live deployment, ACL, pipe, telemetry, security & footprint verification
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify-live-deploy.ps1

# Complete zero-residue uninstall (reverts state_journal.json and bounces AudioSrv cleanly)
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1
```

---

## Audits, Runbooks & Notices
- [Daily Use & Patch Tuesday Guide](./docs/DAILY_USE_GUIDE.md)
- [Final v5.2.0 End-to-End Sign-Off Audit](./docs/audits/v5-release-audit.md)
- [Track B WHCP / HLK Signing & Dev VHDX Runbook](./docs/TRACK_B_WHCP_HLK_AUDIT.md)
- [Contributing Device Profiles & AutoEQ Presets](./docs/CONTRIBUTING_DEVICES.md)
- [Third-Party Notices (Apache-2.0 Sony AOSP libldac)](./THIRD_PARTY_NOTICES.md)

## Atomic Deployment & Studio Console (`v5.2.0`)

- **Native Console (`max5s-ui.exe`):** Built with `windows_subsystem = "windows"` and `CREATE_NO_WINDOW` (zero console flashes), `glow` OpenGL iGPU rendering, `0 Hz` idle repaints, 4-tier responsive layout (`760×760` through `2560×1440` @ `85%–130%` zoom), interactive 16-band Bode EQ + BS2B + Dynamic Loudness + L/R Trim, Session-1 DDC/CI monitor control with HDR VCP guard, 3-subtab Diagnostics center, and an **Auto-Start with Windows** toggle in Settings.
- **Deploy / Verify / Uninstall (Administrator PowerShell):**

```powershell
# Deploy release binaries, Allow-only ACLs, COM EFX sAPO, and Max5sStudioSvc
powershell -ExecutionPolicy Bypass -File .\scripts\deploy.ps1

# Verify live deployment and security posture
powershell -ExecutionPolicy Bypass -File .\scripts\verify-live-deploy.ps1

# Zero-residue atomic uninstall and rollback
powershell -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1
```
