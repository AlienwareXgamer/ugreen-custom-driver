use crate::ax210::query_active_wifi_band;
use crate::endpoints::{classify_endpoint_transport, detect_hp208_transport, is_hp208_endpoint};
use max5s_ipc::{OverdriveProfile, OverdriveTelemetry, StateJournal};
use max5s_proto::state::{EndpointTransportClass, TransportLink};
use std::path::Path;

#[allow(dead_code)]
struct MmcssProAudioGuard {
    raw_handle: isize,
}

impl MmcssProAudioGuard {
    #[cfg(windows)]
    fn engage() -> Option<Self> {
        use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
        use windows::core::w;

        let mut task_index = 0u32;
        // SAFETY: Standard MMCSS thread priority registration; balanced by `AvRevertMmThreadCharacteristics` in `Drop`.
        let handle =
            unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) }.ok()?;
        Some(Self {
            raw_handle: handle.0 as isize,
        })
    }

    #[cfg(not(windows))]
    fn engage() -> Option<Self> {
        None
    }
}

impl Drop for MmcssProAudioGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::System::Threading::AvRevertMmThreadCharacteristics;
            if self.raw_handle != 0 {
                // SAFETY: Valid non-null handle returned by `AvSetMmThreadCharacteristicsW`.
                unsafe {
                    let _ = AvRevertMmThreadCharacteristics(HANDLE(self.raw_handle as *mut _));
                }
            }
        }
    }
}

pub struct OverdriveEngine {
    pub telemetry: OverdriveTelemetry,
    #[allow(dead_code)]
    mmcss_guard: Option<MmcssProAudioGuard>,
}

impl Default for OverdriveEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl OverdriveEngine {
    pub fn new() -> Self {
        Self {
            telemetry: OverdriveTelemetry::default(),
            mmcss_guard: None,
        }
    }

    pub fn apply_profile(
        &mut self,
        profile: OverdriveProfile,
        journal: &mut StateJournal,
        journal_path: &Path,
    ) -> Result<OverdriveTelemetry, String> {
        self.telemetry.profile = profile;
        self.telemetry.wifi_24ghz_risk = query_active_wifi_band().is_24ghz_risk();
        match profile {
            OverdriveProfile::OffStock => {
                self.mmcss_guard = None;
                self.telemetry.acoustic_drive_db = 0.0;
                self.telemetry.headroom_6db_unlocked = false;
                self.telemetry.usb_buffer_ms = None;
                journal.mmcss_pro_audio_modified = false;
                journal.high_res_timer_active = false;
            }
            OverdriveProfile::HiRes990k => {
                self.mmcss_guard = None;
                self.telemetry.headroom_6db_unlocked = true;
                self.telemetry.usb_buffer_ms = None;
                journal.mmcss_pro_audio_modified = false;
                journal.high_res_timer_active = false;
            }
            OverdriveProfile::LowLatencyGaming => {
                self.mmcss_guard = MmcssProAudioGuard::engage();
                self.telemetry.headroom_6db_unlocked = true;
                self.telemetry.usb_buffer_ms = query_usbc_min_period_ms();
                journal.mmcss_pro_audio_modified = true;
                journal.high_res_timer_active = true;
            }
        }
        journal
            .save_atomic(journal_path)
            .map_err(|e| e.to_string())?;
        Ok(self.telemetry.clone())
    }
}

/// Computes minimal shared-mode period in milliseconds if supported (`min_frames < default_frames`).
pub fn compute_min_period_ms(
    sample_rate_hz: u32,
    default_frames: u32,
    min_frames: u32,
) -> Option<f32> {
    if sample_rate_hz > 0 && min_frames > 0 && min_frames < default_frames {
        Some((min_frames as f32 / sample_rate_hz as f32) * 1000.0)
    } else {
        None
    }
}

