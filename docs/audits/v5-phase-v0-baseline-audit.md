# Phase V0 Baseline Audit Matrix & Pre-Flight Report (`v5.0+`)

**Audit Date:** 2026-12-27  
**Primary Repository:** `C:\Users\franc\Desktop\GITHUB\Ugreen Driver` (`audit/v5-preflight-hardening` from `main @ 3306583`)  
**Sibling Repository Audited (Read-Only):** `C:\Users\franc\Desktop\GITHUB\ASUS TUF APPLICATION` (`AlienwareXgamer/asus-tuf-fa506ic-optimizer`)  
**Host Security Posture:** UEFI Secure Boot `True`, VBS/HVCI `VirtualizationBasedSecurityStatus = 0` (`SecurityServicesRunning = {0}`), `0` unsigned `.sys` kernel drivers in workspace.

---

## 1. Baseline Audit Matrix (`Ugreen Driver`)

| Area | Status (Pre-V0 → Post-V0) | Evidence | Remediation Applied in Phase V0 |
| :--- | :--- | :--- | :--- |
| CI Node.js 20 Actions & SHA Pinning | FAIL → **PASS** | `.github/workflows/ci.yml` & `release.yml` used unpinned `@v4`/`@v2` tags and `Get-FileHash` | Pinned `actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1` (`node24`), `dtolnay/rust-toolchain@d915a31d3cb64096b97269d1c7dd6373c82e7d31 # v1`, `actions/attest-build-provenance@4d101475d8b20a2381f78447822ac1eab6504dd8 # v4.2.2`, `actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2`; least-privilege `contents: read`; `.NET` SHA-256 checksums including `max5s-cli.exe` |
| Formatting (`cargo fmt`) | FAIL → **PASS** | Pre-V0 `cargo fmt --all -- --check` exited `1` on 4 crates | Formatted workspace with `cargo fmt --all` and added `cargo fmt --all -- --check` to `ci.yml` |
| Static CRT & Release Profile | RISK → **PASS** | Missing `.cargo/config.toml` `+crt-static` and `[profile.release]` `panic = "abort"` / LTO | Created `.cargo/config.toml` (`-C target-feature=+crt-static`) and `[profile.release]` (`opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`) |
| Named Pipe Privilege Boundary (`max5s-svc`) | FAIL → **PASS** | `pipe_server.rs` called `ImpersonateNamedPipeClient` + immediate `RevertToSelf()` without checking token SIDs, `TokenLinkedToken`, or `PIPE_REJECT_REMOTE_CLIENTS` | Added `PIPE_REJECT_REMOTE_CLIENTS`, RAII `ImpersonationGuard`, `verify_client_admin_or_system` (`OpenThreadToken` + `TokenElevationType` + `TokenLinkedToken` + `CheckTokenMembership` for `WinLocalSystemSid`/`WinBuiltinAdministratorsSid`), and `sddl_strings_parse_and_free_cleanly` unit test |
| COM Drop & `CoTaskMemFree` Safety (`bt_scan.rs`, `endpoints.rs`) | FAIL → **PASS** | `bt_scan.rs` dropped `IMMDeviceEnumerator` after `CoUninitialize()`, leaked `PWSTR`s, and unconditionally uninitialized COM | Scoped COM interfaces before balanced `if com_ok { CoUninitialize(); }` and added `CoTaskMemFree` |
| Real-Time APO Memory Pinning & Zero-Alloc Proof | RISK → **PASS** | `max5s-apo` lacked `VirtualLock`/`VirtualUnlock`; `max5s-dsp` lacked a counting allocator test | Added `VirtualLock`/`VirtualUnlock` in `max5s-apo/src/lib.rs` and `crates/max5s-dsp/tests/zero_alloc.rs` proving `0` heap allocations |
| Kernel Driver Isolation & Vanguard Compliance | **PASS** | `0` `.sys` files in repo; zero `testsigning`, zero `AltA2DP.sys` patches, `verified: false` write guards on all unverified HP208/VCP opcodes | Enforced; Track B kernel driver deferred cleanly until Phase V1 |
| Host VBS / HVCI State | **RISK** | `Win32_DeviceGuard` reported `VirtualizationBasedSecurityStatus = 0`, `SecurityServicesRunning = {0}` on local host while Secure Boot is `True` | Documented honestly (no false claim of HVCI Running); user can enable Memory Integrity in Windows Security prior to Phase V4 |
| Supply-Chain Local Tooling (`cargo-audit`, `cargo-deny`) | **RISK** | `cargo-audit` and `cargo-deny` binaries not installed in local `PATH` | Documented honestly; planned for CI & Phase V3 (`deny.toml` + `security-audit.yml`) |

