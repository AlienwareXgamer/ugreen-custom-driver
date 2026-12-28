use crate::ddc_monitor::{DdcSnapshot, VcpCodeRegistry};
use crate::layout::{
    ResponsiveSpec, clipped_region, responsive_body, split_cols_array, split_rows_array,
};
use crate::theme::{
    BadgeTone, StudioTheme, font_body, font_card_title, font_micro, font_mono_metric,
};
use crate::tuf_v6::{
    filled_slider_row, meta_badge, monitor_kv_row, obsidian_panel, pill_toggle, section_header,
    segmented_bar, well_frame,
};
use eframe::egui::{self, CornerRadius, CursorIcon, Id, Stroke, Vec2};
use max5s_ipc::MonitorVcpProfile;

#[derive(Debug, Clone)]
pub struct DisplayState {
    pub snapshot: DdcSnapshot,
    pub vcp_registry: VcpCodeRegistry,
    pub brightness_draft: f32,
    pub contrast_draft: f32,
    pub color_preset_draft: u32,
    pub display_mode_draft: u32,
    pub match_profile: MonitorVcpProfile,
    pub sync_on_match_mode: bool,
    pub last_status: String,
}

impl Default for DisplayState {
    fn default() -> Self {
        Self {
            snapshot: DdcSnapshot::default(),
            vcp_registry: VcpCodeRegistry::load_default(),
            brightness_draft: 70.0,
            contrast_draft: 50.0,
            color_preset_draft: 0x05,
            display_mode_draft: 0x00,
            match_profile: MonitorVcpProfile {
                brightness: 85,
                contrast: 55,
                display_mode: None,
            },
            sync_on_match_mode: true,
            last_status: "Awaiting Session-1 DDC/CI probe...".to_string(),
        }
    }
}

