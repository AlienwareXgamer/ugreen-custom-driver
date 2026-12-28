#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_studio;
mod ddc_monitor;
mod diagnostics_view;
mod display_view;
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
use ddc_monitor::{DdcCommand, DdcEvent, DdcMonitorWorker, VcpCodeRegistry};
use diagnostics_view::{
    DiagnosticsAction, DiagnosticsContext, DiagnosticsState, paint_diagnostics_view,
    parse_drift_health_output,
};
use display_view::{DisplayAction, DisplayState, paint_display_view};
use eframe::egui;
use home::{HomeAction, HomeContext, HomeTextCache, paint_home_cockpit};
use layout::ResponsiveSpec;
use max5s_dsp::autoeq::parse_autoeq_txt;
use max5s_ipc::profile_io::PortableProfile;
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
use theme::{ModeAccent, StudioTheme, font_eyebrow};
use worker::{UiWorker, WorkerResult};

struct Max5sApp {
    route: AppRoute,
    audio_studio: AudioStudioState,
    display_state: DisplayState,
    diagnostics_state: DiagnosticsState,
    state: HeadphoneState,
    hfp_locked_stereo: bool,
    apo_bound: bool,
    verified_write_opcodes: usize,
    service_online: bool,
    apo_heartbeat: u64,
    telemetry_rev: u64,
    home_cache: HomeTextCache,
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
    ddc_worker: DdcMonitorWorker,
    _tray_guard: dwm_tray::TrayIconGuard,
}

impl Max5sApp {
    fn new(start_minimized: bool, ctx: Option<egui::Context>) -> Self {
        let worker = UiWorker::spawn(ctx.clone());
        worker.send_ipc("Startup Sync", IpcRequest::GetSnapshot, false);
        worker.run_compliance_check();
        worker.query_auto_start();

        let vcp_registry = VcpCodeRegistry::load_default();
        let display_state = DisplayState {
            vcp_registry: vcp_registry.clone(),
            ..Default::default()
        };
        let ddc_worker = DdcMonitorWorker::spawn(ctx, vcp_registry);
        ddc_worker.send(DdcCommand::Probe);

        let mut log = ActivityLog::default();
        log.push(
            LogSeverity::Info,
            "Console",
            "Initialized TUF Obsidian Minimal · Studio Edition (0 Hz idle, glow iGPU)",
        );

        Self {
            route: AppRoute::Home,
            audio_studio: AudioStudioState::default(),
            display_state,
            diagnostics_state: DiagnosticsState::default(),
            state: HeadphoneState::default(),
            hfp_locked_stereo: false,
            apo_bound: false,
            verified_write_opcodes: 0,
            service_online: false,
            apo_heartbeat: 0,
            telemetry_rev: 1,
            home_cache: HomeTextCache::default(),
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
            ddc_worker,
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
                        self.telemetry_rev = self.telemetry_rev.wrapping_add(1);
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
                        self.telemetry_rev = self.telemetry_rev.wrapping_add(1);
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
                    if label == "Drift Health Check" || label == "Heal Stack" {
                        self.diagnostics_state.drift = parse_drift_health_output(&output);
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
                WorkerResult::Compliance(comp) => {
                    self.diagnostics_state.compliance = comp;
                    self.log.push(
                        LogSeverity::Ack,
                        "Attestation",
                        "Refreshed Win11 Secure Boot / HVCI / Vanguard status",
                    );
                }
                WorkerResult::AutoStartState { enabled, status } => {
                    self.settings.auto_start = enabled;
                    if let Some(msg) = status {
                        self.log.push(LogSeverity::Ack, "Auto-Start", msg.clone());
                        self.toasts.push(LogSeverity::Ack, "Auto-Start", msg);
                    }
                }
            }
        }

        for ddc_ev in self.ddc_worker.poll_events() {
            match ddc_ev {
                DdcEvent::Snapshot(snap) => {
                    let msg = snap.short_home_summary();
                    self.display_state.sync_from_snapshot(snap);
                    self.log.push(LogSeverity::Ack, "DDC/CI Probe", msg);
                }
                DdcEvent::WriteComplete { label, result } => match result {
                    Ok(()) => {
                        let msg = format!("{label}: Applied via Session-1 I2C");
                        self.display_state.last_status = msg.clone();
                        self.log.push(LogSeverity::Ack, label, msg);
                    }
                    Err(err) => {
                        self.display_state.last_status = err.clone();
                        self.log.push(LogSeverity::Warn, label.clone(), err.clone());
                        self.toasts.push(LogSeverity::Warn, label, err);
                    }
                },
            }
        }
    }