---

## 2. Sibling Repo Read-Only Audit (`ASUS TUF APPLICATION` / `AlienwareXgamer/asus-tuf-fa506ic-optimizer`)

Audited **read-only** without modifying any file (active `feat/audit-dedup-and-wave-a` branch had 47 uncommitted modified files and running `cargo` processes):
1. **CI Run Failures Diagnosed:**
   - **Commit `0b35ad6` (`v1.2.0`):** Failed in CI because `tuf-ui/src/service_bootstrap.rs:18` executes `include_bytes!("../../../target/release/tuf-opt-svc.exe")` before `tuf-svc` release was built (later fixed on `main` commit `99d2e99`), and `diagnostics::tests::live_hardware_audit` + `ipc::tests::pipe_server_roundtrip` failed on virtualized runners (later fixed on `main` commit `2786676` — latest `main` run `52115982044` succeeded).
   - **Remaining CI Gaps in `ASUS TUF APPLICATION/.github/workflows/release.yml`:** Still uses Node 20 `@v4`/`@v2` tags, omits `cargo test -p tuf-audio-dsp -p tuf-audio-apo` and `cargo fmt --check`, and omits `SHA256SUMS.txt` / SBOM / attestations.
2. **Real-Time Audio & Transport Bugs Found (Read-Only):**
   - `crates/tuf-audio-apo/tests/com_stress.rs:87` **failed in debug mode** (`avg block time 84.26 us >= 50 us` on unoptimized debug build; requires `--release` or debug-aware assertion).
   - `crates/tuf-audio-apo/src/lib.rs:288-291` `BUFFER_SILENT` truncates `has_active_tail()` clearing at `4096` samples if `frame_count * ch > 4096` (48 ms @ 48 kHz 2ch).
   - `crates/tuf-svc/src/audio_eq.rs:78` `name_u.contains("UGREEN")` runs *before* `BTHENUM\` check in `classify_transport_full`, misclassifying Bluetooth UGREEN devices whose friendly name contains `"UGREEN"` as `AudioTransportKind::UsbDigital`.
3. **ASCI / `AsusWinIO64.dll` Security Posture:**
   - `crates/tuf-svc/src/security_audit.rs` gates Direct EC access behind DriverStore `asussci2.inf_amd64_` presence and CVE-2024-55408 version `>= 3.1.41.0` (`>= 1.0.30.0`).
   - Live `tuf-opt-svc.exe winio-probe` showed `HealthyTable_FanCounts = -1` (falling back cleanly to `ATKACPI`: CPU fan `5300 RPM`, GPU fan `5900 RPM`, ACPI temp `83.85 °C`), confirming `ATKACPI`-only fallback works reliably.
4. **UI `0 Hz` Idle & `#[allow]` Audit:**
   - `apps/tuf-ui/src/main.rs:1367-1373` schedules `1 Hz` (`Duration::from_secs(1)`) repaints while `auto_refresh == true` and visible, pausing only when `hidden_to_tray == true`.
   - `crates/tuf-svc/src/main.rs:1` carries crate-wide `#![allow(dead_code)]`, and `crates/tuf-audio-apo/src/lib.rs` carries 3 `#[allow(clippy::not_unsafe_ptr_arg_deref)]` attributes.

---

## 3. Five-Dimension Phase V0 Audit Report (`Ugreen Driver`)

1. **Static & Dependency Audit:**
   - `cargo fmt --all -- --check`: **PASS** (exit `0`).
   - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (exit `0`, 0 warnings).
   - `cargo test --workspace`: **PASS** — `43` tests passed, `0` failed (`max5s-apo`: 1, `max5s-cli`: 0, `max5s-dsp`: 8 unit + 1 `zero_alloc`, `max5s-ipc`: 6, `max5s-proto`: 7, `max5s-svc`: 19, `max5s-ui`: 1).
   - `cargo audit` / `cargo deny check`: **Not run locally** (`cargo-audit` and `cargo-deny` binaries absent in `PATH`; scheduled for Phase V3 CI).
   - `.unwrap()` / `.expect()` / `// TODO` in non-test code across `crates/max5s-svc`, `crates/max5s-dsp`, and `crates/max5s-apo`: **0 occurrences** (all `.expect()` calls are strictly inside `#[cfg(test)]` blocks).
