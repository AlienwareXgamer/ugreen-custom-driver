use crate::layout::{
    ResponsiveSpec, clipped_region, responsive_body, split_cols_array, split_rows_array,
};
use crate::theme::{BadgeTone, StudioTheme, font_body, font_card_title, font_micro};
use crate::tuf_v6::{
    meta_badge, monitor_kv_row, obsidian_panel, pill_toggle, section_header, underlined_subtabs,
    well_frame,
};
use crate::worker::ComplianceSnapshot;
use eframe::egui::{self, Color32, CursorIcon, Id, Pos2, Rect, Stroke, Vec2};
use max5s_ipc::OverdriveTelemetry;
use max5s_ipc::profile_io::PortableProfile;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiagnosticsSubTab {
    #[default]
    HealthAndUpdates,
    VanguardSecurity,
    SystemHygiene,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DriftSummary {
    pub checked: bool,
    pub count: usize,
    pub items: Vec<String>,
}

/// Parses `max5s-svc health-check` output into a structured drift summary.
pub fn parse_drift_health_output(output: &str) -> DriftSummary {
    let mut summary = DriftSummary {
        checked: false,
        count: 0,
        items: Vec::new(),
    };
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Drift items:")
            && let Ok(n) = rest.trim().parse::<usize>()
        {
            summary.checked = true;
            summary.count = n;
        } else if trimmed.starts_with('[') {
            summary.items.push(trimmed.to_string());
        }
    }
    if !summary.items.is_empty() {
        summary.checked = true;
        summary.count = summary.count.max(summary.items.len());
    }
    summary
}

#[derive(Debug, Clone)]
pub struct DiagnosticsState {
    pub subtab: DiagnosticsSubTab,
    pub drift: DriftSummary,
    pub compliance: ComplianceSnapshot,
    pub profile_name: String,
    pub profile_json_buf: String,
    pub last_export_path: String,
    pub profile_feedback: String,
}

impl Default for DiagnosticsState {
    fn default() -> Self {
        Self {
            subtab: DiagnosticsSubTab::HealthAndUpdates,
            drift: DriftSummary::default(),
            compliance: ComplianceSnapshot::default(),
            profile_name: "Max5s-Studio-Profile".to_string(),
            profile_json_buf: String::new(),
            last_export_path: String::new(),
            profile_feedback: String::new(),
        }
    }
}

pub struct DiagnosticsContext<'a> {
    pub hfp_locked_stereo: bool,
    pub apo_bound: bool,
    pub apo_heartbeat: u64,
    pub verified_write_opcodes: usize,
    pub service_online: bool,
    pub overdrive: &'a OverdriveTelemetry,
    pub diag_output: &'a str,
    pub monitor_brightness: u32,
    pub monitor_contrast: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DiagnosticsAction {
    RunHealthCheck,
    HealStack,
    ExportSanitizedDiagnostics,
    ExportPortableProfile(PortableProfile),
    ImportPortableProfile(PortableProfile),
    RunComplianceCheck,
    SetHfpStereoLock(bool),
    RunAx210Check,
    RunApoStatus,
    RunAdminCli {
        label: &'static str,
        args: &'static [&'static str],
    },
    OpenRollbackModal,
}