impl DisplayState {
    pub fn sync_from_snapshot(&mut self, snap: DdcSnapshot) {
        if let Some(m) = snap.primary_monitor()
            && m.ddc_supported
        {
            self.brightness_draft = m.brightness_cur.min(100) as f32;
            self.contrast_draft = m.contrast_cur.min(100) as f32;
            if let Some(cp) = m.color_preset {
                self.color_preset_draft = cp;
            }
            if let Some(dm) = m.display_mode {
                self.display_mode_draft = dm;
            }
            self.last_status = format!(
                "Synced from {} ({} monitor(s), HDR={})",
                m.name,
                snap.monitors.len(),
                snap.hdr_active
            );
        } else if snap.probed {
            self.last_status = if snap.monitors.is_empty() {
                "No physical monitors returned by EnumDisplayMonitors".to_string()
            } else {
                "Monitor enumerated, but DDC/CI VCP 0x10/0x12 did not respond".to_string()
            };
        }
        self.snapshot = snap;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DisplayAction {
    ProbeMonitors,
    SetBrightnessDebounced(u32),
    SetContrastDebounced(u32),
    SetColorPreset(u32),
    SetDisplayMode(u32),
    ApplyMatchProfile(MonitorVcpProfile),
}

/// Renders the `Display (DDC/CI)` workspace route with deterministic clipped partitions,
/// `120 ms` debounced brightness/contrast sliders, Windows HDR VCP guard, and AOC VCP audit.
pub fn paint_display_view(
    ui: &mut egui::Ui,
    spec: ResponsiveSpec,
    state: &mut DisplayState,
) -> Vec<DisplayAction> {
    let mut actions = Vec::new();
    let min_h = if spec.two_col { 540.0 } else { 880.0 };

    responsive_body(ui, min_h, spec, |ui, area| {
        let panes = if spec.two_col {
            split_cols_array(area, [0.52, 0.48], spec.gap)
        } else {
            split_rows_array(area, [0.54, 0.46], spec.gap)
        };

        paint_controls_panel(ui, panes[0], spec, state, &mut actions);
        paint_profile_and_probe_panel(ui, panes[1], spec, state, &mut actions);
    });

    actions
}

fn paint_controls_panel(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    spec: ResponsiveSpec,
    state: &mut DisplayState,
    actions: &mut Vec<DisplayAction>,
) {
    let _ = obsidian_panel(ui, rect, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "Monitor Status & Live Controls", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if state.snapshot.hdr_active {
                    meta_badge(ui, "HDR LOCKED", BadgeTone::HdrLocked, spec.font_scale);
                } else if state.snapshot.any_ddc_ready() {
                    meta_badge(ui, "DDC READY", BadgeTone::Ack, spec.font_scale);
                } else {
                    meta_badge(ui, "DDC OFFLINE", BadgeTone::Offline, spec.font_scale);
                }
            });
        });
        ui.add_space(6.0);

        if state.snapshot.hdr_active {
            let hdr_h = 54.0_f32;
            let (hdr_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(80.0), hdr_h),
                egui::Sense::hover(),
            );
            let p = ui.painter_at(hdr_rect);
            p.rect(
                hdr_rect,
                CornerRadius::same(StudioTheme::CONTROL_RADIUS),
                StudioTheme::selected_fill(StudioTheme::AMBER),
                Stroke::new(1.0_f32, StudioTheme::AMBER),
                egui::StrokeKind::Inside,
            );
            let _ = clipped_region(ui, hdr_rect.shrink2(Vec2::new(10.0, 6.0)), |ui| {
                ui.label(
                    egui::RichText::new("HDR Active - OSD Game / Color VCP Locked")
                        .font(font_card_title(spec.font_scale * 0.94))
                        .color(StudioTheme::AMBER_BRIGHT)
                        .strong(),
                );
                ui.label(
                    egui::RichText::new(
                        "Windows Advanced Color manages tone mapping; VCP 0x14 & 0xDC writes are safely locked.",
                    )
                    .font(font_micro(spec.font_scale))
                    .color(StudioTheme::TEXT_SECONDARY),
                );
            });
            ui.add_space(6.0);
        } else if state.snapshot.probed && !state.snapshot.any_ddc_ready() {
            let off_h = 66.0_f32;
            let (off_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(80.0), off_h),
                egui::Sense::hover(),
            );
            well_frame(ui, off_rect);
            let _ = clipped_region(ui, off_rect.shrink2(Vec2::new(10.0, 6.0)), |ui| {
                ui.label(
                    egui::RichText::new("No DDC/CI Display Responded")
                        .font(font_card_title(spec.font_scale * 0.92))
                        .color(StudioTheme::TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(
                        "Ensure DDC/CI = Yes in the monitor OSD (USB-C DP 1.4 / DisplayPort / HDMI) and re-probe.",
                    )
                    .font(font_micro(spec.font_scale))
                    .color(StudioTheme::TEXT_SECONDARY),
                );
            });
            ui.add_space(6.0);
        }

        let mon_name = state
            .snapshot
            .primary_monitor()
            .map(|m| m.name.as_str())
            .unwrap_or(&state.vcp_registry.monitor_name);
        monitor_kv_row(
            ui,
            "Active Panel",
            mon_name,
            StudioTheme::TEXT_PRIMARY,
            spec.font_scale,
        );
        monitor_kv_row(
            ui,
            "Session-1 Worker",
            "50 ms I2C / 120 ms Debounce",
            StudioTheme::SKY,
            spec.font_scale,
        );
        monitor_kv_row(
            ui,
            "Windows HDR",
            if state.snapshot.hdr_active {
                "Active (OSD VCP Locked)"
            } else if state.snapshot.hdr_supported {
                "Supported (SDR Active)"
            } else {
                "SDR"
            },
            if state.snapshot.hdr_active {
                StudioTheme::AMBER
            } else {
                StudioTheme::EMERALD
            },
            spec.font_scale,
        );
        ui.add_space(8.0);

        if filled_slider_row(
            ui,
            Id::new("ddc_brightness_slider"),
            "Brightness (VCP 0x10)",
            &mut state.brightness_draft,
            0.0..=100.0,
            "%",
            &[(25.0, "25%"), (50.0, "50%"), (75.0, "75%"), (100.0, "100%")],
            StudioTheme::AMBER,
            spec.font_scale,
        ) {
            let v = state.brightness_draft.round().clamp(0.0, 100.0) as u32;
            actions.push(DisplayAction::SetBrightnessDebounced(v));
        }

        ui.add_space(8.0);
        if filled_slider_row(
            ui,
            Id::new("ddc_contrast_slider"),
            "Contrast (VCP 0x12)",
            &mut state.contrast_draft,
            0.0..=100.0,
            "%",
            &[(40.0, "40%"), (50.0, "50%"), (60.0, "60%"), (75.0, "75%")],
            StudioTheme::SKY,
            spec.font_scale,
        ) {
            let v = state.contrast_draft.round().clamp(0.0, 100.0) as u32;
            actions.push(DisplayAction::SetContrastDebounced(v));
        }

        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("Color Preset (VCP 0x14)")
                .font(font_body(spec.font_scale))
                .color(StudioTheme::TEXT_SECONDARY),
        );
        ui.add_space(4.0);
        ui.add_enabled_ui(!state.snapshot.hdr_active, |ui| {
            if let Some(cp) = segmented_bar(
                ui,
                Id::new("ddc_color_preset"),
                state.color_preset_draft,
                &[
                    ("sRGB", 0x01),
                    ("6500K", 0x05),
                    ("7500K", 0x06),
                    ("9300K", 0x08),
                    ("User1", 0x0B),
                ],
                StudioTheme::AMBER,
                spec.font_scale,
            ) {
                state.color_preset_draft = cp;
                actions.push(DisplayAction::SetColorPreset(cp));
            }
        });

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Display Mode (VCP 0xDC)")
                .font(font_body(spec.font_scale))
                .color(StudioTheme::TEXT_SECONDARY),
        );
        ui.add_space(4.0);
        ui.add_enabled_ui(!state.snapshot.hdr_active, |ui| {
            if let Some(dm) = segmented_bar(
                ui,
                Id::new("ddc_display_mode"),
                state.display_mode_draft,
                &[
                    ("Standard", 0x00),
                    ("Movie", 0x02),
                    ("Game", 0x04),
                    ("Sports", 0x05),
                ],
                StudioTheme::EMBER,
                spec.font_scale,
            ) {
                state.display_mode_draft = dm;
                actions.push(DisplayAction::SetDisplayMode(dm));
            }
        });
    });
}