2. **Unsafe Code & FFI Justification Audit:**
   - `crates/max5s-apo/src/lib.rs`: `lock_dsp_pages` (`VirtualLock` on `Box<PeqEngine>`), `unlock_dsp_pages` (`VirtualUnlock` in `Drop`), `DllGetClassObject` (`# Safety` doc, null-checked `*ppv = ptr::null_mut()`).
   - `crates/max5s-ipc/src/lib.rs`: `atomic_replace` (`MoveFileExW` on stack-owned null-terminated UTF-16 buffers).
   - `crates/max5s-svc/src/pipe_server.rs`: SDDL `ConvertStringSecurityDescriptorToSecurityDescriptorW` + `LocalFree`, `ImpersonateNamedPipeClient` + RAII `ImpersonationGuard` (`RevertToSelf`), `OpenThreadToken`/`GetTokenInformation`/`DuplicateToken`/`CheckTokenMembership`/`CreateWellKnownSid` with `CloseHandle` cleanup.
   - `crates/max5s-svc/src/bt_scan.rs` & `endpoints.rs`: COM interfaces scoped and dropped before balanced `if com_ok { CoUninitialize(); }`, `PWSTR` freed via `CoTaskMemFree`.
   - `crates/max5s-svc/src/ax210.rs`: `RegOpenKeyExW` + `RegQueryValueExW` + `RegCloseKey`; `BluetoothFindFirstDevice` + `BluetoothSetServiceState` + `BluetoothFindDeviceClose`.
   - `crates/max5s-ui/src/ddc_monitor.rs`: `EnumDisplayMonitors` stack `Vec<HMONITOR>` callback, `GetPhysicalMonitorsFromHMONITOR` + RAII `PhysicalMonitorsGuard` (`DestroyPhysicalMonitors` in `Drop`).
   - `crates/max5s-dsp/tests/zero_alloc.rs`: `CountingAlloc` `GlobalAlloc` test wrapper delegating to `System`.
3. **Security & Privilege Audit:**
   - Named Pipe `\\.\pipe\Max5sStudioSvc`: SDDL `D:(A;;GA;;;SY)(A;;GA;;;BA)` parsed and verified by unit test `sddl_strings_parse_and_free_cleanly`, `PIPE_REJECT_REMOTE_CLIENTS` enabled, `verify_client_admin_or_system` checks `TokenLinkedToken` + `WinLocalSystemSid` / `WinBuiltinAdministratorsSid`.
   - Shared Memory SDDLs: `SHMEM_CONTROL_SDDL = "D:(A;;GA;;;SY)(A;;GR;;;LS)"` (RO for `LOCAL SERVICE`) and `SHMEM_TELEMETRY_SDDL = "D:(A;;GA;;;SY)(A;;GRGW;;;LS)"` (RW for `LOCAL SERVICE`) parsed and verified by unit test.
   - Workflows: zero `${{ github.event.* }}` shell interpolations; all actions pinned to 40-char Node 24 / composite SHAs.
   - PII Redaction: `redact_pii` scrubs `C:\Users\<REDACTED>`, MAC addresses, and IPv4 addresses (verified by `redact_pii_scrubs_user_mac_and_ip`).
4. **Performance & Footprint Audit:**
   - `max5s-dsp` `peq_process_performs_zero_heap_allocations`: **0 heap allocations** across 1,000 stereo 480-frame blocks (`-C target-feature=+crt-static`, `panic = "abort"`).
   - `max5s-ui`: **0** `request_repaint*` calls (`0 Hz` idle repaints; `glow` renderer; `3,787,776` bytes release binary).
   - `max5s-svc`: `868,352` bytes; `max5s-cli`: `612,352` bytes; `max5s_eq_apo.dll`: `104,960` bytes (`+crt-static`, `/MANIFEST:NO`).
5. **Hardware & Rollback Idempotency Audit:**
   - `.\target\release\max5s-svc.exe bt-scan` exits `0` and detects paired `UGREEN Studio Max5s [TARGET HP208]` (`EC:1A:C3:03:BC:4A`).
   - `.\target\release\max5s-svc.exe audio-calibrate` outputs `Max |err|: 0.0000 dB | Limiter Pumping: false | NaN Faults: 0 | Result: PASS`.
   - `chaos_dirty_journal_recovery_is_idempotent` and `chaos_audiodg_double_fault_triggers_rollback` pass cleanly; all unverified HP208 and AOC 24G50Z write opcodes remain guarded by `verified: false`.