/// Renders the multi-subtab `Diagnostics` center tailored strictly to `Standalone Audio Studio`.
/// Loopback sweep controls remain solely inside `Audio Studio -> Calibration & Diagnostics`.
pub fn paint_diagnostics_view(
    ui: &mut egui::Ui,
    spec: ResponsiveSpec,
    state: &mut DiagnosticsState,
    data: &DiagnosticsContext<'_>,
) -> Vec<DiagnosticsAction> {
    let mut actions = Vec::new();
    let avail = ui.available_rect_before_wrap();
    if avail.width() < 40.0 || avail.height() < 60.0 {
        return actions;
    }

    let top_bar_h = 34.0_f32;
    let top_bar = Rect::from_min_size(avail.min, Vec2::new(avail.width(), top_bar_h));
    let _ = clipped_region(
        ui,
        top_bar.shrink2(Vec2::new(spec.outer_pad_x, 2.0)),
        |ui| {
            ui.horizontal_centered(|ui| {
                if let Some(next_tab) = underlined_subtabs(
                    ui,
                    Id::new("diag_subtabs"),
                    state.subtab,
                    &[
                        ("Health & Updates", DiagnosticsSubTab::HealthAndUpdates),
                        ("Vanguard & Security", DiagnosticsSubTab::VanguardSecurity),
                        ("System Hygiene", DiagnosticsSubTab::SystemHygiene),
                    ],
                    StudioTheme::AMBER,
                    spec.font_scale,
                ) {
                    state.subtab = next_tab;
                }
                if avail.width() >= 560.0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        meta_badge(
                            ui,
                            "VANGUARD-SAFE",
                            BadgeTone::VanguardSafe,
                            spec.font_scale,
                        );
                    });
                }
            });
        },
    );

    let body_rect = Rect::from_min_max(Pos2::new(avail.min.x, top_bar.max.y + 4.0), avail.max);
    let _ = ui.allocate_rect(top_bar, egui::Sense::hover());
    let _ = clipped_region(ui, body_rect, |ui| {
        let min_h = if spec.two_col { 500.0 } else { 840.0 };
        responsive_body(ui, min_h, spec, |ui, area| match state.subtab {
            DiagnosticsSubTab::HealthAndUpdates => {
                paint_health_and_updates(ui, area, spec, state, data, &mut actions);
            }
            DiagnosticsSubTab::VanguardSecurity => {
                paint_vanguard_security(ui, area, spec, state, data, &mut actions);
            }
            DiagnosticsSubTab::SystemHygiene => {
                paint_system_hygiene(ui, area, spec, data, &mut actions);
            }
        });
    });

    actions
}