fn paint_profile_and_probe_panel(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    spec: ResponsiveSpec,
    state: &mut DisplayState,
    actions: &mut Vec<DisplayAction>,
) {
    let _ = obsidian_panel(ui, rect, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "Match Profile & VCP Guard", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let probe_btn = egui::Button::new(
                    egui::RichText::new(format!(
                        "{}  Probe DDC/CI",
                        egui_phosphor::regular::ARROWS_CLOCKWISE
                    ))
                    .font(font_body(spec.font_scale))
                    .color(StudioTheme::BG_CANVAS)
                    .strong(),
                )
                .fill(StudioTheme::AMBER)
                .stroke(Stroke::new(1.0_f32, StudioTheme::AMBER_BRIGHT));
                if ui
                    .add(probe_btn)
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(
                        "Query active HMONITOR physical monitors, VCP replies, HDR state, and MCCS capabilities",
                    )
                    .clicked()
                {
                    actions.push(DisplayAction::ProbeMonitors);
                }
            });
        });
        ui.add_space(6.0);

        let _ = pill_toggle(
            ui,
            Id::new("ddc_sync_match_toggle"),
            &mut state.sync_on_match_mode,
            "Apply Match Monitor Profile on Valorant Launch",
            StudioTheme::EMBER,
            spec.font_scale,
        );
        ui.add_space(6.0);

        let mut mb = state.match_profile.brightness as f32;
        if filled_slider_row(
            ui,
            Id::new("ddc_match_bright"),
            "Match Brightness",
            &mut mb,
            0.0..=100.0,
            "%",
            &[(70.0, "70%"), (85.0, "85%"), (100.0, "100%")],
            StudioTheme::EMBER,
            spec.font_scale,
        ) {
            state.match_profile.brightness = mb.round().clamp(0.0, 100.0) as u32;
        }
        ui.add_space(4.0);

        let mut mc = state.match_profile.contrast as f32;
        if filled_slider_row(
            ui,
            Id::new("ddc_match_contrast"),
            "Match Contrast",
            &mut mc,
            0.0..=100.0,
            "%",
            &[(50.0, "50%"), (55.0, "55%"), (65.0, "65%")],
            StudioTheme::SKY,
            spec.font_scale,
        ) {
            state.match_profile.contrast = mc.round().clamp(0.0, 100.0) as u32;
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui
                .button("Apply Match Profile Now")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                state.brightness_draft = state.match_profile.brightness as f32;
                state.contrast_draft = state.match_profile.contrast as f32;
                actions.push(DisplayAction::ApplyMatchProfile(state.match_profile));
            }
            ui.label(
                egui::RichText::new(&state.last_status)
                    .font(font_micro(spec.font_scale))
                    .color(StudioTheme::TEXT_MUTED),
            );
        });

        ui.add_space(8.0);
        ui.separator();
        ui.label(
            egui::RichText::new(format!(
                "Verified VCP Guard ({})",
                state.vcp_registry.monitor_name
            ))
            .font(font_card_title(spec.font_scale * 0.92))
            .color(StudioTheme::TEXT_PRIMARY),
        );
        ui.add_space(4.0);

        for entry in &state.vcp_registry.entries {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("0x{:02X}  {}", entry.code, entry.name))
                        .font(font_mono_metric(spec.font_scale * 0.88))
                        .color(StudioTheme::TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if entry.verified {
                        meta_badge(ui, "VERIFIED", BadgeTone::Ack, spec.font_scale * 0.9);
                    } else {
                        meta_badge(
                            ui,
                            "WRITE-LOCKED",
                            BadgeTone::WriteLocked,
                            spec.font_scale * 0.9,
                        );
                    }
                });
            });
        }

        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Capabilities & Probe Output")
                .font(font_micro(spec.font_scale))
                .color(StudioTheme::TEXT_MUTED),
        );
        ui.add_space(3.0);
        let avail_h = ui.available_height().max(72.0);
        let (well_r, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(80.0), avail_h),
            egui::Sense::hover(),
        );
        well_frame(ui, well_r);
        let _ = clipped_region(ui, well_r.shrink(6.0), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("ddc_probe_output_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut text = if state.snapshot.probe_summary.is_empty() {
                        "Click 'Probe DDC/CI' to query physical monitors and MCCS VCP capabilities."
                            .to_string()
                    } else {
                        state.snapshot.probe_summary.clone()
                    };
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .font(egui::FontId::monospace(10.5 * spec.font_scale))
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ddc_monitor::PhysicalMonitorInfo;
    use eframe::egui::{Pos2, Rect};

    #[test]
    fn display_view_renders_offline_sdr_and_hdr_across_viewports() {
        let ctx = egui::Context::default();
        let scenarios = [
            DdcSnapshot {
                probed: true,
                hdr_active: false,
                hdr_supported: false,
                monitors: Vec::new(),
                probe_summary: "No DDC monitor found".to_string(),
            },
            DdcSnapshot {
                probed: true,
                hdr_active: false,
                hdr_supported: true,
                monitors: vec![PhysicalMonitorInfo {
                    name: "AOC 24G50Z".to_string(),
                    ddc_supported: true,
                    brightness_cur: 75,
                    brightness_max: 100,
                    contrast_cur: 50,
                    contrast_max: 100,
                    color_preset: Some(0x05),
                    display_mode: Some(0x00),
                    capabilities: "(prot(monitor)vcp(10 12 14 DC))".to_string(),
                }],
                probe_summary: "OK".to_string(),
            },
            DdcSnapshot {
                probed: true,
                hdr_active: true,
                hdr_supported: true,
                monitors: vec![PhysicalMonitorInfo {
                    name: "AOC 24G50Z HDR".to_string(),
                    ddc_supported: true,
                    brightness_cur: 80,
                    brightness_max: 100,
                    contrast_cur: 50,
                    contrast_max: 100,
                    color_preset: Some(0x05),
                    display_mode: Some(0x04),
                    capabilities: String::new(),
                }],
                probe_summary: "HDR Locked".to_string(),
            },
        ];

        for snap in scenarios {
            let mut st = DisplayState::default();
            st.sync_from_snapshot(snap);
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
                        let _ = paint_display_view(ui, spec, &mut st);
                    });
                });
            }
        }
    }
}
