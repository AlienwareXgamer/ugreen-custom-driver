# Ugreen custom Driver (`v5.2.0`) — Final End-to-End Systems Sign-Off Audit

**Audit Date:** 2026-12-27  
**Program:** v5.0+ Final Horizon & Comprehensive Audit Program (`Phases V0–V4`)  
**Branch Lineage:** `main @ 3306583` -> `audit/v5-preflight-hardening` -> `feat/v5-track-b-kernel-ldac` -> `feat/v5-1-le-audio-sdk` -> `feat/v5-2-ops-supply-chain` -> `main`  
**Target Stack:** `Ugreen custom Driver` (`crates/max5s-proto`, `crates/max5s-ipc`, `crates/max5s-dsp`, `crates/max5s-apo`, `crates/max5s-svc`, `crates/max5s-ui`, `crates/max5s-cli`) + Isolated Track B (`drivers/max5s-ldac-a2dp/`, `crates/max5s-ldac-worker`)

---

## 1. Traceable End-to-End Sign-Off Matrix (Verified in Phase V4)

| Domain | Check | Command / Verification Evidence | Verdict |
| :--- | :--- | :--- | :--- |
| Formatting (Workspace) | `rustfmt` compliance | `cargo fmt --all -- --check` -> exit `0` | **PASS** |
| Linting (Workspace) | Strict Clippy lints | `cargo clippy --workspace --all-targets -- -D warnings` -> exit `0` (0 warnings) | **PASS** |
| Test Suite (Workspace) | Unit, integration, fuzz & chaos tests | `cargo test --workspace` -> **50 passed, 0 failed** (`max5s-apo`: 1, `max5s-cli`: 0, `max5s-dsp`: 9, `max5s-ipc`: 6, `max5s-proto`: 11, `max5s-svc`: 22, `max5s-ui`: 1) | **PASS** |
| Release Build (Daily-Driver) | LTO + `panic="abort"` + `+crt-static` | `cargo build --workspace --release` -> exit `0` (`max5s-svc.exe`: 868,864 B; `max5s-ui.exe`: 3,788,288 B; `max5s-cli.exe`: 785,408 B; `max5s_eq_apo.dll`: 104,960 B) | **PASS** |
| Track B FFI Worker (Isolated) | `fmt`, `clippy -D warnings`, `test` | `cargo ... --manifest-path crates/max5s-ldac-worker/Cargo.toml` -> exit `0`, **4 passed, 0 failed** | **PASS** |
| Track B Isolation & Licensing | Kernel pool/decoder/`0 .sys` check | `.\tools\audit-track-b.ps1` -> exit `0`: `0` `.sys` files in repo, `POOL_FLAG_NON_PAGED`/`NonPagedPoolNx` only, `0` decoder symbols (`infverif`/WDK checks `[SKIPPED]` locally) | **PASS (Static)** |
| PE Binary Audit (`max5s_eq_apo.dll`) | Static CRT, `/MANIFEST:NO`, zero RWX | MSVC `dumpbin /dependents` -> `kernel32.dll` only (zero `VCRUNTIME140`/`ucrtbase`); `dumpbin /headers` -> `Resource Directory = 0 [0]`, `DLL characteristics = 0x0160` (HEVA, Dynamic Base, NX), 6 sections (zero RWX) | **PASS** |
| PE Binary Audit (`max5s-ui.exe`) | Zero WebView2 / Node / Python / C# | MSVC `dumpbin /dependents` -> Win32 + `OPENGL32.dll` + `dxva2.dll` + `dwmapi.dll` + `uxtheme.dll` (zero `WebView2Loader.dll`); source scan: `0` `request_repaint` hits, `0` WebView2 hits | **PASS** |
| Production Code Hygiene | Zero panics/stubs outside tests | Scan of 39 non-test `.rs` source files across all 8 crates -> `0` `.unwrap()`, `.expect(`, `TODO`, or `FIXME` hits outside test modules | **PASS** |
| CI Workflows & Supply Chain | Node 24 / SHA pinning / zero injection | Scan of 4 `.github/workflows/*.yml` files -> `0` `node20`, `@v[0-9]`, or `${{ github.event.* }}` hits | **PASS** |
| Local `cargo-audit` / `cargo-deny` | Local CLI availability | `Get-Command cargo-audit, cargo-deny` -> **NOT INSTALLED** locally in `PATH` (`deny.toml` + `security-audit.yml` execute remotely on CI) | **CI-GATED** |
| Live BT & Endpoint Probe | Read-only hardware & audio scan | `.\target\release\max5s-svc.exe bt-scan` -> exit `0`, paired `UGREEN Studio Max5s [TARGET HP208]` (`c8:8a:9a:1f:83:ed-ec:1a:c3:03:bc:4a`), 1 BLE device, 2 render endpoints | **PASS** |
| Live Loopback Calibration | Stepped transfer accuracy & limiter safety | `.\target\release\max5s-svc.exe audio-calibrate` -> exit `0`, `Max |err|: 0.0000 dB \| Limiter Pumping: false \| NaN Faults: 0 \| Result: PASS` | **PASS** |
| Live AX210 Hygiene Probe | Radio & AVRCP inspection | `.\target\release\max5s-svc.exe ax210-check` -> exit `0`, `Active HP208 Link: Disconnected`, `AVRCP DisableAbsoluteVolume: false` | **PASS** |
| SDK v2 Profile Validation | Schema v2 + `write_verified` safety | `max5s-cli device validate` -> `ugreen_max5s_hp208.json` & `ugreen_max5c_hp203.json` exit `0` (`write_verified: false`) | **PASS** |
| AutoEQ Preset Validation | Bounds, clamping & preamp safety | `max5s-cli eq validate config/presets/max5s_reference_flat.txt` -> exit `0` (`3 bands, Preamp -1.50 dB (peak 0.503)`) | **PASS** |
| Host Secure Boot & VBS/HVCI | Live Windows 11 firmware posture | `Confirm-SecureBootUEFI` = `True`; `Win32_DeviceGuard` `VirtualizationBasedSecurityStatus = 0`, `SecurityServicesRunning = {0}` | **HOST ACTION NEEDED** |

