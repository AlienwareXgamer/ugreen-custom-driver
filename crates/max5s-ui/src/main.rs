mod ddc_monitor;
mod dwm_tray;
mod hero_visuals;
mod ipc_client;
mod layout;
mod theme;
mod tuf_v6;
mod win11_chrome;

use eframe::egui;
use layout::{
    ObsidianPalette, ResponsiveSpec, paint_bode_peq_canvas, paint_clipped_card, paint_peak_meter,
    split_columns, split_rows,
};
use max5s_dsp::autoeq::parse_autoeq_txt;
use max5s_dsp::peq::{MAX_BANDS, compute_auto_preamp_db};
use max5s_dsp::presets::CompareSlot;
use max5s_dsp::svf::{BandParams, FilterKind};
use max5s_ipc::{
    AudioAutomationConfig, HeadphoneCommand, IpcRequest, IpcResponse, OverdriveProfile,
    OverdriveTelemetry,
};
use max5s_proto::state::{
    AncMode, HeadphoneState, ONBOARD_EQ_BANDS_HZ, TransportLink, VoicePromptMode,
};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Control,
    EqStudio,
    Diagnostics,
}

const BUTTON_ACTIONS: &[(u8, &str)] = &[
    (0, "Play / Pause"),
    (1, "Next Track"),
    (2, "Previous Track"),
    (3, "Cycle ANC Mode"),
    (4, "Voice Assistant"),
    (5, "Toggle Game Mode"),
];

struct Max5sApp {
    tab: Tab,
    state: HeadphoneState,
    hfp_locked_stereo: bool,
    apo_bound: bool,
    status_line: String,
    peq_bands: [BandParams; MAX_BANDS],
    selected_band: usize,
    onboard_draft_db: [i8; 8],
    autoeq_paste: String,
    apo_heartbeat: u64,
    overdrive: OverdriveTelemetry,
    automation: AudioAutomationConfig,
    compare_slot: CompareSlot,
    device_profile: String,
    button_left_action: u8,
    button_right_action: u8,
    diag_output: String,
    dwm_applied: bool,
    minimized_to_tray: bool,
    _tray_guard: dwm_tray::TrayIconGuard,
}

impl Max5sApp {
    fn new(start_minimized: bool) -> Self {
        Self {
            tab: Tab::Control,
            state: HeadphoneState::default(),
            hfp_locked_stereo: false,
            apo_bound: false,
            status_line: "Ready (0 Hz idle)".to_string(),
            peq_bands: [BandParams::default(); MAX_BANDS],
            selected_band: 0,
            onboard_draft_db: [0; 8],
            autoeq_paste: String::new(),
            apo_heartbeat: 0,
            overdrive: OverdriveTelemetry::default(),
            automation: AudioAutomationConfig::default(),
            compare_slot: CompareSlot::ProfileA,
            device_profile: "UGREEN Studio Max5s (HP208)".to_string(),
            button_left_action: 3,
            button_right_action: 0,
            diag_output: String::new(),
            dwm_applied: false,
            minimized_to_tray: start_minimized,
            _tray_guard: dwm_tray::TrayIconGuard::spawn(),
        }
    }

