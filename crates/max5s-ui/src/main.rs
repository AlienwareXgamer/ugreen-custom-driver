mod ddc_monitor;
mod ipc_client;

use eframe::egui;
use max5s_dsp::autoeq::parse_autoeq_txt;
use max5s_dsp::peq::MAX_BANDS;
use max5s_dsp::presets::CompareSlot;
use max5s_dsp::svf::BandParams;
use max5s_ipc::{
    AudioAutomationConfig, HeadphoneCommand, IpcRequest, IpcResponse, OverdriveProfile,
    OverdriveTelemetry,
};
use max5s_proto::state::{
    AncMode, HeadphoneState, ONBOARD_EQ_BANDS_HZ, TransportLink, VoicePromptMode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Control,
    EqStudio,
    Diagnostics,
}

struct Max5sApp {
    tab: Tab,
    state: HeadphoneState,
    hfp_locked_stereo: bool,
    apo_bound: bool,
    status_line: String,
    peq_bands: [BandParams; MAX_BANDS],
    autoeq_paste: String,
    apo_heartbeat: u64,
    overdrive: OverdriveTelemetry,
    automation: AudioAutomationConfig,
    compare_slot: CompareSlot,
    device_profile: String,
}

impl Default for Max5sApp {
    fn default() -> Self {
        Self {
            tab: Tab::Control,
            state: HeadphoneState::default(),
            hfp_locked_stereo: false,
            apo_bound: false,
            status_line: "Ready (0 Hz idle)".to_string(),
            peq_bands: [BandParams::default(); MAX_BANDS],
            autoeq_paste: String::new(),
            apo_heartbeat: 0,
            overdrive: OverdriveTelemetry::default(),
            automation: AudioAutomationConfig::default(),
            compare_slot: CompareSlot::ProfileA,
            device_profile: "UGREEN Studio Max5s (HP208)".to_string(),
        }
    }
}

impl Max5sApp {
    fn send_req(&mut self, req: IpcRequest) {
        match ipc_client::send_ipc_request(&req) {
            Ok(IpcResponse::Ack(new_state)) => {
                self.state = new_state;
                self.status_line = "ACK confirmed by HP208".to_string();
            }
            Ok(IpcResponse::Error(e)) => {
                self.status_line = format!("Service rejected: {e}");
            }
            Ok(IpcResponse::Snapshot(snap)) => {
                self.state = snap.headphone;
                self.hfp_locked_stereo = snap.hfp_locked_stereo;
                self.apo_bound = snap.apo_bound;
            }
            Err(e) => {
                self.status_line = e;
            }
        }
    }

    fn dispatch_cmd(&mut self, cmd: HeadphoneCommand) {
        self.send_req(IpcRequest::SendCommand(cmd));
    }
}

impl eframe::App for Max5sApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = egui::Color32::from_rgb(8, 9, 11);
        visuals.widgets.active.bg_fill = egui::Color32::from_rgb(245, 166, 35);
        ctx.set_visuals(visuals);

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Ugreen custom Driver");
                ui.separator();
                egui::ComboBox::from_id_salt("device_profile")
                    .selected_text(&self.device_profile)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.device_profile,
                            "UGREEN Studio Max5s (HP208)".to_string(),
                            "UGREEN Studio Max5s (HP208)",
                        );
                        ui.selectable_value(
                            &mut self.device_profile,
                            "UGREEN HiTune Max5c (HP203)".to_string(),
                            "UGREEN HiTune Max5c (HP203)",
                        );
                    });
                ui.separator();
                let badge = match self.state.link {
                    TransportLink::Bluetooth if self.state.ldac_enabled => "LDAC 990k Classic",
                    TransportLink::Bluetooth => "BT Fallback (SBC)",
                    TransportLink::BluetoothLeAudio => "LE Audio LC3",
                    TransportLink::UsbC => "USB-C Lossless",
                    TransportLink::Disconnected => "Disconnected",
                };
                ui.label(badge);
                if let Some(bat) = self.state.battery_percent {
                    ui.label(format!("Battery: {bat}%"));
                }
            });
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Control, "Headphone Control");
                ui.selectable_value(&mut self.tab, Tab::EqStudio, "Unified EQ Studio");
                ui.selectable_value(&mut self.tab, Tab::Diagnostics, "AX210 & Diagnostics");
            });
        });

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status_line);
                if ui.button("Refresh Snapshot").clicked() {
                    match ipc_client::send_ipc_request(&IpcRequest::GetSnapshot) {
                        Ok(IpcResponse::Snapshot(snap)) => {
                            self.state = snap.headphone;
                            self.hfp_locked_stereo = snap.hfp_locked_stereo;
                            self.apo_bound = snap.apo_bound;
                            self.status_line = "Snapshot refreshed".to_string();
                        }
                        Ok(IpcResponse::Error(e)) => self.status_line = e,
                        Err(e) => self.status_line = e,
                        _ => {}
                    }
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Control => self.ui_control(ui),
            Tab::EqStudio => self.ui_eq_studio(ui),
            Tab::Diagnostics => self.ui_diagnostics(ui),
        });
    }
}