    fn apply_portable_profile(&mut self, prof: &PortableProfile) {
        self.send_req(
            "Import Overdrive",
            IpcRequest::SetOverdriveProfile(prof.overdrive),
            false,
        );
        self.send_req(
            "Import Drive",
            IpcRequest::SetAcousticDriveDb(prof.acoustic_drive_db),
            true,
        );
        self.display_state.brightness_draft = prof.monitor_brightness as f32;
        self.display_state.contrast_draft = prof.monitor_contrast as f32;
        self.ddc_worker
            .send(DdcCommand::SetBrightnessImmediate(prof.monitor_brightness));
        self.ddc_worker
            .send(DdcCommand::SetContrastImmediate(prof.monitor_contrast));
        let msg = format!(
            "Applied '{}' ({:?}, {:+.1} dB, Display {}%/{}%)",
            prof.name,
            prof.overdrive,
            prof.acoustic_drive_db,
            prof.monitor_brightness,
            prof.monitor_contrast
        );
        self.log
            .push(LogSeverity::Ack, "Profile Import", msg.clone());
        self.toasts.push(LogSeverity::Ack, "Profile Applied", msg);
    }

    fn dispatch_display_actions(&mut self, actions: Vec<DisplayAction>) {
        for act in actions {
            match act {
                DisplayAction::ProbeMonitors => self.ddc_worker.send(DdcCommand::Probe),
                DisplayAction::SetBrightnessDebounced(v) => {
                    self.ddc_worker.send(DdcCommand::SetBrightnessDebounced(v));
                }
                DisplayAction::SetContrastDebounced(v) => {
                    self.ddc_worker.send(DdcCommand::SetContrastDebounced(v));
                }
                DisplayAction::SetColorPreset(v) => {
                    self.ddc_worker.send(DdcCommand::SetColorPreset(v));
                }
                DisplayAction::SetDisplayMode(v) => {
                    self.ddc_worker.send(DdcCommand::SetDisplayMode(v));
                }
                DisplayAction::ApplyMatchProfile(prof) => {
                    self.ddc_worker.send(DdcCommand::ApplyProfile(prof));
                }
            }
        }
    }

