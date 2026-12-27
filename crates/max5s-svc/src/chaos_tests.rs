use crate::apo_bind::AudiodgWatchdog;
use crate::ax210::restore_all;
use crate::bt_transport::{BtSession, BtTransport};
use crate::etw_orchestrator::MatchModeOrchestrator;
use crate::overdrive::OverdriveEngine;
use max5s_ipc::StateJournal;
use max5s_proto::opcodes::OpcodeRegistry;
use max5s_proto::state::TransportLink;
use std::time::{Duration, Instant};

struct DropAfterFirstTransport {
    calls: usize,
}

impl BtTransport for DropAfterFirstTransport {
    fn is_connected(&self) -> bool {
        self.calls == 0
    }

    fn send_and_await_ack(
        &mut self,
        _frame: &[u8],
        _timeout_ms: u64,
        _retries: u8,
    ) -> Result<Vec<u8>, String> {
        self.calls += 1;
        if self.calls == 1 {
            Ok(vec![0x00])
        } else {
            Err("Bluetooth link dropped mid-command".to_string())
        }
    }
}

#[test]
fn chaos_bt_disconnect_mid_command_does_not_fake_ack() {
    let json = include_str!("../../../config/hp208_opcodes.json")
        .replace("\"verified\": false", "\"verified\": true");
    let reg = OpcodeRegistry::from_json_str(&json).expect("valid json");
    let mut session = BtSession::new(DropAfterFirstTransport { calls: 0 }, reg, "ug1");
    session.query_status().expect("initial query succeeds");
    let err = session
        .set_ldac(true)
        .expect_err("mid-command disconnect must fail");
    assert!(err.contains("dropped"));
    assert!(!session.state.ldac_enabled);
}

#[test]
fn chaos_usbc_hotplug_race_during_valorant_match() {
    let dir = std::env::temp_dir().join("max5s_chaos_hotplug");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("state_journal.json");

    let mut journal = StateJournal::default();
    let mut engine = OverdriveEngine::new();

    for link in [
        TransportLink::Bluetooth,
        TransportLink::UsbC,
        TransportLink::Bluetooth,
        TransportLink::UsbC,
    ] {
        let tr = MatchModeOrchestrator::on_game_start(
            "VALORANT-Win64-Shipping.exe",
            link,
            &mut engine,
            &mut journal,
            &path,
        )
        .expect("start ok");
        assert!(tr.is_some());
    }

    let exit = MatchModeOrchestrator::on_game_exit(
        "VALORANT-Win64-Shipping.exe",
        &mut engine,
        &mut journal,
        &path,
    )
    .expect("exit ok");
    assert!(exit.is_some());
    assert!(!journal.high_res_timer_active);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn chaos_audiodg_double_fault_triggers_rollback() {
    let dir = std::env::temp_dir().join("max5s_chaos_wd");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("state_journal.json");

    let dirty = StateJournal {
        endpoint_fx_backups: vec![("ep1".to_string(), "fx1".to_string())],
        mmcss_pro_audio_modified: true,
        high_res_timer_active: true,
        ..Default::default()
    };
    dirty.save_atomic(&path).expect("save dirty");

    let mut wd = AudiodgWatchdog::new();
    let t0 = Instant::now();
    assert!(!wd.record_fault(t0));
    assert!(wd.record_fault(t0 + Duration::from_secs(5)));

    restore_all(&path).expect("restore_all succeeds");
    let loaded = StateJournal::load(&path).expect("load");
    assert!(loaded.endpoint_fx_backups.is_empty());
    assert!(!loaded.mmcss_pro_audio_modified);
    assert!(!loaded.high_res_timer_active);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn chaos_dirty_journal_recovery_is_idempotent() {
    let dir = std::env::temp_dir().join("max5s_chaos_idem");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("state_journal.json");

    let dirty = StateJournal {
        avrcp_abs_vol_disabled: true,
        ax210_power_tweaked: true,
        ..Default::default()
    };
    dirty.save_atomic(&path).expect("save dirty");

    restore_all(&path).expect("first restore");
    restore_all(&path).expect("second restore");
    let loaded = StateJournal::load(&path).expect("load");
    assert_eq!(loaded, StateJournal::default());

    let _ = std::fs::remove_file(&path);
}

#[test]
fn chaos_windows_update_26h2_drift_detected_and_healed_idempotently() {
    use crate::drift_guard::{DriftAuditInput, audit_stack_comprehensive, heal_stack};

    let dir = std::env::temp_dir().join("max5s_chaos_wu_26h2");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("state_journal.json");

    let mut journal = StateJournal {
        hfp_disabled: true,
        ..Default::default()
    };

    let drifted = DriftAuditInput {
        os_build: 27_600,
        apo_dll_present: true,
        local_service_acl_ok: false,
        fx_properties_intact: false,
        asus_sci_reverted: true,
        ax210_power_reset: true,
        le_audio_stack_toggled: true,
    };

    let report = audit_stack_comprehensive(&drifted, &journal);
    assert_eq!(report.items.len(), 6);
    let healed1 = heal_stack(&report, &mut journal, &path).expect("first heal");
    assert_eq!(healed1, 6);
    assert!(!journal.hfp_disabled);
    assert!(journal.ax210_power_tweaked);

    // Post-heal clean check is idempotent
    let clean = DriftAuditInput {
        os_build: 27_600,
        apo_dll_present: true,
        local_service_acl_ok: true,
        fx_properties_intact: true,
        asus_sci_reverted: false,
        ax210_power_reset: false,
        le_audio_stack_toggled: false,
    };
    let post_report = audit_stack_comprehensive(&clean, &journal);
    assert!(post_report.items.is_empty());
    assert_eq!(
        heal_stack(&post_report, &mut journal, &path).expect("second heal"),
        0
    );

    let _ = std::fs::remove_file(&path);
}