fn paint_health_and_updates(
    ui: &mut egui::Ui,
    area: Rect,
    spec: ResponsiveSpec,
    state: &mut DiagnosticsState,
    data: &DiagnosticsContext<'_>,
    actions: &mut Vec<DiagnosticsAction>,
) {
    let panes = if spec.two_col {
        split_cols_array(area, [0.52, 0.48], spec.gap)
    } else {
        split_rows_array(area, [0.52, 0.48], spec.gap)
    };

    let _ = obsidian_panel(ui, panes[0], |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "Windows Update Drift Guard", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !state.drift.checked {
                    meta_badge(ui, "UNCHECKED", BadgeTone::Offline, spec.font_scale);
                } else if state.drift.count == 0 {
                    meta_badge(ui, "ALL CLEAN (0 DRIFT)", BadgeTone::Ack, spec.font_scale);
                } else {
                    meta_badge(
                        ui,
                        &format!("{} DRIFTED", state.drift.count),
                        BadgeTone::RfRisk,
                        spec.font_scale,
                    );
                }
            });
        });
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            let hc_btn = egui::Button::new(
                egui::RichText::new("Run Health Check")
                    .font(font_body(spec.font_scale))
                    .color(StudioTheme::BG_CANVAS)
                    .strong(),
            )
            .fill(StudioTheme::AMBER)
            .stroke(Stroke::new(1.0_f32, StudioTheme::AMBER_BRIGHT));
            if ui
                .add(hc_btn)
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunHealthCheck);
            }
            if ui
                .button("Heal Stack")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::HealStack);
            }
            if ui
                .button("Export Sanitized Diagnostics")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::ExportSanitizedDiagnostics);
            }
        });

        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "Privacy Guarantee: scrubs C:\\Users\\<REDACTED>, MAC XX:XX:XX:**:**:**, and IPv4 <REDACTED_IP> before export.",
            )
            .font(font_micro(spec.font_scale))
            .color(StudioTheme::EMERALD),
        );
        if !state.last_export_path.is_empty() {
            ui.label(
                egui::RichText::new(format!("Last Export: {}", state.last_export_path))
                    .font(font_micro(spec.font_scale))
                    .color(StudioTheme::TEXT_SECONDARY),
            );
        }

        if !state.drift.items.is_empty() {
            ui.add_space(4.0);
            for item in &state.drift.items {
                ui.label(
                    egui::RichText::new(item)
                        .font(font_micro(spec.font_scale))
                        .color(StudioTheme::AMBER_BRIGHT),
                );
            }
        }

        ui.add_space(6.0);
        let avail_h = ui.available_height().max(90.0);
        let (well_r, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(80.0), avail_h),
            egui::Sense::hover(),
        );
        well_frame(ui, well_r);
        let _ = clipped_region(ui, well_r.shrink(6.0), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("diag_output_well_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut out = if data.diag_output.is_empty() {
                        "Run Health Check, AX210 Check, or Export Sanitized Diagnostics to view output."
                            .to_string()
                    } else {
                        data.diag_output.to_string()
                    };
                    ui.add(
                        egui::TextEdit::multiline(&mut out)
                            .font(egui::FontId::monospace(10.8 * spec.font_scale))
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                });
        });
    });

    let _ = obsidian_panel(ui, panes[1], |ui| {
        section_header(ui, "Portable Profiles (.tufprofile.json)", spec.font_scale);
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Name:")
                    .font(font_body(spec.font_scale))
                    .color(StudioTheme::TEXT_SECONDARY),
            );
            ui.add(
                egui::TextEdit::singleline(&mut state.profile_name)
                    .desired_width((ui.available_width() - 10.0).max(120.0)),
            );
        });
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Export .tufprofile.json")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                let clean_name = if state.profile_name.trim().is_empty() {
                    "Max5s-Studio-Profile"
                } else {
                    state.profile_name.trim()
                };
                let prof = PortableProfile {
                    schema_version: 1,
                    name: clean_name.to_string(),
                    overdrive: data.overdrive.profile,
                    acoustic_drive_db: data.overdrive.acoustic_drive_db,
                    monitor_brightness: data.monitor_brightness,
                    monitor_contrast: data.monitor_contrast,
                };
                if let Ok(json) = serde_json::to_string_pretty(&prof) {
                    state.profile_json_buf = json;
                }
                state.profile_feedback = format!("Prepared schema v1 export for '{clean_name}'");
                actions.push(DiagnosticsAction::ExportPortableProfile(prof));
            }
            if ui
                .button("Import & Validate JSON")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                match PortableProfile::from_json_sanitized(&state.profile_json_buf) {
                    Ok(parsed) => {
                        state.profile_name = parsed.name.clone();
                        state.profile_feedback = format!(
                            "Validated v1 '{}': Overdrive={:?}, Drive={:+.1} dB, Display={}%/{}%",
                            parsed.name,
                            parsed.overdrive,
                            parsed.acoustic_drive_db,
                            parsed.monitor_brightness,
                            parsed.monitor_contrast
                        );
                        actions.push(DiagnosticsAction::ImportPortableProfile(parsed));
                    }
                    Err(e) => {
                        state.profile_feedback = format!("Schema rejected: {e}");
                    }
                }
            }
        });

        if !state.profile_feedback.is_empty() {
            ui.add_space(4.0);
            let col = if state.profile_feedback.starts_with("Schema rejected") {
                StudioTheme::ROSE
            } else {
                StudioTheme::EMERALD
            };
            ui.label(
                egui::RichText::new(&state.profile_feedback)
                    .font(font_micro(spec.font_scale))
                    .color(col),
            );
        }

        ui.add_space(6.0);
        let editor_h = (ui.available_height() - 118.0).clamp(90.0, 210.0);
        let (ed_well, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(80.0), editor_h),
            egui::Sense::hover(),
        );
        well_frame(ui, ed_well);
        let _ = clipped_region(ui, ed_well.shrink(6.0), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("diag_profile_json_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut state.profile_json_buf)
                            .font(egui::FontId::monospace(10.5 * spec.font_scale))
                            .hint_text(
                                "Paste .tufprofile.json (schema_version: 1) or drag & drop...",
                            )
                            .desired_width(f32::INFINITY),
                    );
                });
        });

        ui.add_space(8.0);
        let upd_h = ui.available_height().max(82.0);
        let (upd_rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(80.0), upd_h),
            egui::Sense::hover(),
        );
        well_frame(ui, upd_rect);
        let _ = clipped_region(ui, upd_rect.shrink2(Vec2::new(10.0, 8.0)), |ui| {
            ui.label(
                egui::RichText::new("Verified Releases & Supply-Chain Policy")
                    .font(font_card_title(spec.font_scale * 0.92))
                    .color(StudioTheme::TEXT_PRIMARY),
            );
            monitor_kv_row(
                ui,
                "Installed Build",
                &format!("v{}", env!("CARGO_PKG_VERSION")),
                StudioTheme::TEXT_PRIMARY,
                spec.font_scale,
            );
            monitor_kv_row(
                ui,
                "Network Policy",
                "Manual Only (0 Background Calls)",
                StudioTheme::EMERALD,
                spec.font_scale,
            );
            monitor_kv_row(
                ui,
                "Release Gate",
                "Ed25519 + SHA-256 Fail-Closed",
                StudioTheme::SKY,
                spec.font_scale,
            );
        });
    });
}

fn format_opt_bool<'a>(
    val: Option<bool>,
    true_lbl: &'a str,
    false_lbl: &'a str,
) -> (&'a str, Color32) {
    match val {
        Some(true) => (true_lbl, StudioTheme::EMERALD),
        Some(false) => (false_lbl, StudioTheme::AMBER),
        None => ("Unchecked", StudioTheme::TEXT_MUTED),
    }
}

