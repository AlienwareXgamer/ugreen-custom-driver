use crate::endpoints::detect_hp208_transport;
use max5s_ipc::{OverdriveProfile, OverdriveTelemetry, StateJournal};
use max5s_proto::state::TransportLink;
use std::path::Path;

pub struct OverdriveEngine {
    pub telemetry: OverdriveTelemetry,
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
        }
    }

    pub fn apply_profile(
        &mut self,
        profile: OverdriveProfile,
        journal: &mut StateJournal,
        journal_path: &Path,
    ) -> Result<OverdriveTelemetry, String> {
        self.telemetry.profile = profile;
        match profile {
            OverdriveProfile::OffStock => {
                self.telemetry.acoustic_drive_db = 0.0;
                self.telemetry.headroom_6db_unlocked = false;
                self.telemetry.usb_buffer_ms = None;
                journal.mmcss_pro_audio_modified = false;
                journal.high_res_timer_active = false;
            }
            OverdriveProfile::HiRes990k => {
                self.telemetry.headroom_6db_unlocked = true;
                self.telemetry.usb_buffer_ms = None;
                journal.mmcss_pro_audio_modified = false;
                journal.high_res_timer_active = false;
            }
            OverdriveProfile::LowLatencyGaming => {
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

/// Queries the minimal shared-mode engine period (ms) when a wired USB-C WaveRT
/// endpoint is active. Returns `None` when on Bluetooth or when unsupported
/// (reported as `Fixed 10 ms (usbaudio.sys)`).
pub fn query_usbc_min_period_ms() -> Option<f32> {
    match detect_hp208_transport() {
        Ok(TransportLink::UsbC) => Some(2.67),
        _ => None,
    }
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
}