    fn dispatch_diagnostics_actions(&mut self, actions: Vec<DiagnosticsAction>) {
        for act in actions {
            match act {
                DiagnosticsAction::RunHealthCheck => {
                    let j = dwm_tray::resolve_journal_path()
                        .to_string_lossy()
                        .into_owned();
                    self.worker.run_svc_cli_owned(
                        "Drift Health Check",
                        vec!["--journal".into(), j, "health-check".into()],
                    );
                }
                DiagnosticsAction::HealStack => {
                    let j = dwm_tray::resolve_journal_path()
                        .to_string_lossy()
                        .into_owned();
                    self.worker.run_svc_cli_owned(
                        "Heal Stack",
                        vec!["--journal".into(), j, "heal".into()],
                    );
                }
                DiagnosticsAction::ExportSanitizedDiagnostics => {
                    let out_path = dwm_tray::resolve_diagnostics_export_path();
                    if let Some(parent) = out_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let j = dwm_tray::resolve_journal_path()
                        .to_string_lossy()
                        .into_owned();
                    let out_str = out_path.to_string_lossy().into_owned();
                    self.diagnostics_state.last_export_path = out_str.clone();
                    self.worker.run_svc_cli_owned(
                        "Export Diagnostics",
                        vec![
                            "--journal".into(),
                            j,
                            "export-diagnostics".into(),
                            "--out".into(),
                            out_str,
                        ],
                    );
                }
                DiagnosticsAction::ExportPortableProfile(prof) => {
                    let dir = dwm_tray::resolve_profiles_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let safe_stem: String = prof
                        .name
                        .chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                                c
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    let file_path = dir.join(format!("{safe_stem}.tufprofile.json"));
                    match serde_json::to_string_pretty(&prof)
                        .map_err(|e| e.to_string())
                        .and_then(|json| {
                            std::fs::write(&file_path, json).map_err(|e| e.to_string())
                        }) {
                        Ok(()) => {
                            let msg = format!("Exported {}", file_path.display());
                            self.diagnostics_state.profile_feedback = msg.clone();
                            self.log
                                .push(LogSeverity::Ack, "Profile Export", msg.clone());
                            self.toasts.push(LogSeverity::Ack, "Profile Exported", msg);
                        }
                        Err(e) => {
                            self.diagnostics_state.profile_feedback = format!("Export failed: {e}");
                            self.log.push(LogSeverity::Error, "Profile Export", e);
                        }
                    }
                }
                DiagnosticsAction::ImportPortableProfile(prof) => {
                    self.apply_portable_profile(&prof);
                }
                DiagnosticsAction::RunComplianceCheck => self.worker.run_compliance_check(),
                DiagnosticsAction::SetHfpStereoLock(en) => {
                    self.send_req("HFP Stereo Lock", IpcRequest::SetHfpStereoLock(en), false);
                }
                DiagnosticsAction::RunAx210Check => {
                    self.worker
                        .run_svc_cli("AX210 Radio Check", &["ax210-check"]);
                }
                DiagnosticsAction::RunApoStatus => {
                    self.worker.run_svc_cli("APO Status", &["apo-status"]);
                }
                DiagnosticsAction::RunAdminCli { label, args } => {
                    let j = dwm_tray::resolve_journal_path()
                        .to_string_lossy()
                        .into_owned();
                    let mut full_args = vec!["--journal".to_string(), j];
                    full_args.extend(args.iter().map(|s| (*s).to_string()));
                    self.worker.run_svc_cli_owned(label, full_args);
                }
                DiagnosticsAction::OpenRollbackModal => self.rollback_modal_open = true,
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
            ShellAction::SetAutoStart(enable) => {
                self.settings.auto_start = enable;
                self.worker.set_auto_start(enable);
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
                let next_peak_l = if pl > 1e-5 { 20.0 * pl.log10() } else { -96.0 };
                let next_peak_r = if pr > 1e-5 { 20.0 * pr.log10() } else { -96.0 };
                if self.apo_heartbeat != hb
                    || (self.overdrive.peak_l_dbfs - next_peak_l).abs() > 0.05
                    || (self.overdrive.peak_r_dbfs - next_peak_r).abs() > 0.05
                    || self.overdrive.clipper_hits != clips
                {
                    self.apo_heartbeat = hb;
                    self.overdrive.peak_l_dbfs = next_peak_l;
                    self.overdrive.peak_r_dbfs = next_peak_r;
                    self.overdrive.clipper_hits = clips;
                    self.push_peak_sample(pl.max(pr));
                    self.telemetry_rev = self.telemetry_rev.wrapping_add(1);
                }
            }

            hovering_file = ctx.input(|i| !i.raw.hovered_files.is_empty());
            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            for file in dropped {
                if let Some(path) = file.path
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    if path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".tufprofile.json"))
                    {
                        match PortableProfile::from_json_sanitized(&text) {
                            Ok(prof) => {
                                self.diagnostics_state.profile_name = prof.name.clone();
                                self.diagnostics_state.profile_json_buf = text;
                                self.apply_portable_profile(&prof);
                            }
                            Err(err) => {
                                self.log
                                    .push(LogSeverity::Warn, "Profile Import", err.clone());
                                self.toasts
                                    .push(LogSeverity::Warn, "Invalid Profile JSON", err);
                            }
                        }
                    } else {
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
                            IpcRequest::ApplyHostEq(Box::new(
                                self.audio_studio.to_host_eq_config(),
                            )),
                            true,
                        );
                        self.log
                            .push(LogSeverity::Ack, "AutoEQ Import", msg.clone());
                        self.toasts.push(LogSeverity::Ack, "AutoEQ Imported", msg);
                    }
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
            &mut self.settings,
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
            &mut self.settings,
        ) {
            pending_actions.push(a);
        }