    fn send_req(&mut self, req: IpcRequest) {
        match ipc_client::send_ipc_request(&req) {
            Ok(IpcResponse::Ack(new_state)) => {
                self.onboard_draft_db = new_state.onboard_eq.bands_db;
                self.state = new_state;
                self.status_line = "ACK confirmed by HP208 / Service".to_string();
            }
            Ok(IpcResponse::Error(e)) => {
                self.status_line = format!("Service rejected: {e}");
            }
            Ok(IpcResponse::Snapshot(snap)) => {
                self.onboard_draft_db = snap.headphone.onboard_eq.bands_db;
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

    fn run_svc_tool(&mut self, args: &[&str], label: &str) {
        let exe = dwm_tray::resolve_sibling_svc_exe();
        match Command::new(&exe).args(args).output() {
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                self.diag_output = format!("{stdout}{stderr}").trim().to_string();
                if out.status.success() {
                    self.status_line = format!("{label} completed cleanly");
                } else {
                    self.status_line =
                        format!("{label} exited with status {:?}", out.status.code());
                }
            }
            Err(e) => {
                self.status_line = format!("Failed to run {}: {e}", exe.display());
            }
        }
    }
}

impl eframe::App for Max5sApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.dwm_applied {
            self.dwm_applied = dwm_tray::apply_win11_obsidian_chrome();
        }

        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if is_minimized != self.minimized_to_tray && is_minimized {
            self.minimized_to_tray = true;
        } else if !is_minimized && self.minimized_to_tray {
            self.minimized_to_tray = false;
        }

        // Only poll shared telemetry on user-driven UI frames when visible (0 Hz when idle/tray).
        if !self.minimized_to_tray {
            if let Some((hb, pl, pr, clips)) = dwm_tray::read_live_apo_telemetry() {
                self.apo_heartbeat = hb;
                self.overdrive.peak_l_dbfs = if pl > 1e-5 { 20.0 * pl.log10() } else { -96.0 };
                self.overdrive.peak_r_dbfs = if pr > 1e-5 { 20.0 * pr.log10() } else { -96.0 };
                self.overdrive.clipper_hits = clips;
            }

            // Drag-and-drop AutoEQ .txt file ingestion
            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            for file in dropped {
                if let Some(path) = file.path
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    let parsed = parse_autoeq_txt(&text);
                    self.peq_bands = parsed.bands;
                    self.autoeq_paste = text;
                    self.status_line = format!(
                        "Loaded {} ({} bands, Preamp {:.1} dB)",
                        path.display(),
                        parsed.active_count,
                        parsed.preamp_db
                    );
                }
            }
        }

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(ObsidianPalette::AMBER, "///");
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
                let (badge, badge_col) = match self.state.link {
                    TransportLink::Bluetooth if self.state.ldac_enabled => {
                        ("LDAC 990k Classic", ObsidianPalette::EMERALD)
                    }
                    TransportLink::Bluetooth => ("BT Fallback (SBC)", ObsidianPalette::AMBER),
                    TransportLink::BluetoothLeAudio => {
                        ("LE Audio LC3", ObsidianPalette::AMBER_SOFT)
                    }
                    TransportLink::UsbC => ("USB-C Lossless", ObsidianPalette::EMERALD),
                    TransportLink::Disconnected => ("Disconnected", ObsidianPalette::MUTED),
                };
                ui.colored_label(badge_col, badge);
                if let Some(bat) = self.state.battery_percent {
                    ui.label(
                        egui::RichText::new(format!("Battery: {bat}%"))
                            .font(egui::FontId::monospace(13.0)),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("To Tray").clicked() {
                        self.minimized_to_tray = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    if ui.button("Refresh").clicked() {
                        self.send_req(IpcRequest::GetSnapshot);
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Control, "Headphone Control");
                ui.selectable_value(&mut self.tab, Tab::EqStudio, "Unified EQ Studio");
                ui.selectable_value(&mut self.tab, Tab::Diagnostics, "AX210 & Diagnostics");
            });
        });

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(ObsidianPalette::MUTED, &self.status_line);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.colored_label(
                        ObsidianPalette::MUTED,
                        "0 Hz Idle | glow iGPU | Secure Boot + Vanguard Safe",
                    );
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let bounds = ui.available_rect_before_wrap();
            let spec = ResponsiveSpec::for_width(bounds.width());
            let inner = bounds.shrink(spec.outer_pad);
            match self.tab {
                Tab::Control => self.ui_control(ui, inner, spec),
                Tab::EqStudio => self.ui_eq_studio(ui, inner, spec),
                Tab::Diagnostics => self.ui_diagnostics(ui, inner, spec),
            }
        });
    }
}

