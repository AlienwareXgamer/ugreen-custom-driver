use crate::endpoints::{enumerate_active_render_endpoints, is_hp208_endpoint};
use max5s_dsp::shmem::{ControlBlock, ControlSnapshot, TelemetryBlock};
use max5s_ipc::{
    SHMEM_CONTROL_NAME, SHMEM_CONTROL_SDDL, SHMEM_TELEMETRY_NAME, SHMEM_TELEMETRY_SDDL,
    StateJournal,
};
use max5s_proto::state::EndpointTransportClass;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub const MAX5S_APO_CLSID_STR: &str = "{A8F5E102-7D3B-4B9E-9F11-885544332211}";

#[allow(dead_code)]
pub const MAX_FAULTS_IN_WINDOW: usize = 2;
#[allow(dead_code)]
pub const FAULT_WINDOW: Duration = Duration::from_secs(60);

/// Tracks `audiodg.exe` faults in a 60-second sliding window.
/// Triggers automatic `FxProperties` rollback on 2 faults within 60 seconds.
#[allow(dead_code)]
pub struct AudiodgWatchdog {
    faults: VecDeque<Instant>,
}

impl Default for AudiodgWatchdog {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
impl AudiodgWatchdog {
    pub fn new() -> Self {
        Self {
            faults: VecDeque::new(),
        }
    }

    pub fn record_fault(&mut self, now: Instant) -> bool {
        while let Some(&front) = self.faults.front() {
            if now.duration_since(front) > FAULT_WINDOW {
                self.faults.pop_front();
            } else {
                break;
            }
        }
        self.faults.push_back(now);
        self.faults.len() >= MAX_FAULTS_IN_WINDOW
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApoSlotStrategy {
    CompositeEfx15,
    SplitSfxMfx1314,
    ClassicEfx7,
}

impl ApoSlotStrategy {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "composite15" | "15" => Ok(Self::CompositeEfx15),
            "split1314" | "13+14" | "1314" => Ok(Self::SplitSfxMfx1314),
            "classic7" | "7" => Ok(Self::ClassicEfx7),
            _ => Err(format!(
                "invalid APO slot '{s}' (expected composite15 | split1314 | classic7)"
            )),
        }
    }

    pub fn property_keys(&self) -> &'static [&'static str] {
        match self {
            Self::CompositeEfx15 => &["{D04E05A6-594B-4FB6-A80D-01AF5EED7D1D},15"],
            Self::SplitSfxMfx1314 => &[
                "{D04E05A6-594B-4FB6-A80D-01AF5EED7D1D},13",
                "{D04E05A6-594B-4FB6-A80D-01AF5EED7D1D},14",
            ],
            Self::ClassicEfx7 => &["{D04E05A6-594B-4FB6-A80D-01AF5EED7D1D},7"],
        }
    }
}

/// Auto-verifying slot fallback order: Composite `,15` -> Split `,13+,14` -> Classic `,7`.
#[allow(dead_code)]
pub fn plan_slot_fallback(hb_15: u64, hb_1314: u64, hb_7: u64) -> Option<ApoSlotStrategy> {
    if hb_15 > 0 {
        Some(ApoSlotStrategy::CompositeEfx15)
    } else if hb_1314 > 0 {
        Some(ApoSlotStrategy::SplitSfxMfx1314)
    } else if hb_7 > 0 {
        Some(ApoSlotStrategy::ClassicEfx7)
    } else {
        None
    }
}

pub fn endpoint_guid_from_id(id: &str) -> &str {
    id.rsplit('.').next().unwrap_or(id)
}

#[cfg(windows)]
struct OwnedSection {
    handle: windows::Win32::Foundation::HANDLE,
    view: windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
}

#[cfg(windows)]
impl OwnedSection {
    fn create_or_open(name: &str, sddl: &str, size_bytes: usize) -> Result<Self, String> {
        use windows::Win32::Foundation::{CloseHandle, HLOCAL, INVALID_HANDLE_VALUE, LocalFree};
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
        use windows::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, PAGE_READWRITE,
        };
        use windows::core::HSTRING;

        let sddl_h = HSTRING::from(sddl);
        let name_h = HSTRING::from(name);
        let mut sd = PSECURITY_DESCRIPTOR::default();

