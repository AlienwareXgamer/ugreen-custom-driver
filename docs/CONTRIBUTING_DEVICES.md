# Contributing Device Profiles & AutoEQ Presets

## 1. Adding a Bluetooth / USB Audio Device Profile (`config/devices/*.json`)
1. Capture an Android `btsnoop_hci.log` while toggling features in the vendor companion app and decode it:
   ```powershell
   cargo run -p max5s-svc -- decode-btsnoop C:\path\to\btsnoop_hci.log
   ```
2. Author a `schema_version: 2` JSON profile matching [device_profile.v2.schema.json](../schemas/device_profile.v2.schema.json).
   - **Rule:** Never mark `"verified": true` on an opcode unless you observed the exact bytes and confirmed ACK on physical hardware.
3. Validate locally before opening a PR:
   ```powershell
   cargo run -p max5s-cli -- device validate config/devices/your_device.json
   ```

## 2. Adding an AutoEQ / Equalizer APO Preset (`config/presets/*.txt`)
1. Export your preset in Equalizer APO `.txt` format (`Preamp:` + `Filter N: ON PK|LSC|HSC Fc ... Gain ... Q ...`).
2. Validate clamping, finite bounds, and soft-clipper safety locally:
   ```powershell
   cargo run -p max5s-cli -- eq validate config/presets/your_preset.txt
   ```
