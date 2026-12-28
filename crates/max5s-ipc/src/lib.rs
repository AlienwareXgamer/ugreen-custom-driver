pub mod profile_io;
pub mod updater;

use max5s_dsp::bs2b::Bs2bPreset;
use max5s_dsp::peq::MAX_BANDS;
use max5s_dsp::svf::BandParams;
use max5s_proto::state::{AncMode, HeadphoneState, VoicePromptMode};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const PIPE_NAME: &str = r"\\.\pipe\Max5sStudioSvc";
pub const PIPE_SDDL: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)";
pub const INSTALL_DIR: &str = r"C:\Program Files\Max5sStudio";
pub const SERVICE_NAME: &str = "Max5sStudioSvc";
pub const SHMEM_CONTROL_NAME: &str = r"Global\Max5sStudioEqCtrl_v1";
pub const SHMEM_TELEMETRY_NAME: &str = r"Global\Max5sStudioEqTelem_v1";
pub const SHMEM_CONTROL_SDDL: &str =
    "D:(A;;GA;;;SY)(A;;GR;;;LS)(A;;GR;;;S-1-15-2-1)(A;;GR;;;S-1-15-2-2)";
pub const SHMEM_TELEMETRY_SDDL: &str = "D:(A;;GA;;;SY)(A;;GRGW;;;LS)(A;;GRGW;;;S-1-15-2-1)(A;;GRGW;;;S-1-15-2-2)(A;;GR;;;BA)(A;;GR;;;IU)";

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HeadphoneCommand {
    QueryStatus,
    SetAnc(AncMode),
    SetLdac(bool),
    SetMultipoint(bool),
    SetGameMode(bool),
    SetSpatialAudio(bool),
    SetVoicePrompt(VoicePromptMode),
    SetOnboardEq([i8; 8]),
    SetButtonRemap { left_action: u8, right_action: u8 },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverdriveProfile {
    #[default]
    OffStock,
    HiRes990k,
    LowLatencyGaming,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverdriveTelemetry {
    pub profile: OverdriveProfile,
    pub acoustic_drive_db: f32,
    pub clipper_hits: u64,
    pub peak_l_dbfs: f32,
    pub peak_r_dbfs: f32,
    pub usb_buffer_ms: Option<f32>,
    pub wifi_24ghz_risk: bool,
    pub headroom_6db_unlocked: bool,
}

impl Default for OverdriveTelemetry {
    fn default() -> Self {
        Self {
            profile: OverdriveProfile::OffStock,
            acoustic_drive_db: 0.0,
            clipper_hits: 0,
            peak_l_dbfs: -96.0,
            peak_r_dbfs: -96.0,
            usb_buffer_ms: None,
            wifi_24ghz_risk: false,
            headroom_6db_unlocked: false,
        }
    }
}

pub fn clamp_acoustic_drive_db(db: f32) -> f32 {
    if !db.is_finite() {
        0.0
    } else {
        db.clamp(0.0, 6.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioAutomationConfig {
    pub etw_valorant_auto: bool,
    pub discord_stereo_shield: bool,
    pub auto_transparency_on_pause: bool,
    pub anc_hotkey_enabled: bool,
}

impl Default for AudioAutomationConfig {
    fn default() -> Self {
        Self {
            etw_valorant_auto: true,
            discord_stereo_shield: true,
            auto_transparency_on_pause: false,
            anc_hotkey_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorVcpProfile {
    pub brightness: u32,
    pub contrast: u32,
    pub display_mode: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchModeEvent {
    pub in_match: bool,
    pub exe_name: String,
}

/// Server-validated Host EFX sAPO 16-band PEQ + Studio Rack configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostEqConfig {
    pub enabled: bool,
    pub bands: [BandParams; MAX_BANDS],
    /// `None` enables 512-point Auto-Preamp solver; `Some(db)` applies manual preamp (`-24..=12 dB`).
    pub manual_preamp_db: Option<f64>,
    pub bs2b: Bs2bPreset,
    pub loudness_enabled: bool,
    /// Reference Windows volume scalar (`0.25..=1.0`, default `0.75`) for ISO-226 compensation.
    pub loudness_ref_vol: f32,
    pub trim_l_db: f32,
    pub trim_r_db: f32,
}

impl Default for HostEqConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bands: [BandParams::default(); MAX_BANDS],
            manual_preamp_db: None,
            bs2b: Bs2bPreset::Off,
            loudness_enabled: false,
            loudness_ref_vol: 0.75,
            trim_l_db: 0.0,
            trim_r_db: 0.0,
        }
    }
}

impl HostEqConfig {
    pub fn sanitized(mut self) -> Self {
        for b in &mut self.bands {
            b.freq_hz = if b.freq_hz.is_finite() {
                b.freq_hz.clamp(20.0, 20_000.0)
            } else {
                1000.0
            };
            b.gain_db = if b.gain_db.is_finite() {
                b.gain_db.clamp(-18.0, 18.0)
            } else {
                0.0
            };
            b.q = if b.q.is_finite() {
                b.q.clamp(0.15, 18.0)
            } else {
                1.0
            };
        }
        self.manual_preamp_db = self.manual_preamp_db.and_then(|v| {
            if v.is_finite() {
                Some(v.clamp(-24.0, 12.0))
            } else {
                None
            }
        });
        self.loudness_ref_vol = if self.loudness_ref_vol.is_finite() {
            self.loudness_ref_vol.clamp(0.25, 1.0)
        } else {
            0.75
        };
        self.trim_l_db = if self.trim_l_db.is_finite() {
            self.trim_l_db.clamp(-6.0, 6.0)
        } else {
            0.0
        };
        self.trim_r_db = if self.trim_r_db.is_finite() {
            self.trim_r_db.clamp(-6.0, 6.0)
        } else {
            0.0
        };
        self
    }

    /// Computes ISO 226-inspired loudness shelf boosts (`(low_85hz_db, high_10khz_db)`).
    pub fn loudness_shelves_db(&self) -> (f64, f64) {
        if !self.loudness_enabled {
            return (0.0, 0.0);
        }
        let deficit = (1.0 - self.loudness_ref_vol.clamp(0.25, 1.0)) as f64;
        let low = (deficit * 12.0).clamp(0.0, 9.0);
        let high = (deficit * 4.5).clamp(0.0, 3.5);
        (low, high)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum IpcRequest {
    GetSnapshot,
    SendCommand(HeadphoneCommand),
    SetOverdriveProfile(OverdriveProfile),
    SetAcousticDriveDb(f32),
    SetAutomationConfig(AudioAutomationConfig),
    SetHfpStereoLock(bool),
    ApplyHostEq(Box<HostEqConfig>),
    NotifyMatchMode(MatchModeEvent),
    RestoreDefaults,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServiceSnapshot {
    pub headphone: HeadphoneState,
    pub hfp_locked_stereo: bool,
    pub apo_bound: bool,
    #[serde(default)]
    pub overdrive: OverdriveTelemetry,
    #[serde(default)]
    pub automation: AudioAutomationConfig,
    #[serde(default)]
    pub host_eq: HostEqConfig,
    #[serde(default)]
    pub verified_write_opcodes: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum IpcResponse {
    Snapshot(Box<ServiceSnapshot>),
    Ack(HeadphoneState),
    Error(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateJournal {
    pub endpoint_fx_backups: Vec<(String, String)>,
    pub hfp_disabled: bool,
    pub avrcp_abs_vol_disabled: bool,
    pub ax210_power_tweaked: bool,
    #[serde(default)]
    pub mmcss_pro_audio_modified: bool,
    #[serde(default)]
    pub high_res_timer_active: bool,
    #[serde(default)]
    pub monitor_vcp_backup: Option<MonitorVcpProfile>,
    #[serde(default)]
    pub avrcp_abs_vol_prev: Option<u32>,
    #[serde(default)]
    pub ax210_power_prev: Vec<(String, Option<u32>)>,
}

impl StateJournal {
    pub fn load(path: &Path) -> Result<Self, IpcError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let data = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&data)?)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), IpcError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let tmp_path = temp_path_for(path);
        let payload = serde_json::to_vec_pretty(self)?;
        {
            let mut f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&tmp_path)?;
            f.write_all(&payload)?;
            f.sync_all()?;
        }
        atomic_replace(&tmp_path, path)?;
        Ok(())
    }
}

fn temp_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

#[cfg(windows)]
fn atomic_replace(src: &Path, dst: &Path) -> Result<(), IpcError> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    use windows::core::PCWSTR;

    let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();

    // SAFETY: Both pointers are valid null-terminated UTF-16 strings for the duration of the call.
    let res = unsafe {
        MoveFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    res.map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
    Ok(())
}

#[cfg(not(windows))]
fn atomic_replace(src: &Path, dst: &Path) -> Result<(), IpcError> {
    std::fs::rename(src, dst)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_roundtrip() {
        let req = IpcRequest::SendCommand(HeadphoneCommand::SetAnc(AncMode::Manual(5)));
        let json = serde_json::to_string(&req).expect("serialize");
        let parsed: IpcRequest = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(req, parsed);

        let eq_req = IpcRequest::ApplyHostEq(Box::default());
        let eq_json = serde_json::to_string(&eq_req).expect("serialize host eq");
        assert!(
            eq_json.len() < 4096,
            "HostEq IPC exceeded 4 KB pipe frame: {}",
            eq_json.len()
        );

        let snap_resp = IpcResponse::Snapshot(Box::new(ServiceSnapshot {
            headphone: HeadphoneState::default(),
            hfp_locked_stereo: false,
            apo_bound: false,
            overdrive: OverdriveTelemetry::default(),
            automation: AudioAutomationConfig::default(),
            host_eq: HostEqConfig::default(),
            verified_write_opcodes: 0,
        }));
        let snap_json = serde_json::to_string(&snap_resp).expect("serialize snapshot");
        assert!(
            snap_json.len() < 4096,
            "Snapshot IPC exceeded 4 KB pipe frame: {}",
            snap_json.len()
        );
    }

    #[test]
    fn state_journal_atomic_roundtrip() {
        let dir = std::env::temp_dir().join("max5s_ipc_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("state_journal.json");

        let journal = StateJournal {
            endpoint_fx_backups: vec![("ep1".to_string(), "fx1".to_string())],
            hfp_disabled: true,
            avrcp_abs_vol_disabled: true,
            ax210_power_tweaked: false,
            mmcss_pro_audio_modified: true,
            high_res_timer_active: false,
            monitor_vcp_backup: None,
            avrcp_abs_vol_prev: Some(0),
            ax210_power_prev: vec![("VID_8087_TEST".to_string(), Some(1))],
        };
        journal.save_atomic(&path).expect("atomic save");
        let loaded = StateJournal::load(&path).expect("load");
        assert_eq!(journal, loaded);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn overdrive_clamp_and_profile_roundtrip() {
        assert_eq!(clamp_acoustic_drive_db(-5.0), 0.0);
        assert_eq!(clamp_acoustic_drive_db(12.0), 6.0);
        assert_eq!(clamp_acoustic_drive_db(f32::NAN), 0.0);
        assert_eq!(clamp_acoustic_drive_db(3.5), 3.5);

        let req = IpcRequest::SetOverdriveProfile(OverdriveProfile::HiRes990k);
        let json = serde_json::to_string(&req).expect("serialize");
        let parsed: IpcRequest = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(req, parsed);
    }

    proptest::proptest! {
        #[test]
        fn fuzz_ipc_json_and_clamp(s in ".*", db in proptest::prelude::any::<f32>()) {
            let _ = serde_json::from_str::<IpcRequest>(&s);
            let clamped = clamp_acoustic_drive_db(db);
            proptest::prop_assert!(clamped.is_finite() && (0.0..=6.0).contains(&clamped));
        }
    }
}