fn paint_vanguard_security(
    ui: &mut egui::Ui,
    area: Rect,
    spec: ResponsiveSpec,
    state: &DiagnosticsState,
    data: &DiagnosticsContext<'_>,
    actions: &mut Vec<DiagnosticsAction>,
) {
    let panes = if spec.two_col {
        split_cols_array(area, [0.52, 0.48], spec.gap)
    } else {
        split_rows_array(area, [0.52, 0.48], spec.gap)
    };

    let _ = obsidian_panel(ui, panes[0], |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "Live Pre-Flight Attestation", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button("Run Live Attestation")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    actions.push(DiagnosticsAction::RunComplianceCheck);
                }
            });
        });
        ui.add_space(6.0);

        let c = &state.compliance;
        let (sb_txt, sb_col) = if c.checked {
            match c.secure_boot_enabled {
                Some(true) => ("Enabled", StudioTheme::EMERALD),
                Some(false) => ("Disabled", StudioTheme::ROSE),
                None => ("Unavailable", StudioTheme::TEXT_MUTED),
            }
        } else {
            ("Probing...", StudioTheme::TEXT_MUTED)
        };
        monitor_kv_row(ui, "UEFI Secure Boot", sb_txt, sb_col, spec.font_scale);

        let (ts_txt, ts_col) = if c.checked {
            match c.testsigning_on {
                Some(false) => ("OFF (Stock Windows 11)", StudioTheme::EMERALD),
                Some(true) => ("ON (Dev Mode)", StudioTheme::ROSE),
                None => ("Unavailable", StudioTheme::TEXT_MUTED),
            }
        } else {
            ("Probing...", StudioTheme::TEXT_MUTED)
        };
        monitor_kv_row(ui, "TESTSIGNING", ts_txt, ts_col, spec.font_scale);

        let (hvci_txt, hvci_col) = if c.checked {
            format_opt_bool(c.hvci_enabled, "Enabled", "Off on Host")
        } else {
            ("Probing...", StudioTheme::TEXT_MUTED)
        };
        monitor_kv_row(
            ui,
            "HVCI (Memory Integrity)",
            hvci_txt,
            hvci_col,
            spec.font_scale,
        );

        let sys_txt = if c.unsigned_sys_count == 0 {
            "0 (Ring-3 User-Mode Only)".to_string()
        } else {
            format!("{} .sys Found!", c.unsigned_sys_count)
        };
        let sys_col = if c.unsigned_sys_count == 0 {
            StudioTheme::EMERALD
        } else {
            StudioTheme::ROSE
        };
        monitor_kv_row(
            ui,
            "Unsigned .sys Drivers",
            &sys_txt,
            sys_col,
            spec.font_scale,
        );

        monitor_kv_row(
            ui,
            "EFX sAPO DLL",
            if c.apo_dll_present {
                "Present in Program Files"
            } else {
                "Not Deployed Yet"
            },
            if c.apo_dll_present {
                StudioTheme::EMERALD
            } else {
                StudioTheme::AMBER
            },
            spec.font_scale,
        );

        let vgk_txt = if c.checked {
            c.vanguard_status.as_str()
        } else {
            "Probing..."
        };
        let vgk_col = if vgk_txt.starts_with("Running") {
            StudioTheme::EMERALD
        } else {
            StudioTheme::TEXT_SECONDARY
        };
        monitor_kv_row(
            ui,
            "Riot Vanguard (vgk.sys)",
            vgk_txt,
            vgk_col,
            spec.font_scale,
        );
    });

    let _ = obsidian_panel(ui, panes[1], |ui| {
        section_header(ui, "Privilege Boundary & Recovery", spec.font_scale);
        ui.add_space(6.0);

        monitor_kv_row(
            ui,
            "Named Pipe SDDL",
            "SY + BA + LinkedToken",
            StudioTheme::SKY,
            spec.font_scale,
        );
        monitor_kv_row(
            ui,
            "Control Shmem",
            "LOCAL SERVICE RO (LPAC)",
            StudioTheme::EMERALD,
            spec.font_scale,
        );
        monitor_kv_row(
            ui,
            "Telemetry Shmem",
            "LOCAL SERVICE RW (4 KB)",
            StudioTheme::EMERALD,
            spec.font_scale,
        );
        monitor_kv_row(
            ui,
            "Service Status",
            if data.service_online {
                "Max5sStudioSvc Online"
            } else {
                "Max5sStudioSvc Offline"
            },
            if data.service_online {
                StudioTheme::EMERALD
            } else {
                StudioTheme::ROSE
            },
            spec.font_scale,
        );
        monitor_kv_row(
            ui,
            "APO Endpoint",
            if data.apo_bound { "Bound" } else { "Unbound" },
            if data.apo_bound {
                StudioTheme::EMERALD
            } else {
                StudioTheme::AMBER
            },
            spec.font_scale,
        );
        monitor_kv_row(
            ui,
            "Verified BT Writes",
            &format!("{} Opcode(s)", data.verified_write_opcodes),
            if data.verified_write_opcodes > 0 {
                StudioTheme::EMERALD
            } else {
                StudioTheme::AMBER
            },
            spec.font_scale,
        );

        ui.add_space(12.0);
        let rb_btn = egui::Button::new(
            egui::RichText::new(format!(
                "{}  Force Rollback...",
                egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE
            ))
            .font(font_body(spec.font_scale))
            .color(StudioTheme::ROSE)
            .strong(),
        )
        .fill(StudioTheme::destructive_fill())
        .stroke(Stroke::new(1.0_f32, StudioTheme::ROSE));
        if ui
            .add(rb_btn)
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            actions.push(DiagnosticsAction::OpenRollbackModal);
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(
                "Requires modal confirmation before restoring FxProperties, HFP, AVRCP, AX210 power, and MMCSS from state_journal.json.",
            )
            .font(font_micro(spec.font_scale))
            .color(StudioTheme::TEXT_MUTED),
        );
    });
}

