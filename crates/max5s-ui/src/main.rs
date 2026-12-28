mod audio_studio;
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

use audio_studio::{AudioStudioAction, AudioStudioContext, AudioStudioState, paint_audio_studio};
use eframe::egui;
use home::{HomeAction, HomeContext, paint_home_cockpit};
use layout::{
    ObsidianPalette, ResponsiveSpec, paint_clipped_card, responsive_body, split_columns, split_rows,
};
use max5s_dsp::autoeq::parse_autoeq_txt;
use max5s_ipc::{
    AudioAutomationConfig, IpcRequest, IpcResponse, OverdriveProfile, OverdriveTelemetry,
};
use max5s_proto::state::HeadphoneState;
use overlays::{
    ActivityLog, LogSeverity, RollbackDecision, ToastStack, paint_activity_log_drawer,
    paint_rollback_modal, paint_toast_stack,
};
use shell::{AppRoute, ShellAction, ShellSettings, paint_footer, paint_sidebar, paint_top_bar};
use std::process::Command;
use theme::{ModeAccent, StudioTheme, font_eyebrow, font_mono_metric};
use tuf_v6::{obsidian_panel, section_header};
use worker::{UiWorker, WorkerResult};

struct Max5sApp {
    route: AppRoute,
    audio_studio: AudioStudioState,
    state: HeadphoneState,
    hfp_locked_stereo: bool,
    apo_bound: bool,
    verified_write_opcodes: usize,
    service_online: bool,
    apo_heartbeat: u64,
    overdrive: OverdriveTelemetry,
    automation: AudioAutomationConfig,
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
            audio_studio: AudioStudioState::default(),
            state: HeadphoneState::default(),
            hfp_locked_stereo: false,
            apo_bound: false,
            verified_write_opcodes: 0,
            service_online: false,
            apo_heartbeat: 0,
            overdrive: OverdriveTelemetry::default(),
            automation: AudioAutomationConfig::default(),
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