> **Honesty Note on Runtime Telemetry:** `msedgewebview2` count on the host was `12` from unrelated Windows background software; `dumpbin /dependents` confirms `max5s-ui.exe` links zero WebView2 runtime libraries. Also note MSVC linker emits informational `LNK4104` on `DllCanUnloadNow`/`DllGetClassObject` exports for `max5s_eq_apo.dll` without failing `-D warnings`.

---

## 2. Consolidated Resolved Audit Findings (`Phases V0–V3`)

1. **Phase V0 — Baseline Hardening ([v5-phase-v0-baseline-audit.md](./v5-phase-v0-baseline-audit.md)):**
   - Upgraded CI actions to 40-char pinned Node 24/composite SHAs, added least-privilege `permissions: contents: read`, added `cargo fmt --all -- --check`, and replaced `Get-FileHash` in workflows with `.NET` SHA-256 hashing.
   - Enforced static CRT (`+crt-static`) in `.cargo/config.toml` and `lto = "fat"` + `panic = "abort"` + `strip = "symbols"` in `[profile.release]`.
   - Hardened `max5s-svc/src/pipe_server.rs` with `PIPE_REJECT_REMOTE_CLIENTS`, RAII `ImpersonationGuard`, `TokenElevationType`/`TokenLinkedToken` admin/SYSTEM checks, and SDDL parse unit tests.
   - Fixed COM lifetime drop order and `CoTaskMemFree` cleanup in `bt_scan.rs` and `endpoints.rs`.
   - Pinned APO DSP heap state via `VirtualLock`/`VirtualUnlock` in `max5s-apo` and verified `0` RT heap allocations via `CountingAlloc` in `crates/max5s-dsp/tests/zero_alloc.rs`.
   - Audited sibling workspace `ASUS TUF APPLICATION` read-only (left completely untouched) and documented root causes of its `0b35ad6` CI failure, debug `com_stress` timing issue, `BUFFER_SILENT` tail-clearing limit, and `UGREEN` transport classification ordering bug.
2. **Phase V1 — Track B Kernel LDAC Isolation ([v5-phase-v1-audit.md](./v5-phase-v1-audit.md)):**
   - Excluded `crates/max5s-ldac-worker` from default workspace builds and quarantined KMDF+ACX+`BthPort` L2CAP (`PSM 0x0019`) C++20 source inside `drivers/max5s-ldac-a2dp/`.
   - Verified strictly `POOL_FLAG_NON_PAGED`, Apache-2.0 Sony AOSP `libldac` encoder-only ABI + `THIRD_PARTY_NOTICES.md`, `1,007 B <= 1,008 B` 3-DH5 SDU packing, and `990 <-> 660 kbps` ABR fallback (`4` unit/FFI tests passing).
3. **Phase V2 — LE Audio (`LC3`/`TMAP`) & Multi-Vendor SDK ([v5-phase-v2-audit.md](./v5-phase-v2-audit.md)):**
   - Implemented transport-first endpoint classification separating `ClassicA2dp`, `LeAudioLc3`, `UsbC`, and `HdAudio`, ensuring Classic HFP Stereo-Lock never fires on LE Audio endpoints.
   - Added pluggable `ProtocolFramer` SDK (`ug1`, `rcsp`, `usb_hid_feature`), JSON Schema v2 (`schemas/device_profile.v2.schema.json`), `max5s-cli device validate`, dual `write_verified && opcode.verified` locking, and a 3,500-case (14,000-eval) `proptest` fuzz harness.