        // SAFETY: Creates 4 KB kernel file mapping with LPAC SDDL descriptor and cleans up `sd` + handles cleanly.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &sddl_h,
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(|e| e.to_string())?;

            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.0,
                bInheritHandle: false.into(),
            };
            let handle_res = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                Some(&sa),
                PAGE_READWRITE,
                0,
                size_bytes as u32,
                &name_h,
            );
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            let handle = handle_res.map_err(|e| e.to_string())?;
            let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, size_bytes);
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return Err(format!("MapViewOfFile failed for {name}"));
            }
            Ok(Self { handle, view })
        }
    }
}

#[cfg(windows)]
impl Drop for OwnedSection {
    fn drop(&mut self) {
        // SAFETY: Balances `MapViewOfFile` and `CreateFileMappingW` in `OwnedSection::create_or_open`.
        unsafe {
            let _ = windows::Win32::System::Memory::UnmapViewOfFile(self.view);
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// Service-side split 4 KB Seqlock shared memory host (`Control` RO / `Telemetry` RW for `LOCAL SERVICE` & LPAC).
#[cfg(windows)]
#[allow(dead_code)]
pub struct ApoShmemHost {
    ctrl: OwnedSection,
    telem: OwnedSection,
}

#[cfg(windows)]
#[allow(dead_code)]
impl ApoShmemHost {
    pub fn create() -> Result<Self, String> {
        let ctrl = OwnedSection::create_or_open(SHMEM_CONTROL_NAME, SHMEM_CONTROL_SDDL, 4096)?;
        let telem = OwnedSection::create_or_open(SHMEM_TELEMETRY_NAME, SHMEM_TELEMETRY_SDDL, 4096)?;
        // SAFETY: Mapped views are 4096-byte aligned pages >= struct sizes and writable by creator.
        unsafe {
            std::ptr::write(
                ctrl.view.Value.cast::<ControlBlock>(),
                ControlBlock::default(),
            );
            std::ptr::write(
                telem.view.Value.cast::<TelemetryBlock>(),
                TelemetryBlock::default(),
            );
        }
        Ok(Self { ctrl, telem })
    }

    pub fn publish_control(&mut self, snap: &ControlSnapshot) {
        // SAFETY: Exclusive writer on service side publishes via Seqlock protocol.
        unsafe {
            let blk = &mut *(self.ctrl.view.Value.cast::<ControlBlock>());
            blk.write_snapshot(snap);
        }
    }

    pub fn read_telemetry(&self) -> (u64, f64, f64, u64) {
        // SAFETY: Atomic reads on mapped `TelemetryBlock` shared page.
        unsafe { read_telemetry_block(&*(self.telem.view.Value.cast::<TelemetryBlock>())) }
    }
}

#[allow(dead_code)]
fn read_telemetry_block(t: &TelemetryBlock) -> (u64, f64, f64, u64) {
    let hb = t.heartbeat.load(Ordering::Acquire);
    let pl = f64::from_bits(t.peak_l_bits.load(Ordering::Relaxed));
    let pr = f64::from_bits(t.peak_r_bits.load(Ordering::Relaxed));
    let clips = t.clipper_hits.load(Ordering::Relaxed);
    (hb, pl, pr, clips)
}

#[cfg(windows)]
pub fn read_live_apo_telemetry() -> Option<(u64, f64, f64, u64)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Memory::{
        FILE_MAP_READ, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
    };
    use windows::core::HSTRING;

    let name_h = HSTRING::from(SHMEM_TELEMETRY_NAME);
    // SAFETY: Read-only map of live `TelemetryBlock` section when service is hosting it.
    unsafe {
        let Ok(handle) = OpenFileMappingW(FILE_MAP_READ.0, false, &name_h) else {
            return None;
        };
        let view = MapViewOfFile(
            handle,
            FILE_MAP_READ,
            0,
            0,
            std::mem::size_of::<TelemetryBlock>(),
        );
        if view.Value.is_null() {
            let _ = CloseHandle(handle);
            return None;
        }
        let metrics = read_telemetry_block(&*(view.Value.cast::<TelemetryBlock>()));
        let _ = UnmapViewOfFile(view);
        let _ = CloseHandle(handle);
        Some(metrics)
    }
}

#[cfg(not(windows))]
pub fn read_live_apo_telemetry() -> Option<(u64, f64, f64, u64)> {
    let _ = (ControlBlock::default, ControlSnapshot::default);
    let _ = (SHMEM_CONTROL_NAME, SHMEM_CONTROL_SDDL, SHMEM_TELEMETRY_SDDL);
    None
}

#[cfg(windows)]
fn reg_read_string_value(
    hkey: windows::Win32::System::Registry::HKEY,
    val_name: &str,
) -> Option<String> {
    use windows::Win32::System::Registry::{REG_VALUE_TYPE, RegQueryValueExW};
    use windows::core::HSTRING;

    let name_h = HSTRING::from(val_name);
    let mut ty = REG_VALUE_TYPE(0);
    let mut bytes = [0u8; 512];
    let mut size = bytes.len() as u32;
    // SAFETY: Queries string value from open registry key into UTF-16 byte buffer.
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            &name_h,
            None,
            Some(&mut ty),
            Some(bytes.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok()
    };
    if !ok || size < 2 {
        return None;
    }
    let u16_len = (size as usize) / 2;
    let mut words = Vec::with_capacity(u16_len);
    for &pair in bytes[..u16_len * 2].as_chunks::<2>().0 {
        words.push(u16::from_le_bytes(pair));
    }
    Some(
        String::from_utf16_lossy(&words)
            .trim_end_matches('\0')
            .to_string(),
    )
}

#[cfg(windows)]
fn reg_write_sz(
    hkey: windows::Win32::System::Registry::HKEY,
    val_name: &str,
    data: &str,
) -> Result<(), String> {
    use windows::Win32::System::Registry::{REG_SZ, RegSetValueExW};
    use windows::core::HSTRING;

    let name_h = HSTRING::from(val_name);
    let wide: Vec<u16> = data.encode_utf16().chain(Some(0)).collect();
    let bytes: &[u8] =
        // SAFETY: Alignment-independent conversion from UTF-16 slice to byte slice for `RegSetValueExW`.
        unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
    // SAFETY: Writes null-terminated REG_SZ string to open HKLM `HKEY`.
    let err = unsafe { RegSetValueExW(hkey, &name_h, None, REG_SZ, Some(bytes)) };
    if err.0 != 0 {
        return Err(format!(
            "RegSetValueExW({val_name}) failed with Win32 error {} (run elevated as Administrator)",
            err.0
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub fn bind_hp208_endpoints(
    slot: ApoSlotStrategy,
    tier1_testing: bool,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<Vec<String>, String> {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
        RegCloseKey, RegCreateKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    let endpoints = enumerate_active_render_endpoints()?;
    let targets: Vec<_> = endpoints
        .into_iter()
        .filter(|ep| {
            is_hp208_endpoint(&ep.friendly_name, &ep.hardware_pnp_path)
                && matches!(
                    ep.transport,
                    EndpointTransportClass::ClassicA2dp | EndpointTransportClass::UsbC
                )
        })
        .collect();

    if targets.is_empty() {
        return Err(
            "No active UGREEN Studio Max5s (HP208) Bluetooth or USB-C render endpoints detected"
                .to_string(),
        );
    }

    let mut bound = Vec::new();
    for ep in &targets {
        let ep_guid = endpoint_guid_from_id(&ep.id);
        let reg_path = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{ep_guid}\FxProperties"
        );
        let mut hkey = Default::default();
        // SAFETY: Opens/creates endpoint `FxProperties`, snapshots original entries, and binds `MAX5S_APO_CLSID_STR`.
        unsafe {
            let err = RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(&reg_path),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            );
            if err.0 != 0 {
                return Err(format!(
                    "Failed to open {reg_path} (Win32 error {}; run elevated as Administrator)",
                    err.0
                ));
            }
            for prop_key in slot.property_keys() {
                let backup_key = format!("{ep_guid}|{prop_key}");
                if !journal
                    .endpoint_fx_backups
                    .iter()
                    .any(|(k, _)| k == &backup_key)
                {
                    let prev = reg_read_string_value(hkey, prop_key).unwrap_or_default();
                    journal.endpoint_fx_backups.push((backup_key, prev));
                }
                if let Err(e) = reg_write_sz(hkey, prop_key, MAX5S_APO_CLSID_STR) {
                    let _ = RegCloseKey(hkey);
                    return Err(e);
                }
            }
            let _ = RegCloseKey(hkey);
        }
        bound.push(format!("{} ({:?})", ep.friendly_name, ep.transport));
    }

    if tier1_testing {
        let mut h_audio = Default::default();
        // SAFETY: Optional reversible Tier-1 `DisableProtectedAudioDG = 1` toggle (keeps Secure Boot/HVCI intact).
        unsafe {
            let err = RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio"),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_SET_VALUE,
                None,
                &mut h_audio,
                None,
            );
            if err.0 == 0 {
                let backup_key = "__AUDIO_ENGINE__|DisableProtectedAudioDG".to_string();
                if !journal
                    .endpoint_fx_backups
                    .iter()
                    .any(|(k, _)| k == &backup_key)
                {
                    let mut val = 0u32;
                    let mut size = std::mem::size_of::<u32>() as u32;
                    let mut ty = REG_DWORD;
                    let prev = if RegQueryValueExW(
                        h_audio,
                        w!("DisableProtectedAudioDG"),
                        None,
                        Some(&mut ty),
                        Some((&mut val as *mut u32).cast()),
                        Some(&mut size),
                    )
                    .is_ok()
                    {
                        val.to_string()
                    } else {
                        String::new()
                    };
                    journal.endpoint_fx_backups.push((backup_key, prev));
                }
                let one: u32 = 1;
                let _ = RegSetValueExW(
                    h_audio,
                    w!("DisableProtectedAudioDG"),
                    None,
                    REG_DWORD,
                    Some(&one.to_le_bytes()),
                );
                let _ = RegCloseKey(h_audio);
            }
        }
    }

    journal
        .save_atomic(journal_path)
        .map_err(|e| e.to_string())?;
    Ok(bound)
}

#[cfg(not(windows))]
pub fn bind_hp208_endpoints(
    _slot: ApoSlotStrategy,
    _tier1_testing: bool,
    _journal: &mut StateJournal,
    _journal_path: &Path,
) -> Result<Vec<String>, String> {
    Err("APO FxProperties binding is only supported on Windows 11".to_string())
}

#[cfg(windows)]
pub fn restore_endpoint_fx_backups(journal: &StateJournal) {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
        RegSetValueExW,
    };
    use windows::core::{HSTRING, w};

    for (key, prev) in &journal.endpoint_fx_backups {
        let Some((target, prop_name)) = key.split_once('|') else {
            continue;
        };

        if target == "__AUDIO_ENGINE__" && prop_name == "DisableProtectedAudioDG" {
            let mut h_audio = Default::default();
            // SAFETY: Reverts journaled `DisableProtectedAudioDG` registry override.
            unsafe {
                if RegOpenKeyExW(
                    HKEY_LOCAL_MACHINE,
                    w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio"),
                    Some(0),
                    KEY_SET_VALUE,
                    &mut h_audio,
                )
                .is_ok()
                {
                    if let Ok(prev_u32) = prev.parse::<u32>() {
                        let _ = RegSetValueExW(
                            h_audio,
                            w!("DisableProtectedAudioDG"),
                            None,
                            REG_DWORD,
                            Some(&prev_u32.to_le_bytes()),
                        );
                    } else {
                        let _ = RegDeleteValueW(h_audio, w!("DisableProtectedAudioDG"));
                    }
                    let _ = RegCloseKey(h_audio);
                }
            }
            continue;
        }

        let reg_path = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{target}\FxProperties"
        );
        let mut hkey = Default::default();
        // SAFETY: Reverts each backed up `FxProperties` key back to prior CLSID or deletes it.
        unsafe {
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(&reg_path),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
            .is_ok()
            {
                if prev.is_empty() {
                    let _ = RegDeleteValueW(hkey, &HSTRING::from(prop_name));
                } else {
                    let _ = reg_write_sz(hkey, prop_name, prev);
                }
                let _ = RegCloseKey(hkey);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn restore_endpoint_fx_backups(_journal: &StateJournal) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_triggers_on_two_faults_within_60s() {
        let mut wd = AudiodgWatchdog::new();
        let t0 = Instant::now();
        assert!(!wd.record_fault(t0));
        assert!(wd.record_fault(t0 + Duration::from_secs(10)));
    }

    #[test]
    fn slot_fallback_orders_composite15_then_split1314_then_classic7() {
        assert_eq!(
            plan_slot_fallback(5, 0, 0),
            Some(ApoSlotStrategy::CompositeEfx15)
        );
        assert_eq!(
            plan_slot_fallback(0, 3, 2),
            Some(ApoSlotStrategy::SplitSfxMfx1314)
        );
        assert_eq!(
            plan_slot_fallback(0, 0, 4),
            Some(ApoSlotStrategy::ClassicEfx7)
        );
        assert_eq!(plan_slot_fallback(0, 0, 0), None);
        assert_eq!(ApoSlotStrategy::SplitSfxMfx1314.property_keys().len(), 2);
        assert_eq!(
            endpoint_guid_from_id("{0.0.0.00000000}.{5f5d162c-b1c6-47ed-b4c1-1234567890ab}"),
            "{5f5d162c-b1c6-47ed-b4c1-1234567890ab}"
        );
    }
}