fn paint_system_hygiene(
    ui: &mut egui::Ui,
    area: Rect,
    spec: ResponsiveSpec,
    data: &DiagnosticsContext<'_>,
    actions: &mut Vec<DiagnosticsAction>,
) {
    let panes = if spec.two_col {
        split_cols_array(area, [0.50, 0.50], spec.gap)
    } else {
        split_rows_array(area, [0.50, 0.50], spec.gap)
    };

    let _ = obsidian_panel(ui, panes[0], |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "Instant Controls", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                meta_badge(ui, "INSTANT", BadgeTone::Instant, spec.font_scale);
            });
        });
        ui.add_space(8.0);

        let mut hfp = data.hfp_locked_stereo;
        if pill_toggle(
            ui,
            Id::new("diag_hfp_lock"),
            &mut hfp,
            "HFP Stereo-Lock (Prevent 16 kHz Mono)",
            StudioTheme::EMERALD,
            spec.font_scale,
        )
        .changed()
        {
            actions.push(DiagnosticsAction::SetHfpStereoLock(hfp));
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Check AX210 Wi-Fi & Power")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunAx210Check);
            }
            if ui
                .button("Check EFX sAPO Status")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunApoStatus);
            }
        });

        ui.add_space(10.0);
        monitor_kv_row(
            ui,
            "APO Heartbeat",
            &format!("{}", data.apo_heartbeat),
            if data.apo_heartbeat > 0 {
                StudioTheme::EMERALD
            } else {
                StudioTheme::TEXT_SECONDARY
            },
            spec.font_scale,
        );
        monitor_kv_row(
            ui,
            "Audiodg Watchdog",
            "2 faults / 60s -> Auto-Restore",
            StudioTheme::SKY,
            spec.font_scale,
        );
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            if ui
                .button("Force Rollback...")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::OpenRollbackModal);
            }
            meta_badge(ui, "AUTO-ROLLBACK", BadgeTone::Rollback, spec.font_scale);
        });
    });

    let _ = obsidian_panel(ui, panes[1], |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "Admin & Journaled Hygiene", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                meta_badge(ui, "ADMIN / JOURNALED", BadgeTone::Active, spec.font_scale);
            });
        });
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "HKLM & endpoint mutations require Administrator privileges and journal previous values atomically to state_journal.json.",
            )
            .font(font_micro(spec.font_scale))
            .color(StudioTheme::TEXT_SECONDARY),
        );
        ui.add_space(8.0);

        ui.label(
            egui::RichText::new("Intel USB\\VID_8087 Bluetooth Power Hygiene")
                .font(font_body(spec.font_scale))
                .color(StudioTheme::TEXT_PRIMARY),
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Disable USB Sleep")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunAdminCli {
                    label: "AX210 USB Sleep Off",
                    args: &["ax210-power", "--disable-sleep"],
                });
            }
            if ui
                .button("Restore USB Sleep")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunAdminCli {
                    label: "AX210 USB Sleep Restore",
                    args: &["ax210-power"],
                });
            }
        });

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("AVRCP Absolute Volume Policy")
                .font(font_body(spec.font_scale))
                .color(StudioTheme::TEXT_PRIMARY),
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Disable Abs Volume")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunAdminCli {
                    label: "AVRCP AbsVol Off",
                    args: &["avrcp-abs-vol", "--disable"],
                });
            }
            if ui
                .button("Restore Abs Volume")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunAdminCli {
                    label: "AVRCP AbsVol Restore",
                    args: &["avrcp-abs-vol"],
                });
            }
        });

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Windows 11 EFX sAPO Endpoint Slot")
                .font(font_body(spec.font_scale))
                .color(StudioTheme::TEXT_PRIMARY),
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Bind Composite (,15)")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunAdminCli {
                    label: "Bind EFX sAPO",
                    args: &["apo-bind", "--slot", "composite15"],
                });
            }
            if ui
                .button("Unbind & Restore FX")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(DiagnosticsAction::RunAdminCli {
                    label: "Unbind EFX sAPO",
                    args: &["apo-unbind"],
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use max5s_ipc::OverdriveProfile;

    #[test]
    fn drift_output_parser_extracts_count_and_items() {
        let clean = parse_drift_health_output("Drift items: 0\n");
        assert!(clean.checked);
        assert_eq!(clean.count, 0);
        assert!(clean.items.is_empty());

        let dirty = parse_drift_health_output(
            "Drift items: 2\n  [Critical] EFX sAPO DLL: Missing\n  [Warning] StateJournal Consistency: HFP locked\n",
        );
        assert!(dirty.checked);
        assert_eq!(dirty.count, 2);
        assert_eq!(dirty.items.len(), 2);
    }

    #[test]
    fn portable_profile_export_import_roundtrip_clamps_values() {
        let prof = PortableProfile {
            schema_version: 1,
            name: "Studio Reference".to_string(),
            overdrive: OverdriveProfile::HiRes990k,
            acoustic_drive_db: 2.5,
            monitor_brightness: 75,
            monitor_contrast: 50,
        };
        let json = serde_json::to_string_pretty(&prof).expect("serialize");
        let parsed = PortableProfile::from_json_sanitized(&json).expect("roundtrip");
        assert_eq!(parsed, prof);

        let oversized = r#"{
            "schema_version": 1,
            "name": "Hot",
            "overdrive": "LowLatencyGaming",
            "acoustic_drive_db": 40.0,
            "monitor_brightness": 250,
            "monitor_contrast": 199
        }"#;
        let clamped = PortableProfile::from_json_sanitized(oversized).expect("clamp");
        assert_eq!(clamped.acoustic_drive_db, 6.0);
        assert_eq!(clamped.monitor_brightness, 100);
        assert_eq!(clamped.monitor_contrast, 100);
    }

    #[test]
    fn diagnostics_view_renders_all_subtabs_and_viewports() {
        let ctx = egui::Context::default();
        let od = OverdriveTelemetry::default();
        let data = DiagnosticsContext {
            hfp_locked_stereo: true,
            apo_bound: true,
            apo_heartbeat: 120,
            verified_write_opcodes: 0,
            service_online: true,
            overdrive: &od,
            diag_output: "Drift items: 0",
            monitor_brightness: 75,
            monitor_contrast: 50,
        };
        let mut st = DiagnosticsState {
            compliance: ComplianceSnapshot {
                checked: true,
                secure_boot_enabled: Some(true),
                testsigning_on: Some(false),
                hvci_enabled: Some(false),
                unsigned_sys_count: 0,
                apo_dll_present: true,
                vanguard_status: "Running (vgk.sys)".to_string(),
            },
            ..Default::default()
        };

        for tab in [
            DiagnosticsSubTab::HealthAndUpdates,
            DiagnosticsSubTab::VanguardSecurity,
            DiagnosticsSubTab::SystemHygiene,
        ] {
            st.subtab = tab;
            for (w, h) in [
                (760.0_f32, 760.0),
                (1040.0, 680.0),
                (1536.0, 864.0),
                (2560.0, 1440.0),
            ] {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                    ..Default::default()
                };
                let spec = ResponsiveSpec::from_viewport(Vec2::new(w, h), None);
                let _ = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = paint_diagnostics_view(ui, spec, &mut st, &data);
                    });
                });
            }
        }
    }
}