impl Max5sApp {
    fn ui_control(&mut self, ui: &mut egui::Ui) {
        ui.heading("Audio Overdrive Control Deck");
        ui.horizontal(|ui| {
            for (label, prof) in [
                ("Off / Stock", OverdriveProfile::OffStock),
                ("Hi-Res 990k Overdrive", OverdriveProfile::HiRes990k),
                (
                    "Low-Latency Gaming Overdrive",
                    OverdriveProfile::LowLatencyGaming,
                ),
            ] {
                if ui
                    .selectable_label(self.overdrive.profile == prof, label)
                    .clicked()
                {
                    self.overdrive.profile = prof;
                    self.send_req(IpcRequest::SetOverdriveProfile(prof));
                }
            }
        });
        ui.horizontal(|ui| {
            let rf_pill = if self.overdrive.wifi_24ghz_risk { "2.4 GHz Risk" } else { "3-DH5 Clean" };
            let buf_pill = match self.overdrive.usb_buffer_ms {
                Some(ms) => format!("USB-C Buffer: {ms:.2} ms"),
                None => "USB-C Buffer: Fixed 10 ms".to_string(),
            };
            let hr_pill = if self.overdrive.headroom_6db_unlocked { "+6 dB Unlocked" } else { "Stock Headroom" };
            ui.label(format!("[{rf_pill}]  [{buf_pill}]  [{hr_pill}]  [Clipper Hits: {}]  [Zero Kernel Risk · Auto-Rollback]", self.overdrive.clipper_hits));
        });
        let mut drive = self.overdrive.acoustic_drive_db;
        if ui
            .add(egui::Slider::new(&mut drive, 0.0..=6.0).text("Acoustic Overdrive (dB)"))
            .changed()
        {
            self.overdrive.acoustic_drive_db = drive;
            self.send_req(IpcRequest::SetAcousticDriveDb(drive));
        }
        ui.separator();

        ui.heading("Firmware & Radio Controls");
        ui.horizontal(|ui| {
            let mut ldac = self.state.ldac_enabled;
            if ui.checkbox(&mut ldac, "LDAC Hi-Res (990 kbps)").changed() {
                self.dispatch_cmd(HeadphoneCommand::SetLdac(ldac));
            }
            let mut mp = self.state.multipoint_enabled;
            if ui.checkbox(&mut mp, "Dual-Device Multipoint").changed() {
                self.dispatch_cmd(HeadphoneCommand::SetMultipoint(mp));
            }
        });
        if self.state.ldac_enabled && self.state.multipoint_enabled {
            ui.colored_label(
                egui::Color32::YELLOW,
                "Warning: Multipoint destabilizes 990 kbps LDAC.",
            );
        }

        ui.separator();
        ui.label("45 dB Hybrid ANC:");
        ui.horizontal(|ui| {
            for (label, mode) in [
                ("Off", AncMode::Off),
                ("Transparency", AncMode::Transparency),
                ("Adaptive", AncMode::Adaptive),
                ("Lv 1", AncMode::Manual(1)),
                ("Lv 2", AncMode::Manual(2)),
                ("Lv 3", AncMode::Manual(3)),
                ("Lv 4", AncMode::Manual(4)),
                ("Lv 5", AncMode::Manual(5)),
            ] {
                if ui
                    .selectable_label(self.state.anc_mode == mode, label)
                    .clicked()
                {
                    self.dispatch_cmd(HeadphoneCommand::SetAnc(mode));
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            let mut gm = self.state.game_mode_enabled;
            if ui.checkbox(&mut gm, "Game Mode (0.08 s)").changed() {
                self.dispatch_cmd(HeadphoneCommand::SetGameMode(gm));
            }
            let mut sa = self.state.spatial_audio_enabled;
            if ui.checkbox(&mut sa, "Spatial Audio").changed() {
                self.dispatch_cmd(HeadphoneCommand::SetSpatialAudio(sa));
            }
        });

        ui.horizontal(|ui| {
            ui.label("Voice Prompts:");
            for (label, vp) in [
                ("English", VoicePromptMode::English),
                ("Chinese", VoicePromptMode::Chinese),
                ("Beep", VoicePromptMode::Beep),
            ] {
                if ui
                    .selectable_label(self.state.voice_prompt == vp, label)
                    .clicked()
                {
                    self.dispatch_cmd(HeadphoneCommand::SetVoicePrompt(vp));
                }
            }
        });

        ui.separator();
        ui.heading("Automation & Context Rules");
        ui.horizontal(|ui| {
            let mut changed = false;
            changed |= ui
                .checkbox(&mut self.automation.etw_valorant_auto, "Valorant ETW Auto")
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.automation.discord_stereo_shield,
                    "Discord Stereo Shield",
                )
                .changed();
            changed |= ui
                .checkbox(&mut self.automation.anc_hotkey_enabled, "ANC Hotkey")
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.automation.auto_transparency_on_pause,
                    "Auto-Transparency on Pause",
                )
                .changed();
            if changed {
                self.send_req(IpcRequest::SetAutomationConfig(self.automation.clone()));
            }
        });
    }

