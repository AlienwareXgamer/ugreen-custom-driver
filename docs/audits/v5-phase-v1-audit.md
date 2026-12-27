# Phase V1 Audit Report — Track B Kernel LDAC Driver & AOSP `libldac` Worker

**Branch:** `feat/v5-track-b-kernel-ldac`  
**Audit Date:** 2026-12-27  
**Host Mode:** Daily-Driver FA506IC (`Secure Boot = True`, WDK kernel headers & `infverif.exe` absent -> Dev VHDX live kernel execution deferred; C11 FFI worker + source/licensing audits verified).

---

## Five-Dimension Phase V1 Audit Report

1. **Static & Dependency Audit:**
   - Default daily-driver workspace (`Cargo.toml` excludes `crates/max5s-ldac-worker`):
     - `cargo fmt --all -- --check`: **PASS** (exit `0`).
     - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (exit `0`, 0 warnings).
     - `cargo test --workspace`: **PASS** (`43 passed, 0 failed`).
   - Isolated Track B worker (`crates/max5s-ldac-worker/Cargo.toml`):
     - `cargo fmt --manifest-path crates/max5s-ldac-worker/Cargo.toml -- --check`: **PASS** (exit `0`).
     - `cargo clippy --manifest-path crates/max5s-ldac-worker/Cargo.toml --all-targets -- -D warnings`: **PASS** (exit `0`).
     - `cargo test --manifest-path crates/max5s-ldac-worker/Cargo.toml`: **PASS** (`4 passed, 0 failed`: `avdtp_ldac_cap_and_frame_sizes_match_spec`, `ffi_encoder_and_3dh5_packetizer_pack_1007_bytes_sdu`, `abr_steps_990_to_660_floor_and_recovers`, `page_locked_pcm_ring_roundtrips_wraparound`).
   - Zero `.unwrap()` / `.expect()` / `// TODO` in non-test production code across `crates/max5s-ldac-worker/src/lib.rs`.
2. **Unsafe Code & FFI Justification Audit:**
   - `crates/max5s-ldac-worker/src/lib.rs`:
     - `LdacEncoder::open` / `set_quality` / `encode_frame` / `Drop`: `// SAFETY:` verified — raw C11 FFI handle validated non-null on open, buffer lengths verified (`pcm_stereo_i16.len() == expected_frames * 2`, `out.len() >= 330`), and freed once in `Drop`.
     - `PageLockedPcmRing`: `VirtualLock` on `Box<[i16]>` balanced by `VirtualUnlock` in `Drop`.
   - `drivers/max5s-ldac-a2dp/src/driver.cpp`: Uses strictly `POOL_FLAG_NON_PAGED` (`ExAllocatePool2`), `KeAcquireSpinLock`/`KeReleaseSpinLock` at `DISPATCH_LEVEL`, and frees all MDLs/pool memory in `Max5sFreeMdlPool` on error or `Max5sEvtReleaseHardware`.
3. **Security, Isolation & Licensing Audit:**
   - `tools/audit-track-b.ps1` passed all static checks:
     - `0` `.sys` files in default repository tree.
     - Zero legacy/executable `NonPagedPool` or `NonPagedPoolExecute` calls in `drivers/max5s-ldac-a2dp/`.
     - Zero decoder symbols (`ldacBT_decode` / `ldac_decode`) in `crates/max5s-ldac-worker/`.
   - `THIRD_PARTY_NOTICES.md` preserves Sony Corporation Apache License 2.0 attributions with zero trademarked LDAC logos.
   - `docs/TRACK_B_WHCP_HLK_AUDIT.md` documents HSM EV Code Signing + WHCP/HLK requirements (explicitly noting Azure Trusted Signing ineligibility).
4. **Performance & Footprint Audit:**
   - `RtpLdacPacketizer` packs 3 HQ 990 kbps frames (`3 × 330 B`) + 13 B RTP/LDAC header + 4 B L2CAP = `1,007 B <= 1,008 B` 3-DH5 MTU, falling back cleanly under `LdacAbrController` to 660 kbps SQ (`220 B` frames) until 16 clean TX frames restore 990 kbps.
   - `PageLockedPcmRing` locks WaveRT handoff memory via `VirtualLock` to eliminate paging stalls.
5. **Hardware & Rollback Idempotency Audit:**
   - `drivers/max5s-ldac-a2dp/max5s_ldac_a2dp.inf` binds strictly to `BTHENUM\{0000110b-0000-1000-8000-00805f9b34fb}` without modifying `ibtusb.sys`, `BthUSB.sys`, or `BthPort.sys`.
   - `Max5sHandleKsStreamState` refuses streaming (`STATUS_DEVICE_NOT_READY`) when remote `HP208` SEP lacks LDAC so user-mode service can flip `LDAC = ON` first.
   - **External / Dev VHDX Prerequisite (Skipped on Daily-Driver):** `infverif.exe`, `dumpbin /headers` RWX check, MSBuild WDK `.sys` build, `verifier.exe /flags 0x02000000`, and Dev VHDX WPR ETW verification (`0xFF / 0x012D / 0xAA`).