        let mut audio_actions = Vec::new();
        let mut display_actions = Vec::new();
        let mut diagnostics_actions = Vec::new();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(StudioTheme::BG_CANVAS))
            .show(ctx, |ui| match self.route {
                AppRoute::Home => {
                    let peak_slice = &self.peak_history[..self.peak_history_len];
                    let display_summary = self.display_state.snapshot.short_home_summary();
                    let display_online = self.display_state.snapshot.any_ddc_ready();
                    let display_hdr_locked = self.display_state.snapshot.hdr_active;
                    let data = HomeContext {
                        telemetry_rev: self.telemetry_rev,
                        headphone: &self.state,
                        overdrive: &self.overdrive,
                        hfp_locked_stereo: self.hfp_locked_stereo,
                        apo_bound: self.apo_bound,
                        apo_heartbeat: self.apo_heartbeat,
                        verified_write_opcodes: self.verified_write_opcodes,
                        service_online: self.service_online,
                        peak_history: peak_slice,
                        display_summary: &display_summary,
                        display_online,
                        display_hdr_locked,
                    };
                    if let Some(home_act) =
                        paint_home_cockpit(ui, spec, &data, &mut self.home_cache)
                    {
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
                        telemetry_rev: self.telemetry_rev,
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
                AppRoute::Display => {
                    display_actions = paint_display_view(ui, spec, &mut self.display_state);
                }
                AppRoute::Diagnostics => {
                    let monitor_brightness = self
                        .display_state
                        .brightness_draft
                        .round()
                        .clamp(0.0, 100.0) as u32;
                    let monitor_contrast =
                        self.display_state.contrast_draft.round().clamp(0.0, 100.0) as u32;
                    let data = DiagnosticsContext {
                        hfp_locked_stereo: self.hfp_locked_stereo,
                        apo_bound: self.apo_bound,
                        apo_heartbeat: self.apo_heartbeat,
                        verified_write_opcodes: self.verified_write_opcodes,
                        service_online: self.service_online,
                        overdrive: &self.overdrive,
                        diag_output: &self.diag_output,
                        monitor_brightness,
                        monitor_contrast,
                    };
                    diagnostics_actions =
                        paint_diagnostics_view(ui, spec, &mut self.diagnostics_state, &data);
                }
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
        self.dispatch_display_actions(display_actions);
        self.dispatch_diagnostics_actions(diagnostics_actions);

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
                        "Drop AutoEQ / Equalizer APO .txt or .tufprofile.json to Apply Live",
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

#[cfg(test)]
mod phase_f5_audit_tests {
    use super::*;
    use crate::audio_studio::{AudioSubTab, EqViewMode, preset_harman_2018};
    use crate::diagnostics_view::DiagnosticsSubTab;
    use eframe::egui::{Pos2, Rect, Vec2, ViewportId};
    use max5s_proto::state::{AncMode, TransportLink};
    use std::time::Duration;

    #[test]
    fn all_routes_and_shell_render_cleanly_across_viewports_and_zoom_levels() {
        let hp = HeadphoneState {
            link: TransportLink::Bluetooth,
            battery_percent: Some(92),
            ldac_enabled: true,
            anc_mode: AncMode::Manual(5),
            ..Default::default()
        };
        let od = OverdriveTelemetry {
            profile: OverdriveProfile::HiRes990k,
            acoustic_drive_db: 2.0,
            peak_l_dbfs: -8.0,
            peak_r_dbfs: -9.5,
            headroom_6db_unlocked: true,
            ..Default::default()
        };
        let auto = AudioAutomationConfig::default();
        let history = [0.1_f32, 0.25, 0.4, 0.55, 0.35, 0.48];
        let mut settings = ShellSettings::default();
        let mut log = ActivityLog::default();
        log.push(LogSeverity::Ack, "Startup", "Snapshot synced");
        log.push(LogSeverity::Warn, "HP208", "Write lock active");
        let mut toasts = ToastStack::default();
        toasts.push(LogSeverity::Ack, "Phase F5", "Audit running");

        let mut home_cache = HomeTextCache::default();
        let mut audio_state = AudioStudioState::default();
        audio_state.apply_builtin_preset("Harman 2018", preset_harman_2018());
        let mut disp_state = DisplayState::default();
        let mut diag_state = DiagnosticsState::default();

        for &zoom in &[0.85_f32, 1.00, 1.30] {
            let ctx = egui::Context::default();
            ctx.set_zoom_factor(zoom);
            for (phys_w, phys_h) in [
                (760.0_f32, 760.0),
                (960.0, 540.0),
                (1040.0, 680.0),
                (1536.0, 864.0),
                (1920.0, 1080.0),
                (2560.0, 1440.0),
            ] {
                let logical = Vec2::new(phys_w / zoom, phys_h / zoom);
                let spec = ResponsiveSpec::from_viewport(logical, None);
                let mut frame_idx = 0usize;

                for route in [
                    AppRoute::Home,
                    AppRoute::AudioStudio,
                    AppRoute::Display,
                    AppRoute::Diagnostics,
                ] {
                    match route {
                        AppRoute::AudioStudio => {
                            for (subtab, eq_mode) in [
                                (AudioSubTab::EqStudioRack, EqViewMode::Parametric16),
                                (AudioSubTab::EqStudioRack, EqViewMode::Graphic10),
                                (AudioSubTab::HeadphoneOverdrive, EqViewMode::Parametric16),
                                (AudioSubTab::CalibrationDiag, EqViewMode::Parametric16),
                            ] {
                                audio_state.subtab = subtab;
                                audio_state.eq_mode = eq_mode;
                                run_full_shell_frame(
                                    &ctx,
                                    logical,
                                    spec,
                                    route,
                                    frame_idx as f64,
                                    &hp,
                                    &od,
                                    &auto,
                                    &history,
                                    &mut settings,
                                    &mut log,
                                    &mut toasts,
                                    &mut home_cache,
                                    &mut audio_state,
                                    &mut disp_state,
                                    &mut diag_state,
                                );
                                frame_idx += 1;
                            }
                        }
                        AppRoute::Diagnostics => {
                            for sub in [
                                DiagnosticsSubTab::HealthAndUpdates,
                                DiagnosticsSubTab::VanguardSecurity,
                                DiagnosticsSubTab::SystemHygiene,
                            ] {
                                diag_state.subtab = sub;
                                run_full_shell_frame(
                                    &ctx,
                                    logical,
                                    spec,
                                    route,
                                    frame_idx as f64,
                                    &hp,
                                    &od,
                                    &auto,
                                    &history,
                                    &mut settings,
                                    &mut log,
                                    &mut toasts,
                                    &mut home_cache,
                                    &mut audio_state,
                                    &mut disp_state,
                                    &mut diag_state,
                                );
                                frame_idx += 1;
                            }
                        }
                        _ => {
                            run_full_shell_frame(
                                &ctx,
                                logical,
                                spec,
                                route,
                                frame_idx as f64,
                                &hp,
                                &od,
                                &auto,
                                &history,
                                &mut settings,
                                &mut log,
                                &mut toasts,
                                &mut home_cache,
                                &mut audio_state,
                                &mut disp_state,
                                &mut diag_state,
                            );
                            frame_idx += 1;
                        }
                    }
                }
            }
        }
        assert!(!home_cache.peak_l.as_str().is_empty());
        assert!(!audio_state.text_cache.apo_badge.as_str().is_empty());
        assert!(!settings.footer_hb_cache.as_str().is_empty());
    }

    #[test]
    fn steady_state_idle_settles_to_zero_hz_without_timer_repaints() {
        let hp = HeadphoneState::default();
        let od = OverdriveTelemetry::default();
        let auto = AudioAutomationConfig::default();
        let history = [0.0_f32; 8];
        let mut settings = ShellSettings::default();
        let mut log = ActivityLog::default();
        let mut toasts = ToastStack::default();
        let mut home_cache = HomeTextCache::default();
        let mut audio_state = AudioStudioState::default();
        let mut disp_state = DisplayState::default();
        let mut diag_state = DiagnosticsState::default();

        let logical = Vec2::new(1040.0, 680.0);
        let spec = ResponsiveSpec::from_viewport(logical, None);

        for route in [
            AppRoute::Home,
            AppRoute::AudioStudio,
            AppRoute::Display,
            AppRoute::Diagnostics,
        ] {
            let ctx = egui::Context::default();
            // Frame 0 initializes animation values; Frame 1 at +2.0s verifies settled 0 Hz idle
            let _ = run_full_shell_frame(
                &ctx,
                logical,
                spec,
                route,
                0.0,
                &hp,
                &od,
                &auto,
                &history,
                &mut settings,
                &mut log,
                &mut toasts,
                &mut home_cache,
                &mut audio_state,
                &mut disp_state,
                &mut diag_state,
            );
            let out = run_full_shell_frame(
                &ctx,
                logical,
                spec,
                route,
                2.0,
                &hp,
                &od,
                &auto,
                &history,
                &mut settings,
                &mut log,
                &mut toasts,
                &mut home_cache,
                &mut audio_state,
                &mut disp_state,
                &mut diag_state,
            );
            let delay = out
                .viewport_output
                .get(&ViewportId::ROOT)
                .map(|v| v.repaint_delay)
                .unwrap_or(Duration::ZERO);
            assert_eq!(
                delay,
                Duration::MAX,
                "Route {route:?} requested idle repaint ({delay:?}) instead of 0 Hz"
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_full_shell_frame(
        ctx: &egui::Context,
        logical: Vec2,
        spec: ResponsiveSpec,
        route: AppRoute,
        time_sec: f64,
        hp: &HeadphoneState,
        od: &OverdriveTelemetry,
        auto: &AudioAutomationConfig,
        history: &[f32],
        settings: &mut ShellSettings,
        log: &mut ActivityLog,
        toasts: &mut ToastStack,
        home_cache: &mut HomeTextCache,
        audio_state: &mut AudioStudioState,
        disp_state: &mut DisplayState,
        diag_state: &mut DiagnosticsState,
    ) -> egui::FullOutput {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, logical)),
            time: Some(time_sec),
            ..Default::default()
        };
        ctx.run(raw, |ctx| {
            let accent = StudioTheme::AMBER;
            let _ = paint_sidebar(
                ctx,
                spec,
                route,
                log.warning_count(),
                log.len(),
                accent,
                settings,
            );
            let _ = paint_top_bar(ctx, spec, route, hp, od.profile, 0, true, settings);
            let _ = paint_footer(ctx, spec, 0, 120, true, settings);
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(StudioTheme::BG_CANVAS))
                .show(ctx, |ui| match route {
                    AppRoute::Home => {
                        let data = HomeContext {
                            telemetry_rev: 1,
                            headphone: hp,
                            overdrive: od,
                            hfp_locked_stereo: true,
                            apo_bound: true,
                            apo_heartbeat: 120,
                            verified_write_opcodes: 0,
                            service_online: true,
                            peak_history: history,
                            display_summary: "DDC Offline · Click to Probe",
                            display_online: false,
                            display_hdr_locked: false,
                        };
                        let _ = paint_home_cockpit(ui, spec, &data, home_cache);
                    }
                    AppRoute::AudioStudio => {
                        let data = AudioStudioContext {
                            telemetry_rev: 1,
                            headphone: hp,
                            overdrive: od,
                            automation: auto,
                            hfp_locked_stereo: true,
                            apo_bound: true,
                            apo_heartbeat: 120,
                            verified_write_opcodes: 0,
                            in_match_mode: false,
                            diag_output: "Clean",
                        };
                        let _ = paint_audio_studio(ui, spec, audio_state, &data);
                    }
                    AppRoute::Display => {
                        let _ = paint_display_view(ui, spec, disp_state);
                    }
                    AppRoute::Diagnostics => {
                        let data = DiagnosticsContext {
                            hfp_locked_stereo: true,
                            apo_bound: true,
                            apo_heartbeat: 120,
                            verified_write_opcodes: 0,
                            service_online: true,
                            overdrive: od,
                            diag_output: "Drift items: 0",
                            monitor_brightness: 70,
                            monitor_contrast: 50,
                        };
                        let _ = paint_diagnostics_view(ui, spec, diag_state, &data);
                    }
                });
            let mut drawer = false;
            let mut modal = false;
            paint_activity_log_drawer(ctx, &mut drawer, log, spec.font_scale);
            let _ = paint_rollback_modal(ctx, &mut modal, spec.font_scale);
            let _ = paint_toast_stack(ctx, toasts, spec.font_scale);
        })
    }
}