    fn ui_eq_studio(&mut self, ui: &mut egui::Ui) {
        ui.heading("Onboard 8-Band EQ");
        ui.horizontal(|ui| {
            if ui.button("Flatten to 0 dB").clicked() {
                self.dispatch_cmd(HeadphoneCommand::SetOnboardEq([0; 8]));
            }
        });
        ui.horizontal(|ui| {
            for (i, hz) in ONBOARD_EQ_BANDS_HZ.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.label(format!("{hz}Hz"));
                    ui.label(format!("{} dB", self.state.onboard_eq.bands_db[i]));
                });
            }
        });

        ui.separator();
        ui.heading("Host 16-Band PEQ, A/B Compare & Loopback Calibration");
        ui.horizontal(|ui| {
            ui.label(format!(
                "APO Heartbeat: {} | APO Bound: {}",
                self.apo_heartbeat, self.apo_bound
            ));
            ui.separator();
            ui.selectable_value(&mut self.compare_slot, CompareSlot::ProfileA, "Profile A");
            ui.selectable_value(&mut self.compare_slot, CompareSlot::ProfileB, "Profile B");
            ui.selectable_value(&mut self.compare_slot, CompareSlot::Bypass, "Bypass");
            if ui.button("Run Loopback Sweep").clicked() {
                let _ = std::process::Command::new("cargo")
                    .args(["run", "-p", "max5s-svc", "--", "audio-calibrate"])
                    .spawn();
                self.status_line = "Started digital loopback sweep".to_string();
            }
        });
        ui.text_edit_multiline(&mut self.autoeq_paste);
        if ui.button("Import AutoEQ .txt").clicked() {
            let parsed = parse_autoeq_txt(&self.autoeq_paste);
            self.peq_bands = parsed.bands;
            self.status_line = format!(
                "Imported {} AutoEQ bands (Preamp: {:.1} dB)",
                parsed.active_count, parsed.preamp_db
            );
        }
    }

    fn ui_diagnostics(&mut self, ui: &mut egui::Ui) {
        ui.heading("Intel AX210 & Windows 11 Compliance");
        ui.label("Keep AX210 Wi-Fi on 5 GHz or 6 GHz for 3-DH5 LDAC 990 kbps stability.");
        ui.label(format!(
            "HFP Stereo-Lock Active: {}",
            self.hfp_locked_stereo
        ));

        ui.horizontal(|ui| {
            if ui.button("Run WPR ETW LDAC Verification").clicked() {
                let _ = std::process::Command::new("powershell")
                    .args([
                        "-ExecutionPolicy",
                        "Bypass",
                        "-File",
                        "tools/verify-ldac-etw.ps1",
                    ])
                    .spawn();
                self.status_line = "Launched verify-ldac-etw.ps1".to_string();
            }
            if ui.button("Emergency Restore All Defaults").clicked() {
                match ipc_client::send_ipc_request(&IpcRequest::RestoreDefaults) {
                    Ok(IpcResponse::Ack(s)) => {
                        self.state = s;
                        self.status_line = "Restored all OS/HFP/FX defaults".to_string();
                    }
                    Ok(IpcResponse::Error(e)) => self.status_line = e,
                    Err(e) => self.status_line = e,
                    _ => {}
                }
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("ddc-probe") {
        if let Err(e) = ddc_monitor::run_ddc_probe() {
            eprintln!("ddc-probe error: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 600.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Ugreen custom Driver",
        options,
        Box::new(|_cc| Ok(Box::new(Max5sApp::default()))),
    )
}
