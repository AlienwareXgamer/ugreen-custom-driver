# Ugreen custom Driver (`Max5sStudio`) — Daily Use Guide

User-mode control console, automatic Bluetooth firmware manager, safe Audio Overdrive, and 16-band Parametric EQ EFX sAPO for the **UGREEN Studio Max5s (`HP208`, JieLi `JL7083F`)** over **Intel AX210 (`AX210NGW`)** on **Windows 11**.

---

## 1. First-Time Install & Hardware Setup

### A. Build & Deploy (Elevated PowerShell)
```powershell
cargo build --workspace --release
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\deploy.ps1
```
What `deploy.ps1` does atomically:
1. Attempts a Windows System Restore Point.
2. Unlocks any prior `max5s_eq_apo.dll` by stopping `Max5sStudioSvc` and cleanly bouncing `AudioEndpointBuilder` + `AudioSrv`.
3. Deploys user-mode binaries (`max5s-svc.exe`, `max5s-ui.exe`, `max5s-cli.exe`, `max5s_eq_apo.dll`) to `C:\Program Files\Max5sStudio\` (`0` `.sys` files) and configuration to `C:\ProgramData\Max5sStudio\`.
4. Applies Allow-only `icacls` (`LOCAL SERVICE` + LPAC `S-1-15-2-1`/`S-1-15-2-2` RX on the install directory; `SYSTEM` + `Administrators` Full on `ProgramData`).
5. Registers COM APO `{A8F5E102-7D3B-4B9E-9F11-885544332211}`, starts `Max5sStudioSvc` (`LocalSystem`), creates Medium-IL logon task `Max5sStudioTray` (`--minimized`, zero UAC prompt), binds active `HP208` endpoints (when connected), and runs `scripts\verify-live-deploy.ps1`.

### B. Verify Live `HP208` Opcodes & Signed LDAC Transport
Because stock `config/hp208_opcodes.json` ships write-locked (`"verified": false`) so no unverified byte is ever transmitted to `JL7083F` firmware:
1. Pair & turn on your **UGREEN Studio Max5s (`HP208`)**, then run:
   ```powershell
   & 'C:\Program Files\Max5sStudio\max5s-svc.exe' bt-scan
   ```
2. Toggle LDAC, ANC levels 1–5, Transparency, Adaptive, Game Mode, Spatial Audio, Multipoint, Voice Prompts, and Custom EQ in the Android **UgreenAudio** (`com.ugreen.iot`) app with Bluetooth HCI snoop logging enabled, then decode the capture:
   ```powershell
   & 'C:\Program Files\Max5sStudio\max5s-svc.exe' decode-btsnoop C:\path\to\btsnoop_hci.log --out C:\ProgramData\Max5sStudio\hp208_opcodes.json
   ```
3. Install the Microsoft-signed **Alternative A2DP Driver** (`AltA2DP.sys` v1.9.1+) and verify live Sony LDAC A2DP framing (`Field 4 = 0xFF`, `Field 5 = 0x012D`, `Field 6 = 0xAA`):
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File 'C:\Program Files\Max5sStudio\tools\verify-ldac-etw.ps1' -DownloadWprp
   ```
4. Ensure **Core Isolation -> Memory Integrity (HVCI)** is turned ON in **Windows Security -> Device Security** alongside **UEFI Secure Boot** (`TESTSIGNING` remains `OFF`).

---

## 2. Normal Daily Usage

- **Background Tray Console (`0%` Idle CPU / Zero UAC):** `Max5sStudioTray` launches `max5s-ui.exe --minimized` at logon via `Max5sStudioSvc` (`\\.\pipe\Max5sStudioSvc`) using `TokenLinkedToken` verification—zero UAC prompts and zero `msedgewebview2.exe` processes.
- **Wireless Music Mode (`BT LDAC 990k`):**
  - Keep **Intel AX210 Wi-Fi on 5 GHz or 6 GHz** (check in **AX210 & Diagnostics** tab or `max5s-svc.exe ax210-check`) so 2.4 GHz coexistence does not degrade `3-DH5` modulation (46.9% airtime) to `2-DH5` (70.3% airtime).
  - Keep **Multipoint = OFF** when using **LDAC 990 kbps HQ**.
  - When host 16-band EFX sAPO PEQ is active, keep the headphone's **Custom Flat `0 dB`** onboard EQ slot selected to avoid `-6 dB` stock attenuation and unlock clean headroom.
  - Enable **HFP Stereo-Lock** if voice chat apps would otherwise drop Bluetooth A2DP stereo to 16 kHz HFP mono (requires a separate USB/laptop mic).
- **USB-C Wired Gaming Mode:**
  - Plugging USB-C into the `HP208` powers off Bluetooth automatically. `max5s-svc` detects the transition from `BTHENUM\...` to `USB\...`, pauses Bluetooth SPP/BLE writes cleanly, and keeps the host 16-band Cytomic TPT SVF EFX sAPO + `0 dB` soft-clipper active on the USB-C endpoint (`Low-Latency Gaming` engages `IAudioClient3` minimal buffering + MMCSS `Pro Audio`).
- **AutoEQ Presets:** Drag and drop any Equalizer APO / AutoEQ / Squiglink `.txt` file onto **Unified EQ Studio**, verify the live `20 Hz – 20 kHz` Bode response curve and Auto-Preamp calculation, and adjust L/R peaks safely beneath the piecewise `tanh` soft-clipper (`T = 0.944`, `C = 0.982`).

---

## 3. Updating After Windows Patch Tuesday or Feature Updates

Major Windows updates can clear `FxProperties`, erode ACLs, or reset `USB\VID_8087` `EnhancedPowerManagementEnabled`. Run:
```powershell
& 'C:\Program Files\Max5sStudio\max5s-svc.exe' --journal C:\ProgramData\Max5sStudio\state_journal.json health-check
```
If drift is reported:
```powershell
& 'C:\Program Files\Max5sStudio\max5s-svc.exe' --journal C:\ProgramData\Max5sStudio\state_journal.json heal
```
Or re-run an elevated deployment cleanly (existing verified `hp208_opcodes.json` is preserved automatically unless `-ForceOverwriteConfig` is passed):
```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\deploy.ps1
```

---

## 4. Emergency Rollback & Zero-Residue Uninstall

- **Revert OS/Endpoint/Radio Mutations Only (keep app installed):**
  ```powershell
  & 'C:\Program Files\Max5sStudio\max5s-svc.exe' --journal C:\ProgramData\Max5sStudio\state_journal.json restore
  ```
  *(Automatically triggered as well if `audiodg.exe` hits 2 faults within 60 seconds.)*
- **Complete Zero-Residue Removal (Elevated PowerShell):**
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1
  ```
  Use `-KeepConfig` if you want to preserve `C:\ProgramData\Max5sStudio\hp208_opcodes.json` across reinstalls.