/// Queries the minimal shared-mode engine period (ms) when a wired USB-C WaveRT
/// endpoint (`usbaudio2.sys`) is active via COM `IAudioClient3::GetSharedModeEnginePeriod`.
/// Returns `None` when on Bluetooth or when fixed at 10 ms (`usbaudio.sys`).
#[cfg(windows)]
pub fn query_usbc_min_period_ms() -> Option<f32> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, IAudioClient3, IDeviceTopology, IMMDeviceEnumerator, IPart,
        MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize, STGM_READ,
    };
    use windows::core::Interface;

    if detect_hp208_transport().ok() != Some(TransportLink::UsbC) {
        return None;
    }

    // SAFETY: All COM interfaces are scoped before `CoUninitialize` and `PWSTR`/`WAVEFORMATEX` freed via `CoTaskMemFree`.
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let period_ms = (|| -> Option<f32> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let collection = enumerator
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                .ok()?;
            let count = collection.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let friendly_name = match dev.OpenPropertyStore(STGM_READ) {
                    Ok(store) => match store.GetValue(&PKEY_Device_FriendlyName) {
                        Ok(mut prop) => {
                            let s = match PropVariantToStringAlloc(&prop) {
                                Ok(pw) => {
                                    let out = pw.to_string().unwrap_or_default();
                                    CoTaskMemFree(Some(pw.0 as *const _));
                                    out
                                }
                                Err(_) => String::new(),
                            };
                            let _ = PropVariantClear(&mut prop);
                            s
                        }
                        Err(_) => String::new(),
                    },
                    Err(_) => String::new(),
                };

                let pnp_path = match dev.Activate::<IDeviceTopology>(CLSCTX_ALL, None) {
                    Ok(topo) => match topo.GetConnector(0) {
                        Ok(conn) => match conn.GetConnectedTo().and_then(|c| c.cast::<IPart>()) {
                            Ok(part) => match part.GetTopologyObject() {
                                Ok(rt) => match rt.GetDeviceId() {
                                    Ok(pw) => {
                                        let s = pw.to_string().unwrap_or_default();
                                        CoTaskMemFree(Some(pw.0 as *const _));
                                        s
                                    }
                                    Err(_) => String::new(),
                                },
                                Err(_) => String::new(),
                            },
                            Err(_) => String::new(),
                        },
                        Err(_) => String::new(),
                    },
                    Err(_) => String::new(),
                };

                if !is_hp208_endpoint(&friendly_name, &pnp_path)
                    || classify_endpoint_transport(&pnp_path, "", &friendly_name)
                        != EndpointTransportClass::UsbC
                {
                    continue;
                }

                let Ok(audio_client) = dev.Activate::<IAudioClient3>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(mix_fmt) = audio_client.GetMixFormat() else {
                    continue;
                };
                if mix_fmt.is_null() {
                    continue;
                }
                let sample_rate = (*mix_fmt).nSamplesPerSec;
                let mut default_frames = 0u32;
                let mut fund_frames = 0u32;
                let mut min_frames = 0u32;
                let mut max_frames = 0u32;
                let res = audio_client.GetSharedModeEnginePeriod(
                    mix_fmt,
                    &mut default_frames,
                    &mut fund_frames,
                    &mut min_frames,
                    &mut max_frames,
                );
                CoTaskMemFree(Some(mix_fmt.cast()));
                if res.is_ok() {
                    return compute_min_period_ms(sample_rate, default_frames, min_frames);
                }
            }
            None
        })();
        if com_ok {
            CoUninitialize();
        }
        period_ms
    }
}

#[cfg(not(windows))]
pub fn query_usbc_min_period_ms() -> Option<f32> {
    let _ = (
        classify_endpoint_transport,
        detect_hp208_transport,
        is_hp208_endpoint,
    );
    let _ = EndpointTransportClass::UsbC;
    let _ = TransportLink::UsbC;
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overdrive_profile_transitions_and_rollback() {
        let dir = std::env::temp_dir().join("max5s_overdrive_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("state_journal.json");

        let mut journal = StateJournal::default();
        let mut engine = OverdriveEngine::new();

        let t1 = engine
            .apply_profile(OverdriveProfile::HiRes990k, &mut journal, &path)
            .expect("hires990k");
        assert!(t1.headroom_6db_unlocked);
        assert!(!journal.high_res_timer_active);

        let t2 = engine
            .apply_profile(OverdriveProfile::LowLatencyGaming, &mut journal, &path)
            .expect("gaming");
        assert_eq!(t2.profile, OverdriveProfile::LowLatencyGaming);
        assert!(journal.mmcss_pro_audio_modified);
        assert!(journal.high_res_timer_active);

        let t3 = engine
            .apply_profile(OverdriveProfile::OffStock, &mut journal, &path)
            .expect("off");
        assert_eq!(t3.acoustic_drive_db, 0.0);
        assert!(!journal.mmcss_pro_audio_modified);
        assert!(!journal.high_res_timer_active);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn compute_min_period_ms_handles_usbaudio2_vs_fixed_10ms() {
        let ms = compute_min_period_ms(48_000, 480, 128).expect("sub-3ms period");
        assert!((ms - 2.6667).abs() < 0.01);
        assert_eq!(compute_min_period_ms(48_000, 480, 480), None);
    }
}
