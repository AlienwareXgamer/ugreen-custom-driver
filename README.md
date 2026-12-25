# Ugreen custom Driver (`ugreen-max5s-studio`)

Windows 11–accepted LDAC Audio Controller, Automatic Bluetooth Firmware Manager, Real-Time 16-Band Parametric EQ sAPO, and Native `eframe`/`egui` Desktop Control Interface for the **UGREEN Studio Max5s (`HP208`, JieLi `JL7083F`)** over **Intel AX210 (`AX210NGW`)**.

## Windows 11 Compliance
- **Zero unsigned `.sys` kernel drivers** (uses signed Alternative A2DP Driver `AltA2DP.sys` for LDAC transport).
- **Secure Boot ON, HVCI (Memory Integrity) Running, `TESTSIGNING OFF`**, and full Riot Vanguard (`vgk.sys`) compatibility.
- **User-mode EFX sAPO (`max5s_eq_apo.dll`)** with `/MANIFEST:NO`, zero-allocation `f64` Cytomic TPT SVF DSP, and `audiodg.exe` 2-fault/60s auto-restore watchdog.

## Quick Start
```powershell
# Build release binaries
cargo build --workspace --release

# Read-only hardware & endpoint scan
cargo run -p max5s-svc --release -- bt-scan

# Decode Android UgreenAudio btsnoop_hci.log to verify HP208 opcodes
cargo run -p max5s-svc --release -- decode-btsnoop C:\path\to\btsnoop_hci.log

# Check Intel AX210 hygiene
cargo run -p max5s-svc --release -- ax210-check

# Launch native desktop console
cargo run -p max5s-ui --release

# Emergency atomic rollback of all OS/HFP/FX changes
cargo run -p max5s-svc --release -- restore
```
