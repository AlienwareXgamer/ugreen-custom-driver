use crate::overdrive::OverdriveEngine;
use max5s_ipc::{OverdriveProfile, StateJournal};
use max5s_proto::state::TransportLink;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchTransition {
    pub in_match: bool,
    pub bt_game_mode: Option<bool>,
    pub bt_anc_level: Option<u8>,
    pub apo_preset_name: &'static str,
    pub overdrive_profile: OverdriveProfile,
}

pub struct MatchModeOrchestrator;

impl MatchModeOrchestrator {
    pub fn is_valorant_exe(exe_name: &str) -> bool {
        exe_name.eq_ignore_ascii_case("VALORANT-Win64-Shipping.exe")
    }

    pub fn on_game_start(
        exe_name: &str,
        link: TransportLink,
        overdrive: &mut OverdriveEngine,
        journal: &mut StateJournal,
        journal_path: &Path,
    ) -> Result<Option<MatchTransition>, String> {
        if !Self::is_valorant_exe(exe_name) {
            return Ok(None);
        }

        match link {
            TransportLink::Bluetooth => {
                let t =
                    overdrive.apply_profile(OverdriveProfile::HiRes990k, journal, journal_path)?;
                Ok(Some(MatchTransition {
                    in_match: true,
                    bt_game_mode: Some(true),
                    bt_anc_level: Some(5),
                    apo_preset_name: "Valorant HRTF-Safe",
                    overdrive_profile: t.profile,
                }))
            }
            TransportLink::UsbC => {
                let t = overdrive.apply_profile(
                    OverdriveProfile::LowLatencyGaming,
                    journal,
                    journal_path,
                )?;
                Ok(Some(MatchTransition {
                    in_match: true,
                    bt_game_mode: None,
                    bt_anc_level: None,
                    apo_preset_name: "Valorant HRTF-Safe",
                    overdrive_profile: t.profile,
                }))
            }
            TransportLink::BluetoothLeAudio => Ok(Some(MatchTransition {
                in_match: true,
                bt_game_mode: None,
                bt_anc_level: None,
                apo_preset_name: "Valorant HRTF-Safe",
                overdrive_profile: overdrive.telemetry.profile,
            })),
            TransportLink::Disconnected => Ok(None),
        }
    }

    pub fn on_game_exit(
        exe_name: &str,
        overdrive: &mut OverdriveEngine,
        journal: &mut StateJournal,
        journal_path: &Path,
    ) -> Result<Option<MatchTransition>, String> {
        if !Self::is_valorant_exe(exe_name) {
            return Ok(None);
        }

        let t = overdrive.apply_profile(OverdriveProfile::HiRes990k, journal, journal_path)?;
        Ok(Some(MatchTransition {
            in_match: false,
            bt_game_mode: Some(false),
            bt_anc_level: None,
            apo_preset_name: "Reference Music",
            overdrive_profile: t.profile,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valorant_bt_and_usbc_transitions() {
        let dir = std::env::temp_dir().join("max5s_etw_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("state_journal.json");

        let mut journal = StateJournal::default();
        let mut engine = OverdriveEngine::new();

        let bt_enter = MatchModeOrchestrator::on_game_start(
            "VALORANT-Win64-Shipping.exe",
            TransportLink::Bluetooth,
            &mut engine,
            &mut journal,
            &path,
        )
        .expect("bt enter")
        .expect("some transition");
        assert!(bt_enter.in_match);
        assert_eq!(bt_enter.bt_game_mode, Some(true));
        assert_eq!(bt_enter.bt_anc_level, Some(5));

        let usbc_enter = MatchModeOrchestrator::on_game_start(
            "VALORANT-Win64-Shipping.exe",
            TransportLink::UsbC,
            &mut engine,
            &mut journal,
            &path,
        )
        .expect("usbc enter")
        .expect("some transition");
        assert_eq!(usbc_enter.bt_game_mode, None);
        assert_eq!(
            usbc_enter.overdrive_profile,
            OverdriveProfile::LowLatencyGaming
        );

        let exit = MatchModeOrchestrator::on_game_exit(
            "VALORANT-Win64-Shipping.exe",
            &mut engine,
            &mut journal,
            &path,
        )
        .expect("exit")
        .expect("some transition");
        assert!(!exit.in_match);
        assert_eq!(exit.overdrive_profile, OverdriveProfile::HiRes990k);
        assert!(!journal.high_res_timer_active);

        let _ = std::fs::remove_file(&path);
    }
}