4. **Phase V3 — Supply-Chain, Feature-Update Drift & Community Governance ([v5-phase-v3-audit.md](./v5-phase-v3-audit.md)):**
   - Added `deny.toml` (`cargo-deny` v2), `.github/workflows/security-audit.yml`, `.github/workflows/validate-community-pr.yml`, CycloneDX SBOM + WinGet manifest automation in `release.yml`, and [CONTRIBUTING_DEVICES.md](../CONTRIBUTING_DEVICES.md).
   - Expanded `drift_guard.rs` for Windows 11 24H2–27H2+ feature-update drift across all 6 drift vectors with idempotent `heal_stack` chaos test coverage.
   - Added `max5s-cli eq validate` and shipped `config/presets/max5s_reference_flat.txt`.

---

## 3. Five-Dimension Final Audit Summary

1. **Static & Dependency Audit:** Clean across both the 7-crate default workspace (`fmt`, `clippy -D warnings`, `50` tests) and isolated `max5s-ldac-worker` (`fmt`, `clippy -D warnings`, `4` tests), with zero production `.unwrap()`, `.expect(`, `TODO`, or `FIXME` statements.
2. **Unsafe Code & FFI Justification Audit:** All Win32 COM, Named Pipe impersonation, `VirtualLock`/`VirtualUnlock`, registry, `dxva2.dll` physical monitor RAII wrappers, and Track B `libldac` C11 FFI calls use bounded buffer checks, explicit `// SAFETY:` comments, and RAII teardown.
3. **Security & Privilege Audit:** Hardened Named Pipe SDDL + token checks, RO/RW split Shared Memory SDDLs, write-through atomic `state_journal.json`, PII-redacted diagnostics, Ed25519 + SHA-256 updater verification, Node 24 SHA-pinned CI workflows, and dual `verified: bool` opcode locks.
4. **Performance & Footprint Audit:** Zero RT allocations in `PeqEngine::process_block`, zero `request_repaint` calls in `max5s-ui` (`0 Hz` idle), pure `eframe`/`egui` + OpenGL UI (`3.79 MB`, zero WebView2), and `104.96 KB` static-CRT `max5s_eq_apo.dll`.
5. **Hardware & Rollback Idempotency Audit:** Confirmed via chaos simulations (`bt-disconnect`, `usbc-hotplug`, `audiodg double-fault`, `dirty-journal`, `26H2 drift`) plus live `bt-scan` and `0.0000 dB` loopback self-calibration.

---

## 4. Honest Host & External Prerequisites Remaining

Before marking physical hardware production deployment or retail kernel distribution complete, four external/host items remain outside offline software scope:

1. **Enable Local Host VBS / HVCI (Memory Integrity):** Live `Win32_DeviceGuard` telemetry on this machine shows `VirtualizationBasedSecurityStatus = 0`. Enable **Memory Integrity (HVCI)** in *Windows Security -> Device security -> Core isolation* and reboot so HVCI is actively enforced alongside Secure Boot (`True`).
2. **Physical `HP208` Link + Android `btsnoop_hci.log` Verification:** Connect the powered-on UGREEN Studio Max5s (`HP208`), capture a live companion-app session on Android (`btsnoop_hci.log`), and run `max5s-svc decode-btsnoop <path>` to confirm exact command bytes before flipping `"verified": true` / `"write_verified": true` in [hp208_opcodes.json](../../config/hp208_opcodes.json) and [ugreen_max5s_hp208.json](../../config/devices/ugreen_max5s_hp208.json).
3. **Isolated Dual-Boot Dev VHDX WDK Build & WHCP/HLK Signing (Track B Only):** Execute [TRACK_B_WHCP_HLK_AUDIT.md](../TRACK_B_WHCP_HLK_AUDIT.md) and [audit-track-b.ps1](../../tools/audit-track-b.ps1) on a WDK-equipped Dev VHDX (`MSBuild`, `infverif.exe`, `dumpbin /headers`, `verifier.exe /flags 0x02000000`, WPR `BluetoothStack.wprp` `0xFF / 0x012D / 0xAA`), followed by HSM EV Code Signing and Microsoft Partner Center WHCP/HLK submission before distributing any `.sys` kernel driver.
4. **GitHub Remote Push & Remote CI Run:** No git remote is currently configured in this repository (`git remote -v` is empty). Add an origin remote (`git remote add origin <url>`) and push `main` to run `.github/workflows/{ci,security-audit,validate-community-pr,release}.yml` (including `cargo-audit` and `cargo-deny`) on GitHub Actions `windows-latest` runners.
