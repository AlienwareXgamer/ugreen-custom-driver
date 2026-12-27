mod ddc_monitor;
mod dwm_tray;
mod hero_visuals;
mod home;
mod ipc_client;
mod layout;
mod overlays;
mod shell;
mod theme;
mod tuf_v6;
mod win11_chrome;
mod worker;

use eframe::egui;
use home::{HomeAction, HomeContext, paint_home_cockpit};
use layout::{
    ObsidianPalette, ResponsiveSpec, paint_bode_peq_canvas, paint_clipped_card, paint_peak_meter,
    responsive_body, split_columns, split_rows,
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
use overlays::{
    ActivityLog, LogSeverity, RollbackDecision, ToastStack, paint_activity_log_drawer,
    paint_rollback_modal, paint_toast_stack,
};
use shell::{AppRoute, ShellAction, ShellSettings, paint_footer, paint_sidebar, paint_top_bar};
use std::process::Command;
use theme::{BadgeTone, ModeAccent, StudioTheme, font_body, font_micro, font_mono_metric};
use tuf_v6::{meta_badge, obsidian_panel, section_header, underlined_subtabs};
use worker::{UiWorker, WorkerResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioSubTab {
    Control,
    EqStudio,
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
    route: AppRoute,
    audio_subtab: AudioSubTab,
    state: HeadphoneState,
    hfp_locked_stereo: bool,
    apo_bound: bool,
    verified_write_opcodes: usize,
    service_online: bool,
    peq_bands: [BandParams; MAX_BANDS],
    selected_band: usize,
    onboard_draft_db: [i8; 8],
    autoeq_paste: String,
    apo_heartbeat: u64,
    overdrive: OverdriveTelemetry,
    drive_draft_db: f32,
    automation: AudioAutomationConfig,
    compare_slot: CompareSlot,
    button_left_action: u8,
    button_right_action: u8,
    diag_output: String,
    peak_history: [f32; 32],
    peak_history_len: usize,
    dwm_applied: bool,
    minimized_to_tray: bool,
    settings: ShellSettings,
    log: ActivityLog,
    toasts: ToastStack,
    log_drawer_open: bool,
    rollback_modal_open: bool,
    last_font_scale: f32,
    worker: UiWorker,
    _tray_guard: dwm_tray::TrayIconGuard,
}

impl Max5sApp {
    fn new(start_minimized: bool, ctx: Option<egui::Context>) -> Self {
        let worker = UiWorker::spawn(ctx);
        worker.send_ipc("Startup Sync", IpcRequest::GetSnapshot, false);

        let mut log = ActivityLog::default();
        log.push(
            LogSeverity::Info,
            "Console",
            "Initialized TUF Obsidian Minimal · Studio Edition (0 Hz idle, glow iGPU)",
        );

        Self {
            route: AppRoute::Home,
            audio_subtab: AudioSubTab::Control,
            state: HeadphoneState::default(),
            hfp_locked_stereo: false,
            apo_bound: false,
            verified_write_opcodes: 0,
            service_online: false,
            peq_bands: [BandParams::default(); MAX_BANDS],
            selected_band: 0,
            onboard_draft_db: [0; 8],
            autoeq_paste: String::new(),
            apo_heartbeat: 0,
            overdrive: OverdriveTelemetry::default(),
            drive_draft_db: 0.0,
            automation: AudioAutomationConfig::default(),
            compare_slot: CompareSlot::ProfileA,
            button_left_action: 3,
            button_right_action: 0,
            diag_output: String::new(),
            peak_history: [0.0; 32],
            peak_history_len: 0,
            dwm_applied: false,
            minimized_to_tray: start_minimized,
            settings: ShellSettings {
                start_minimized,
                ..Default::default()
            },
            log,
            toasts: ToastStack::default(),
            log_drawer_open: false,
            rollback_modal_open: false,
            last_font_scale: 1.0,
            worker,
            _tray_guard: dwm_tray::TrayIconGuard::spawn(),
        }
    }

    fn push_peak_sample(&mut self, sample: f32) {
        let val = if sample.is_finite() {
            sample.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if self.peak_history_len < self.peak_history.len() {
            self.peak_history[self.peak_history_len] = val;
            self.peak_history_len += 1;
        } else {
            self.peak_history.rotate_left(1);
            self.peak_history[self.peak_history.len() - 1] = val;
        }
    }

    fn send_req(&self, label: &str, req: IpcRequest, refresh_after_ack: bool) {
        self.worker.send_ipc(label, req, refresh_after_ack);
    }

    fn dispatch_cmd(&self, label: &str, cmd: HeadphoneCommand) {
        self.send_req(label, IpcRequest::SendCommand(cmd), true);
    }

    fn process_worker_results(&mut self) {
        for item in self.worker.poll_results() {
            match item {
                WorkerResult::Ipc { label, result } => match result {
                    Ok(IpcResponse::Snapshot(snap)) => {
                        self.service_online = true;
                        self.onboard_draft_db = snap.headphone.onboard_eq.bands_db;
                        self.state = snap.headphone;
                        self.hfp_locked_stereo = snap.hfp_locked_stereo;
                        self.apo_bound = snap.apo_bound;
                        self.overdrive = snap.overdrive;
                        self.drive_draft_db = self.overdrive.acoustic_drive_db;
                        self.automation = snap.automation;
                        self.verified_write_opcodes = snap.verified_write_opcodes;
                        if label != "State Sync" {
                            self.log.push(
                                LogSeverity::Ack,
                                label,
                                format!(
                                    "Link={:?} | APO Bound={} | Verified Writes={}",
                                    self.state.link, self.apo_bound, self.verified_write_opcodes
                                ),
                            );
                        }
                    }
                    Ok(IpcResponse::Ack(new_state)) => {
                        self.service_online = true;
                        self.onboard_draft_db = new_state.onboard_eq.bands_db;
                        self.state = new_state;
                        self.log.push(
                            LogSeverity::Ack,
                            label.clone(),
                            "Confirmed by Max5sStudioSvc",
                        );
                        self.toasts.push(
                            LogSeverity::Ack,
                            label,
                            "Applied and confirmed by service",
                        );
                    }
                    Ok(IpcResponse::Error(err)) => {
                        self.service_online = true;
                        let sev = if err.contains("not verified") {
                            LogSeverity::Warn
                        } else {
                            LogSeverity::Error
                        };
                        self.log.push(sev, label.clone(), err.clone());
                        let summary = if err.contains("not verified") {
                            "Write-locked until Android btsnoop_hci.log verification"
                        } else {
                            &err
                        };
                        self.toasts.push(sev, label, summary);
                    }
                    Err(err) => {
                        self.service_online = false;
                        self.log
                            .push(LogSeverity::Error, label.clone(), err.clone());
                        self.toasts.push(LogSeverity::Error, label, err);
                    }
                },
                WorkerResult::CliOutput {
                    label,
                    success,
                    output,
                } => {
                    self.diag_output = output;
                    let sev = if success {
                        LogSeverity::Ack
                    } else {
                        LogSeverity::Warn
                    };
                    let detail = if success {
                        "Completed cleanly"
                    } else {
                        "Completed with non-zero exit code (see Diagnostics output)"
                    };
                    self.log.push(sev, label.clone(), detail);
                    self.toasts.push(sev, label, detail);
                }
            }
        }
    }

    fn handle_shell_action(
        &mut self,
        ctx: &egui::Context,
        frame: &mut eframe::Frame,
        spec: ResponsiveSpec,
        action: ShellAction,
    ) {
        match action {
            ShellAction::Navigate(r) => {
                self.route = r;
                self.settings.settings_open = false;
                self.settings.transport_popover_open = false;
            }
            ShellAction::RefreshSnapshot => {
                self.send_req("Refresh", IpcRequest::GetSnapshot, false);
            }
            ShellAction::OpenRollbackModal => {
                self.rollback_modal_open = true;
            }
            ShellAction::ToggleLogDrawer => {
                self.log_drawer_open = !self.log_drawer_open;
            }
            ShellAction::MinimizeToTray => {
                self.minimized_to_tray = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            ShellAction::ToggleSidebarCollapse => {
                self.settings.manual_sidebar_collapsed = Some(!spec.sidebar_collapsed);
            }
            ShellAction::SetZoom(z) => {
                let clamped = z.clamp(0.85, 1.30);
                self.settings.ui_zoom = clamped;
                ctx.set_zoom_factor(clamped);
            }
            ShellAction::SetMicaAlt(mica) => {
                self.settings.mica_alt = mica;
                let ok = win11_chrome::apply_win11_chrome(frame, mica);
                self.log.push(
                    LogSeverity::Info,
                    "Win11 Chrome",
                    if ok {
                        format!("Backdrop updated (Mica Alt={mica})")
                    } else {
                        "Mica Alt unavailable; using Solid Obsidian fallback".to_string()
                    },
                );
            }
        }
    }

    fn active_mode_accent(&self) -> egui::Color32 {
        match self.overdrive.profile {
            OverdriveProfile::OffStock => ModeAccent::Balanced.color(),
            OverdriveProfile::HiRes990k => ModeAccent::HiResLdac.color(),
            OverdriveProfile::LowLatencyGaming => ModeAccent::GamingOverdrive.color(),
        }
    }
}

impl eframe::App for Max5sApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !self.dwm_applied {
            self.dwm_applied = win11_chrome::apply_win11_chrome(frame, self.settings.mica_alt)
                || dwm_tray::apply_win11_obsidian_chrome();
        }

        self.process_worker_results();

        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if is_minimized && !self.minimized_to_tray {
            self.minimized_to_tray = true;
        } else if !is_minimized && self.minimized_to_tray {
            self.minimized_to_tray = false;
        }

        // Only sample live shared telemetry on user-driven/event frames while visible (`0 Hz` idle).
        if !self.minimized_to_tray {
            if let Some((hb, pl, pr, clips)) = dwm_tray::read_live_apo_telemetry() {
                self.apo_heartbeat = hb;
                self.overdrive.peak_l_dbfs = if pl > 1e-5 { 20.0 * pl.log10() } else { -96.0 };
                self.overdrive.peak_r_dbfs = if pr > 1e-5 { 20.0 * pr.log10() } else { -96.0 };
                self.overdrive.clipper_hits = clips;
                self.push_peak_sample(pl.max(pr));
            }

            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            for file in dropped {
                if let Some(path) = file.path
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    let parsed = parse_autoeq_txt(&text);
                    self.peq_bands = parsed.bands;
                    self.autoeq_paste = text;
                    let msg = format!(
                        "Loaded {} ({} bands, Preamp {:.1} dB)",
                        path.display(),
                        parsed.active_count,
                        parsed.preamp_db
                    );
                    self.log
                        .push(LogSeverity::Ack, "AutoEQ Import", msg.clone());
                    self.toasts.push(LogSeverity::Ack, "AutoEQ Imported", msg);
                }
            }
        }

        let viewport_size = ctx.screen_rect().size();
        let spec =
            ResponsiveSpec::from_viewport(viewport_size, self.settings.manual_sidebar_collapsed);
        if (spec.font_scale - self.last_font_scale).abs() > 0.005 {
            theme::apply_studio_style(ctx, spec.font_scale);
            self.last_font_scale = spec.font_scale;
        }

        let mut pending_actions = Vec::new();
        let accent = self.active_mode_accent();

        if let Some(a) = paint_sidebar(
            ctx,
            spec,
            self.route,
            self.log.warning_count(),
            self.log.len(),
            accent,
        ) {
            pending_actions.push(a);
        }

        pending_actions.extend(paint_top_bar(
            ctx,
            spec,
            self.route,
            &self.state,
            self.overdrive.profile,
            self.verified_write_opcodes,
            self.service_online,
            &mut self.settings,
        ));

        if let Some(a) = paint_footer(
            ctx,
            spec,
            self.verified_write_opcodes,
            self.apo_heartbeat,
            self.service_online,
        ) {
            pending_actions.push(a);
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(StudioTheme::BG_CANVAS))
            .show(ctx, |ui| match self.route {
                AppRoute::Home => {
                    let peak_slice = &self.peak_history[..self.peak_history_len];
                    let data = HomeContext {
                        headphone: &self.state,
                        overdrive: &self.overdrive,
                        hfp_locked_stereo: self.hfp_locked_stereo,
                        apo_bound: self.apo_bound,
                        apo_heartbeat: self.apo_heartbeat,
                        verified_write_opcodes: self.verified_write_opcodes,
                        service_online: self.service_online,
                        peak_history: peak_slice,
                    };
                    if let Some(home_act) = paint_home_cockpit(ui, spec, &data) {
                        match home_act {
                            HomeAction::Navigate(r) => {
                                pending_actions.push(ShellAction::Navigate(r));
                            }
                            HomeAction::SelectOverdrive(prof) => {
                                self.send_req(
                                    "Audio Overdrive",
                                    IpcRequest::SetOverdriveProfile(prof),
                                    true,
                                );
                            }
                        }
                    }
                }
                AppRoute::AudioStudio => self.ui_audio_studio(ui, spec),
                AppRoute::Display => self.ui_display_ddc(ui, spec),
                AppRoute::Diagnostics => self.ui_diagnostics(ui, spec),
            });

        // Overlays: Slide-over Activity Log Drawer, Force Rollback Modal, Non-blocking Toasts
        paint_activity_log_drawer(
            ctx,
            &mut self.log_drawer_open,
            &mut self.log,
            spec.font_scale,
        );
        match paint_rollback_modal(ctx, &mut self.rollback_modal_open, spec.font_scale) {
            RollbackDecision::Confirm => {
                self.send_req("Force Rollback", IpcRequest::RestoreDefaults, true);
            }
            RollbackDecision::Cancel | RollbackDecision::None => {}
        }
        if paint_toast_stack(ctx, &mut self.toasts, spec.font_scale) {
            self.log_drawer_open = true;
        }

        for act in pending_actions {
            self.handle_shell_action(ctx, frame, spec, act);
        }
    }
}

impl Max5sApp {
    fn ui_audio_studio(&mut self, ui: &mut egui::Ui, spec: ResponsiveSpec) {
        let accent = self.active_mode_accent();
        responsive_body(ui, 560.0, spec, |ui, area| {
            let subtab_h = 34.0;
            let top_r =
                egui::Rect::from_min_size(area.min, egui::Vec2::new(area.width(), subtab_h));
            let body_r =
                egui::Rect::from_min_max(egui::Pos2::new(area.min.x, top_r.max.y + 8.0), area.max);

            let _ = layout::clipped_region(ui, top_r, |ui| {
                if let Some(next) = underlined_subtabs(
                    ui,
                    egui::Id::new("audio_subtabs"),
                    self.audio_subtab,
                    &[
                        ("Headphone & Overdrive", AudioSubTab::Control),
                        ("EQ & Studio Rack", AudioSubTab::EqStudio),
                    ],
                    accent,
                    spec.font_scale,
                ) {
                    self.audio_subtab = next;
                }
            });

            match self.audio_subtab {
                AudioSubTab::Control => self.ui_control(ui, body_r, spec),
                AudioSubTab::EqStudio => self.ui_eq_studio(ui, body_r, spec),
            }
        });
    }

    fn ui_display_ddc(&mut self, ui: &mut egui::Ui, spec: ResponsiveSpec) {
        responsive_body(ui, 420.0, spec, |ui, area| {
            let _ = obsidian_panel(ui, area, |ui| {
                ui.horizontal(|ui| {
                    section_header(ui, "Display Control (Session-1 DDC/CI)", spec.font_scale);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        meta_badge(ui, "SESSION-1 WORKER", BadgeTone::Instant, spec.font_scale);
                    });
                });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(
                        "All dxva2.dll VCP I2C operations execute on the dedicated Session-1 worker thread (50 ms pacing, never inside Max5sStudioSvc).",
                    )
                    .font(font_body(spec.font_scale))
                    .color(StudioTheme::TEXT_SECONDARY),
                );
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(
                        "Full debounced Brightness (0x10), Contrast (0x12), HDR Advanced-Color guard, and AOC 24G50Z VCP profile controls wire in Phase F4.",
                    )
                    .font(font_micro(spec.font_scale))
                    .color(StudioTheme::TEXT_MUTED),
                );
            });
        });
    }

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
                .font(font_mono_metric(spec.font_scale)),
            );
            ui.add_space(6.0);
            let resp = ui.add(
                egui::Slider::new(&mut self.drive_draft_db, 0.0..=6.0)
                    .text("Acoustic Overdrive (dB)")
                    .trailing_fill(true),
            );
            if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                next_drive = Some(self.drive_draft_db);
            }
            ui.add_space(8.0);
            ui.colored_label(
                ObsidianPalette::MUTED,
                "Zero Kernel Risk | Atomic state_journal.json Rollback",
            );
        });
        if let Some(p) = next_prof {
            self.send_req("Audio Overdrive", IpcRequest::SetOverdriveProfile(p), true);
        }
        if let Some(d) = next_drive {
            self.send_req(
                "Acoustic Overdrive",
                IpcRequest::SetAcousticDriveDb(d),
                true,
            );
        }

        let mut pending_cmd: Option<(&'static str, HeadphoneCommand)> = None;
        let mut pending_hfp: Option<bool> = None;
        let mut pending_auto: Option<AudioAutomationConfig> = None;

        paint_clipped_card(
            ui,
            firmware_rect,
            "FIRMWARE & RADIO CONTROLS (HP208)",
            |ui| {
                if self.verified_write_opcodes == 0 {
                    ui.horizontal_wrapped(|ui| {
                        meta_badge(ui, "WRITE-LOCKED", BadgeTone::WriteLocked, spec.font_scale);
                        ui.label(
                            egui::RichText::new(
                                "Decode Android btsnoop_hci.log into hp208_opcodes.json to unlock HP208 firmware writes.",
                            )
                            .font(font_micro(spec.font_scale))
                            .color(StudioTheme::TEXT_SECONDARY),
                        );
                    });
                    ui.add_space(4.0);
                }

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
                            pending_cmd = Some(("Set LDAC", HeadphoneCommand::SetLdac(ldac)));
                        }
                        let mut mp = self.state.multipoint_enabled;
                        if ui.checkbox(&mut mp, "Dual-Device Multipoint").changed() {
                            pending_cmd =
                                Some(("Set Multipoint", HeadphoneCommand::SetMultipoint(mp)));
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
                                pending_cmd = Some(("Set ANC", HeadphoneCommand::SetAnc(mode)));
                            }
                        }
                    });

                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let mut gm = self.state.game_mode_enabled;
                        if ui.checkbox(&mut gm, "Game Mode (0.08 s)").changed() {
                            pending_cmd =
                                Some(("Set Game Mode", HeadphoneCommand::SetGameMode(gm)));
                        }
                        let mut sa = self.state.spatial_audio_enabled;
                        if ui.checkbox(&mut sa, "Spatial Audio").changed() {
                            pending_cmd =
                                Some(("Set Spatial Audio", HeadphoneCommand::SetSpatialAudio(sa)));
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
                                pending_cmd = Some((
                                    "Set Voice Prompt",
                                    HeadphoneCommand::SetVoicePrompt(vp),
                                ));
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
                            pending_cmd = Some((
                                "Button Remap",
                                HeadphoneCommand::SetButtonRemap {
                                    left_action: self.button_left_action,
                                    right_action: self.button_right_action,
                                },
                            ));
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

        if let Some((lbl, cmd)) = pending_cmd {
            self.dispatch_cmd(lbl, cmd);
        }
        if let Some(lock) = pending_hfp {
            self.send_req("HFP Stereo Lock", IpcRequest::SetHfpStereoLock(lock), false);
        }
        if let Some(cfg) = pending_auto {
            self.send_req("Automation", IpcRequest::SetAutomationConfig(cfg), true);
        }
    }

    fn ui_eq_studio(&mut self, ui: &mut egui::Ui, area: egui::Rect, spec: ResponsiveSpec) {
        let rows = split_rows(area, &[0.29, 0.71], spec.gap);
        if rows.len() < 2 {
            return;
        }

        let mut eq_cmd: Option<(&'static str, HeadphoneCommand)> = None;
        paint_clipped_card(ui, rows[0], "ONBOARD 8-BAND EQ (HEADPHONE DSP)", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Flatten to 0 dB (+6 dB Headroom)").clicked() {
                    self.onboard_draft_db = [0; 8];
                    eq_cmd = Some(("Flatten Onboard EQ", HeadphoneCommand::SetOnboardEq([0; 8])));
                }
                if ui.button("Apply Custom 8-Band").clicked() {
                    eq_cmd = Some((
                        "Apply Onboard EQ",
                        HeadphoneCommand::SetOnboardEq(self.onboard_draft_db),
                    ));
                }
            });
            ui.horizontal_wrapped(|ui| {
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
        if let Some((lbl, cmd)) = eq_cmd {
            self.dispatch_cmd(lbl, cmd);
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
                        .font(font_mono_metric(spec.font_scale)),
                    );
                    ui.separator();
                    ui.selectable_value(&mut self.compare_slot, CompareSlot::ProfileA, "Profile A");
                    ui.selectable_value(&mut self.compare_slot, CompareSlot::ProfileB, "Profile B");
                    ui.selectable_value(&mut self.compare_slot, CompareSlot::Bypass, "Bypass");
                    if ui.button("Run Loopback Sweep").clicked() {
                        run_cal = true;
                    }
                });

                let bode_h = (ui.available_height() * 0.44).clamp(115.0, 260.0);
                let bode_rect = egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::Vec2::new(ui.available_width().max(120.0), bode_h),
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

                let input_w = (ui.available_width() - 165.0).max(80.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [input_w, 26.0],
                        egui::TextEdit::singleline(&mut self.autoeq_paste).hint_text(
                            "Drop AutoEQ .txt file anywhere or paste preset lines here...",
                        ),
                    );
                    if ui.button("Import AutoEQ .txt").clicked() {
                        let parsed = parse_autoeq_txt(&self.autoeq_paste);
                        self.peq_bands = parsed.bands;
                        let msg = format!(
                            "Imported {} AutoEQ bands (Preamp {:.1} dB)",
                            parsed.active_count, parsed.preamp_db
                        );
                        self.log
                            .push(LogSeverity::Ack, "AutoEQ Import", msg.clone());
                        self.toasts.push(LogSeverity::Ack, "AutoEQ Imported", msg);
                    }
                });
            },
        );

        if run_cal {
            self.worker
                .run_svc_cli("Digital Loopback Calibration", &["audio-calibrate"]);
        }
    }

    fn ui_diagnostics(&mut self, ui: &mut egui::Ui, spec: ResponsiveSpec) {
        responsive_body(ui, 480.0, spec, |ui, area| {
            let cols = if spec.two_col {
                split_columns(area, &[0.50, 0.50], spec.gap)
            } else {
                split_rows(area, &[0.50, 0.50], spec.gap)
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
                    .font(font_mono_metric(spec.font_scale)),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Run AX210 Check").clicked() {
                        action = Some("ax210");
                    }
                    if ui.button("Run BT Scan").clicked() {
                        action = Some("btscan");
                    }
                    if ui.button("Drift Health Check").clicked() {
                        action = Some("health");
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
                    if ui.button("Force Rollback...").clicked() {
                        action = Some("restore");
                    }
                });
                ui.add_space(8.0);
                ui.colored_label(
                    ObsidianPalette::MUTED,
                    "Force Rollback opens a confirmation modal before reversing FxProperties, HFP Stereo-Lock, AVRCP, AX210 USB sleep, and MMCSS atomically.",
                );
            });

            match action {
                Some("ax210") => self.worker.run_svc_cli("AX210 Check", &["ax210-check"]),
                Some("btscan") => self.worker.run_svc_cli("Bluetooth Scan", &["bt-scan"]),
                Some("health") => self
                    .worker
                    .run_svc_cli("Drift Health Check", &["health-check"]),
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
                    self.log.push(
                        LogSeverity::Info,
                        "WPR LDAC",
                        format!("Launched {}", script.display()),
                    );
                }
                Some("restore") => self.rollback_modal_open = true,
                _ => {}
            }
        });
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
            let mut app = Max5sApp::new(start_minimized, Some(cc.egui_ctx.clone()));
            app.dwm_applied = chrome_ok;
            Ok(Box::new(app))
        }),
    )
}