    fn process_worker_results(&mut self) {
        for item in self.worker.poll_results() {
            match item {
                WorkerResult::Ipc { label, result } => match result {
                    Ok(IpcResponse::Snapshot(snap)) => {
                        self.service_online = true;
                        self.audio_studio.onboard_draft_db = snap.headphone.onboard_eq.bands_db;
                        self.audio_studio.drive_draft_db = snap.overdrive.acoustic_drive_db;
                        self.audio_studio.sync_from_host_eq(&snap.host_eq);
                        self.state = snap.headphone;
                        self.hfp_locked_stereo = snap.hfp_locked_stereo;
                        self.apo_bound = snap.apo_bound;
                        self.overdrive = snap.overdrive;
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
                        self.audio_studio.onboard_draft_db = new_state.onboard_eq.bands_db;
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
                    if label.contains("Calibration") {
                        self.audio_studio.parse_calibration_output(&output);
                    }
                    self.diag_output = output;
                    let sev = if success {
                        LogSeverity::Ack
                    } else {
                        LogSeverity::Warn
                    };
                    let detail = if success {
                        "Completed cleanly"
                    } else {
                        "Completed with non-zero exit code (see output)"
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

    fn launch_wpr_ldac(&mut self) {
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

        let mut hovering_file = false;
        if !self.minimized_to_tray {
            if let Some((hb, pl, pr, clips)) = dwm_tray::read_live_apo_telemetry() {
                self.apo_heartbeat = hb;
                self.overdrive.peak_l_dbfs = if pl > 1e-5 { 20.0 * pl.log10() } else { -96.0 };
                self.overdrive.peak_r_dbfs = if pr > 1e-5 { 20.0 * pr.log10() } else { -96.0 };
                self.overdrive.clipper_hits = clips;
                self.push_peak_sample(pl.max(pr));
            }

            hovering_file = ctx.input(|i| !i.raw.hovered_files.is_empty());
            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            for file in dropped {
                if let Some(path) = file.path
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    let parsed = parse_autoeq_txt(&text);
                    *self.audio_studio.active_bands_mut() = parsed.bands;
                    self.audio_studio.active_preset_name = "Custom AutoEQ".to_string();
                    self.audio_studio.autoeq_paste = text;
                    let msg = format!(
                        "Loaded {} ({} bands, Preamp {:.1} dB)",
                        path.display(),
                        parsed.active_count,
                        parsed.preamp_db
                    );
                    self.send_req(
                        "Apply AutoEQ",
                        IpcRequest::ApplyHostEq(Box::new(self.audio_studio.to_host_eq_config())),
                        true,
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

        let mut audio_actions = Vec::new();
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
                AppRoute::AudioStudio => {
                    let data = AudioStudioContext {
                        headphone: &self.state,
                        overdrive: &self.overdrive,
                        automation: &self.automation,
                        hfp_locked_stereo: self.hfp_locked_stereo,
                        apo_bound: self.apo_bound,
                        apo_heartbeat: self.apo_heartbeat,
                        verified_write_opcodes: self.verified_write_opcodes,
                        in_match_mode: false,
                        diag_output: &self.diag_output,
                    };
                    audio_actions = paint_audio_studio(ui, spec, &mut self.audio_studio, &data);
                }
                AppRoute::Display => self.ui_display_ddc(ui, spec),
                AppRoute::Diagnostics => self.ui_diagnostics(ui, spec),
            });

        for act in audio_actions {
            match act {
                AudioStudioAction::ApplyHostEq(cfg) => {
                    self.send_req("Host EQ", IpcRequest::ApplyHostEq(cfg), true);
                }
                AudioStudioAction::SelectOverdrive(prof) => {
                    self.send_req(
                        "Audio Overdrive",
                        IpcRequest::SetOverdriveProfile(prof),
                        true,
                    );
                }
                AudioStudioAction::SetAcousticDrive(db) => {
                    self.send_req(
                        "Acoustic Overdrive",
                        IpcRequest::SetAcousticDriveDb(db),
                        true,
                    );
                }
                AudioStudioAction::SendBtCommand(lbl, cmd) => {
                    self.send_req(lbl, IpcRequest::SendCommand(cmd), true);
                }
                AudioStudioAction::SetHfpStereoLock(en) => {
                    self.send_req("HFP Stereo Lock", IpcRequest::SetHfpStereoLock(en), false);
                }
                AudioStudioAction::SetAutomation(cfg) => {
                    self.send_req("Automation", IpcRequest::SetAutomationConfig(cfg), true);
                }
                AudioStudioAction::RestoreAudioScoped => {
                    self.send_req(
                        "Restore Audio",
                        IpcRequest::ApplyHostEq(Box::new(self.audio_studio.to_host_eq_config())),
                        true,
                    );
                    self.send_req(
                        "Reset Overdrive",
                        IpcRequest::SetOverdriveProfile(OverdriveProfile::OffStock),
                        true,
                    );
                }
                AudioStudioAction::RunSvcCli(lbl, args) => {
                    self.worker.run_svc_cli(lbl, &args);
                }
                AudioStudioAction::LaunchWprLdac => self.launch_wpr_ldac(),
                AudioStudioAction::ImportAutoEqText(detail) => {
                    self.log
                        .push(LogSeverity::Ack, "AutoEQ Import", detail.clone());
                    self.toasts
                        .push(LogSeverity::Ack, "AutoEQ Imported", detail);
                }
            }
        }

        // Glowing Amber AutoEQ .txt Drag-and-Drop Overlay
        if hovering_file {
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new("autoeq_drop_overlay"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    let painter = ui.painter_at(screen);
                    painter.rect_filled(
                        screen,
                        egui::CornerRadius::ZERO,
                        StudioTheme::with_alpha(StudioTheme::BG_CANVAS, 210),
                    );
                    let box_r = screen.shrink(36.0);
                    painter.rect(
                        box_r,
                        egui::CornerRadius::same(12),
                        StudioTheme::selected_fill(StudioTheme::AMBER),
                        egui::Stroke::new(2.0_f32, StudioTheme::AMBER_BRIGHT),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        box_r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Drop AutoEQ / Equalizer APO .txt File to Apply Live 16-Band PEQ",
                        font_eyebrow(spec.font_scale * 1.1),
                        StudioTheme::AMBER_BRIGHT,
                    );
                });
        }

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
    fn ui_display_ddc(&mut self, ui: &mut egui::Ui, spec: ResponsiveSpec) {
        responsive_body(ui, 420.0, spec, |ui, area| {
            let _ = obsidian_panel(ui, area, |ui| {
                section_header(ui, "Display Control (Session-1 DDC/CI)", spec.font_scale);
                ui.add_space(8.0);
                ui.label(
                    "All dxva2.dll VCP I2C operations run on the dedicated Session-1 worker thread (50 ms pacing, never inside Max5sStudioSvc).",
                );
                ui.add_space(8.0);
                ui.colored_label(
                    StudioTheme::TEXT_MUTED,
                    "Full debounced Brightness/Contrast, HDR guard, and AOC 24G50Z VCP profile controls wire in Phase F4.",
                );
            });
        });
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
            paint_clipped_card(ui, cols[0], "STACK HEALTH & COMPLIANCE", |ui| {
                ui.label("Audio loopback calibration and AX210 RF checks live in Audio Studio -> Calibration & Diagnostics.");
                ui.label(
                    egui::RichText::new(format!(
                        "HFP Stereo-Lock: {} | APO Bound: {} | Heartbeat: {}",
                        self.hfp_locked_stereo, self.apo_bound, self.apo_heartbeat
                    ))
                    .font(font_mono_metric(spec.font_scale)),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Drift Health Check").clicked() {
                        action = Some("health");
                    }
                    if ui.button("Heal Stack").clicked() {
                        action = Some("heal");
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

            paint_clipped_card(ui, cols[1], "EMERGENCY RECOVERY", |ui| {
                if ui.button("Force Rollback...").clicked() {
                    action = Some("restore");
                }
                ui.add_space(8.0);
                ui.colored_label(
                    ObsidianPalette::MUTED,
                    "Force Rollback opens a confirmation modal before reversing FxProperties, HFP Stereo-Lock, AVRCP, AX210 USB sleep, and MMCSS atomically.",
                );
            });

            match action {
                Some("health") => self
                    .worker
                    .run_svc_cli("Drift Health Check", &["health-check"]),
                Some("heal") => self.worker.run_svc_cli("Heal Stack", &["heal"]),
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