impl Max5sApp {
    fn ui_control(&mut self, ui: &mut egui::Ui, area: egui::Rect, spec: ResponsiveSpec) {
        let panels = if spec.two_col {
            split_columns(area, &[0.45, 0.55], spec.gap)
        } else {
            split_rows(area, &[0.44, 0.56], spec.gap)
        };
        if panels.len() < 2 {
            return;
        }

        let overdrive_rect = panels[0];
        let firmware_rect = panels[1];

        let is_usbc = self.state.link == TransportLink::UsbC;

        let mut next_prof = None;
        let mut next_drive = None;
        paint_clipped_card(ui, overdrive_rect, "AUDIO OVERDRIVE DECK", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (label, prof) in [
                    ("Off / Stock", OverdriveProfile::OffStock),
                    ("Hi-Res 990k", OverdriveProfile::HiRes990k),
                    ("Low-Latency Gaming", OverdriveProfile::LowLatencyGaming),
                ] {
                    if ui
                        .selectable_label(self.overdrive.profile == prof, label)
                        .clicked()
                    {
                        next_prof = Some(prof);
                    }
                }
            });
            ui.add_space(6.0);
            let rf_pill = if self.overdrive.wifi_24ghz_risk {
                "2.4 GHz Risk"
            } else {
                "3-DH5 Clean"
            };
            let buf_pill = match self.overdrive.usb_buffer_ms {
                Some(ms) => format!("USB-C: {ms:.2} ms"),
                None => "USB-C: Fixed 10 ms".to_string(),
            };
            let hr_pill = if self.overdrive.headroom_6db_unlocked {
                "+6 dB Unlocked"
            } else {
                "Stock Headroom"
            };
            ui.label(
                egui::RichText::new(format!(
                    "[{rf_pill}]  [{buf_pill}]  [{hr_pill}]  [Clips: {}]",
                    self.overdrive.clipper_hits
                ))
                .font(egui::FontId::monospace(12.0)),
            );
            ui.add_space(6.0);
            let mut drive = self.overdrive.acoustic_drive_db;
            if ui
                .add(egui::Slider::new(&mut drive, 0.0..=6.0).text("Acoustic Overdrive (dB)"))
                .changed()
            {
                next_drive = Some(drive);
            }
            ui.add_space(8.0);
            ui.colored_label(
                ObsidianPalette::MUTED,
                "Zero Kernel Risk | Atomic state_journal.json Rollback",
            );
        });
        if let Some(p) = next_prof {
            self.overdrive.profile = p;
            self.send_req(IpcRequest::SetOverdriveProfile(p));
        }
        if let Some(d) = next_drive {
            self.overdrive.acoustic_drive_db = d;
            self.send_req(IpcRequest::SetAcousticDriveDb(d));
        }

        let mut pending_cmd: Option<HeadphoneCommand> = None;
        let mut pending_hfp: Option<bool> = None;
        let mut pending_auto: Option<AudioAutomationConfig> = None;

        paint_clipped_card(
            ui,
            firmware_rect,
            "FIRMWARE & RADIO CONTROLS (HP208)",
            |ui| {
                if is_usbc {
                    ui.colored_label(
                    ObsidianPalette::AMBER,
                    "USB-C digital audio active -- Bluetooth radio off; SPP/BLE controls paused.",
                );
                    ui.add_space(4.0);
                }

                ui.add_enabled_ui(!is_usbc, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let mut ldac = self.state.ldac_enabled;
                        if ui.checkbox(&mut ldac, "Auto-LDAC (990 kbps)").changed() {
                            pending_cmd = Some(HeadphoneCommand::SetLdac(ldac));
                        }
                        let mut mp = self.state.multipoint_enabled;
                        if ui.checkbox(&mut mp, "Dual-Device Multipoint").changed() {
                            pending_cmd = Some(HeadphoneCommand::SetMultipoint(mp));
                        }
                    });
                    if self.state.ldac_enabled && self.state.multipoint_enabled {
                        ui.colored_label(
                            ObsidianPalette::AMBER,
                            "Warning: Multipoint destabilizes 990 kbps LDAC.",
                        );
                    }

                    ui.separator();
                    ui.label("45 dB Hybrid ANC:");
                    ui.horizontal_wrapped(|ui| {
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
                                pending_cmd = Some(HeadphoneCommand::SetAnc(mode));
                            }
                        }
                    });

                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let mut gm = self.state.game_mode_enabled;
                        if ui.checkbox(&mut gm, "Game Mode (0.08 s)").changed() {
                            pending_cmd = Some(HeadphoneCommand::SetGameMode(gm));
                        }
                        let mut sa = self.state.spatial_audio_enabled;
                        if ui.checkbox(&mut sa, "Spatial Audio").changed() {
                            pending_cmd = Some(HeadphoneCommand::SetSpatialAudio(sa));
                        }
                        let mut hfp_lock = self.hfp_locked_stereo;
                        if ui
                            .checkbox(&mut hfp_lock, "Stereo Lock (Disable HFP)")
                            .changed()
                        {
                            pending_hfp = Some(hfp_lock);
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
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
                                pending_cmd = Some(HeadphoneCommand::SetVoicePrompt(vp));
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.label("Button Remap:");
                        let left_label = BUTTON_ACTIONS
                            .iter()
                            .find(|(id, _)| *id == self.button_left_action)
                            .map(|(_, s)| *s)
                            .unwrap_or("Custom");
                        egui::ComboBox::from_id_salt("btn_left")
                            .selected_text(format!("L: {left_label}"))
                            .show_ui(ui, |ui| {
                                for &(id, lbl) in BUTTON_ACTIONS {
                                    ui.selectable_value(&mut self.button_left_action, id, lbl);
                                }
                            });
                        let right_label = BUTTON_ACTIONS
                            .iter()
                            .find(|(id, _)| *id == self.button_right_action)
                            .map(|(_, s)| *s)
                            .unwrap_or("Custom");
                        egui::ComboBox::from_id_salt("btn_right")
                            .selected_text(format!("R: {right_label}"))
                            .show_ui(ui, |ui| {
                                for &(id, lbl) in BUTTON_ACTIONS {
                                    ui.selectable_value(&mut self.button_right_action, id, lbl);
                                }
                            });
                        if ui.button("Apply Remap").clicked() {
                            pending_cmd = Some(HeadphoneCommand::SetButtonRemap {
                                left_action: self.button_left_action,
                                right_action: self.button_right_action,
                            });
                        }
                    });
                });

                ui.separator();
                ui.horizontal_wrapped(|ui| {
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
                        pending_auto = Some(self.automation.clone());
                    }
                });
            },
        );

        if let Some(cmd) = pending_cmd {
            self.dispatch_cmd(cmd);
        }
        if let Some(lock) = pending_hfp {
            self.send_req(IpcRequest::SetHfpStereoLock(lock));
        }
        if let Some(cfg) = pending_auto {
            self.send_req(IpcRequest::SetAutomationConfig(cfg));
        }
    }

    fn ui_eq_studio(&mut self, ui: &mut egui::Ui, area: egui::Rect, spec: ResponsiveSpec) {
        let rows = split_rows(area, &[0.29, 0.71], spec.gap);
        if rows.len() < 2 {
            return;
        }

        let mut eq_cmd: Option<HeadphoneCommand> = None;
        paint_clipped_card(ui, rows[0], "ONBOARD 8-BAND EQ (HEADPHONE DSP)", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Flatten to 0 dB (+6 dB Headroom)").clicked() {
                    self.onboard_draft_db = [0; 8];
                    eq_cmd = Some(HeadphoneCommand::SetOnboardEq([0; 8]));
                }
                if ui.button("Apply Custom 8-Band").clicked() {
                    eq_cmd = Some(HeadphoneCommand::SetOnboardEq(self.onboard_draft_db));
                }
            });
            ui.horizontal(|ui| {
                for (i, hz) in ONBOARD_EQ_BANDS_HZ.iter().enumerate() {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{hz}Hz"))
                                .font(egui::FontId::monospace(11.0)),
                        );
                        ui.add(
                            egui::DragValue::new(&mut self.onboard_draft_db[i])
                                .range(-6..=6)
                                .suffix(" dB"),
                        );
                    });
                }
            });
        });
        if let Some(cmd) = eq_cmd {
            self.dispatch_cmd(cmd);
        }

        let mut run_cal = false;
        let auto_preamp = compute_auto_preamp_db(&self.peq_bands, 48_000.0);
        let peak_l_lin = if self.overdrive.peak_l_dbfs > -95.0 {
            10.0_f32.powf(self.overdrive.peak_l_dbfs / 20.0)
        } else {
            0.0
        };
        let peak_r_lin = if self.overdrive.peak_r_dbfs > -95.0 {
            10.0_f32.powf(self.overdrive.peak_r_dbfs / 20.0)
        } else {
            0.0
        };

        paint_clipped_card(
            ui,
            rows[1],
            "HOST 16-BAND LOG BODE PEQ + APO TELEMETRY",
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "APO Heartbeat: {} | Bound: {} | Auto-Preamp: {auto_preamp:+.2} dB",
                            self.apo_heartbeat, self.apo_bound
                        ))
                        .font(egui::FontId::monospace(12.0)),
                    );
                    ui.separator();
                    ui.selectable_value(&mut self.compare_slot, CompareSlot::ProfileA, "Profile A");
                    ui.selectable_value(&mut self.compare_slot, CompareSlot::ProfileB, "Profile B");
                    ui.selectable_value(&mut self.compare_slot, CompareSlot::Bypass, "Bypass");
                    if ui.button("Run Loopback Sweep").clicked() {
                        run_cal = true;
                    }
                });

                let bode_rect = egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::Vec2::new(ui.available_width().max(120.0), 115.0),
                );
                ui.allocate_rect(bode_rect, egui::Sense::hover());
                paint_bode_peq_canvas(
                    ui,
                    bode_rect,
                    &self.peq_bands,
                    48_000.0,
                    self.compare_slot == CompareSlot::Bypass,
                );

                ui.horizontal_wrapped(|ui| {
                    ui.label("Band:");
                    egui::ComboBox::from_id_salt("peq_band_idx")
                        .selected_text(format!("B{}", self.selected_band + 1))
                        .show_ui(ui, |ui| {
                            for idx in 0..MAX_BANDS {
                                ui.selectable_value(
                                    &mut self.selected_band,
                                    idx,
                                    format!("Band {}", idx + 1),
                                );
                            }
                        });
                    let band = &mut self.peq_bands[self.selected_band];
                    ui.checkbox(&mut band.enabled, "On");
                    egui::ComboBox::from_id_salt("peq_band_kind")
                        .selected_text(format!("{:?}", band.kind))
                        .show_ui(ui, |ui| {
                            for k in [
                                FilterKind::Peak,
                                FilterKind::LowShelf,
                                FilterKind::HighShelf,
                                FilterKind::LowPass,
                                FilterKind::HighPass,
                                FilterKind::Bypass,
                            ] {
                                ui.selectable_value(&mut band.kind, k, format!("{k:?}"));
                            }
                        });
                    ui.add(
                        egui::DragValue::new(&mut band.freq_hz)
                            .range(20.0..=20_000.0)
                            .speed(10.0)
                            .suffix(" Hz"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut band.gain_db)
                            .range(-12.0..=12.0)
                            .speed(0.1)
                            .suffix(" dB"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut band.q)
                            .range(0.2..=12.0)
                            .speed(0.05)
                            .prefix("Q "),
                    );
                });

                paint_peak_meter(ui, "L", peak_l_lin);
                paint_peak_meter(ui, "R", peak_r_lin);

                ui.horizontal(|ui| {
                    ui.add_sized(
                        [ui.available_width() - 165.0, 26.0],
                        egui::TextEdit::singleline(&mut self.autoeq_paste).hint_text(
                            "Drop AutoEQ .txt file anywhere or paste preset lines here...",
                        ),
                    );
                    if ui.button("Import AutoEQ .txt").clicked() {
                        let parsed = parse_autoeq_txt(&self.autoeq_paste);
                        self.peq_bands = parsed.bands;
                        self.status_line = format!(
                            "Imported {} AutoEQ bands (Preamp {:.1} dB)",
                            parsed.active_count, parsed.preamp_db
                        );
                    }
                });
            },
        );

        if run_cal {
            self.run_svc_tool(&["audio-calibrate"], "Digital loopback calibration");
        }
    }

    fn ui_diagnostics(&mut self, ui: &mut egui::Ui, area: egui::Rect, spec: ResponsiveSpec) {
        let cols = if spec.two_col {
            split_columns(area, &[0.50, 0.50], spec.gap)
        } else {
            split_rows(area, &[0.48, 0.52], spec.gap)
        };
        if cols.len() < 2 {
            return;
        }

        let mut action: Option<&'static str> = None;
        paint_clipped_card(ui, cols[0], "INTEL AX210 & WINDOWS 11 COMPLIANCE", |ui| {
            ui.label("Keep AX210 Wi-Fi on 5/6 GHz so LDAC holds 3-DH5 (46.9% airtime).");
            ui.label(
                egui::RichText::new(format!(
                    "HFP Stereo-Lock Active: {} | APO Bound: {} | Heartbeat: {}",
                    self.hfp_locked_stereo, self.apo_bound, self.apo_heartbeat
                ))
                .font(egui::FontId::monospace(12.0)),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Run AX210 Check").clicked() {
                    action = Some("ax210");
                }
                if ui.button("Run BT Scan").clicked() {
                    action = Some("btscan");
                }
            });
            ui.add_space(6.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.diag_output)
                        .font(egui::FontId::monospace(11.0))
                        .desired_width(f32::INFINITY),
                );
            });
        });

        paint_clipped_card(ui, cols[1], "VERIFICATION & EMERGENCY RECOVERY", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Verify Live LDAC (WPR)").clicked() {
                    action = Some("wpr");
                }
                if ui.button("Run Digital Loopback Sweep").clicked() {
                    action = Some("cal");
                }
                if ui.button("Emergency Restore All Defaults").clicked() {
                    action = Some("restore");
                }
            });
            ui.add_space(8.0);
            ui.colored_label(
                ObsidianPalette::MUTED,
                "Emergency Restore reverses FxProperties, HFP Stereo-Lock, AVRCP, AX210 USB sleep, and MMCSS atomically.",
            );
        });

        match action {
            Some("ax210") => self.run_svc_tool(&["ax210-check"], "AX210 check"),
            Some("btscan") => self.run_svc_tool(&["bt-scan"], "Bluetooth scan"),
            Some("cal") => self.run_svc_tool(&["audio-calibrate"], "Loopback sweep"),
            Some("wpr") => {
                let script = dwm_tray::resolve_verify_ldac_script();
                let _ = Command::new("powershell")
                    .args([
                        "-ExecutionPolicy",
                        "Bypass",
                        "-File",
                        &script.to_string_lossy(),
                        "-DownloadWprp",
                    ])
                    .spawn();
                self.status_line = format!("Launched {}", script.display());
            }
            Some("restore") => self.send_req(IpcRequest::RestoreDefaults),
            _ => {}
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("ddc-probe") {
        if let Err(e) = ddc_monitor::run_ddc_probe() {
            eprintln!("ddc-probe error: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let start_minimized = args.iter().any(|a| a == "--minimized");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(true)
            .with_inner_size([1040.0, 680.0])
            .with_min_inner_size([640.0, 500.0])
            .with_visible(!start_minimized),
        ..Default::default()
    };
    eframe::run_native(
        dwm_tray::APP_WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            theme::install_studio_fonts(&cc.egui_ctx);
            theme::apply_studio_style(&cc.egui_ctx, 1.0);
            let chrome_ok = win11_chrome::apply_win11_chrome(cc, false);
            let mut app = Max5sApp::new(start_minimized);
            app.dwm_applied = chrome_ok;
            Ok(Box::new(app))
        }),
    )
}
