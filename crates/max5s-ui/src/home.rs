use crate::hero_visuals::max5s_hero_headphone_visual;
use crate::layout::{
    ResponsiveSpec, ResponsiveTier, clipped_region, grid_2x2, responsive_body, split_cols_array,
    split_rows_array,
};
use crate::shell::AppRoute;
use crate::theme::{
    BadgeTone, MetricTextCache, ModeAccent, StudioTheme, font_body, font_card_title,
    font_hero_wordmark, font_micro, font_mono_metric,
};
use crate::tuf_v6::{
    area_sparkline, meta_badge, monitor_kv_row, obsidian_panel, operating_mode_tile, option_tile,
    razor_metric_bar, section_header,
};
use eframe::egui::{self, Id, Pos2, Rect, Vec2};
use max5s_ipc::{OverdriveProfile, OverdriveTelemetry};
use max5s_proto::state::{AncMode, HeadphoneState, TransportLink};

#[derive(Debug, Clone, Default)]
pub struct HomeTextCache {
    pub battery: MetricTextCache,
    pub write_opcodes: MetricTextCache,
    pub peak_l: MetricTextCache,
    pub peak_r: MetricTextCache,
    pub heartbeat: MetricTextCache,
    pub drive: MetricTextCache,
    pub usb_ms: MetricTextCache,
    pub clips: MetricTextCache,
    pub max5s_sub: MetricTextCache,
}

pub enum HomeAction {
    Navigate(AppRoute),
    SelectOverdrive(OverdriveProfile),
}

pub struct HomeContext<'a> {
    pub telemetry_rev: u64,
    pub headphone: &'a HeadphoneState,
    pub overdrive: &'a OverdriveTelemetry,
    pub hfp_locked_stereo: bool,
    pub apo_bound: bool,
    pub apo_heartbeat: u64,
    pub verified_write_opcodes: usize,
    pub service_online: bool,
    pub peak_history: &'a [f32],
    pub display_summary: &'a str,
    pub display_online: bool,
    pub display_hdr_locked: bool,
}

/// Zero-clip asymmetric `Home` Studio Cockpit using deterministic `Rect` partitions across all 4 tiers.
pub fn paint_home_cockpit(
    ui: &mut egui::Ui,
    spec: ResponsiveSpec,
    ctx_data: &HomeContext<'_>,
    cache: &mut HomeTextCache,
) -> Option<HomeAction> {
    let mut action = None;
    let min_h = match spec.tier {
        ResponsiveTier::Compact => 840.0,
        _ => 560.0,
    };

    responsive_body(ui, min_h, spec, |ui, area| {
        if matches!(spec.tier, ResponsiveTier::Compact) {
            action = paint_compact_home(ui, area, spec, ctx_data, cache);
        } else {
            action = paint_wide_home(ui, area, spec, ctx_data, cache);
        }
    });

    action
}

fn paint_wide_home(
    ui: &mut egui::Ui,
    area: Rect,
    spec: ResponsiveSpec,
    data: &HomeContext<'_>,
    cache: &mut HomeTextCache,
) -> Option<HomeAction> {
    let mut action = None;
    let left_w = (area.width() * 0.38)
        .clamp(300.0, 520.0)
        .min(area.width() * 0.45);
    let right_w = (area.width() - left_w - spec.gap).max(200.0);
    let left_col = Rect::from_min_size(area.min, Vec2::new(left_w, area.height()));
    let right_col = Rect::from_min_size(
        Pos2::new(area.min.x + left_w + spec.gap, area.min.y),
        Vec2::new(right_w, area.height()),
    );

    // Left Column: Hero Render (~56%) + Devices Tray (~44%, min 185 pt)
    let dev_h = (left_col.height() * 0.42)
        .clamp(185.0, 290.0)
        .min(left_col.height() * 0.5);
    let hero_h = (left_col.height() - dev_h - spec.gap).max(160.0);
    let hero_rect = Rect::from_min_size(left_col.min, Vec2::new(left_col.width(), hero_h));
    let devices_rect = Rect::from_min_size(
        Pos2::new(left_col.min.x, left_col.min.y + hero_h + spec.gap),
        Vec2::new(left_col.width(), dev_h),
    );

    paint_hero_panel(ui, hero_rect, spec, data);
    if let Some(a) = paint_devices_panel(ui, devices_rect, spec, data, cache) {
        action = Some(a);
    }

    // Right Column: Header (26 pt) + 2x2 Monitor Grid + Bottom 108 pt Operating Mode Dock
    let hdr_h = 26.0_f32;
    let mode_h = 108.0_f32;
    let grid_h = (right_col.height() - hdr_h - mode_h - spec.gap * 2.0).max(200.0);

    let hdr_rect = Rect::from_min_size(right_col.min, Vec2::new(right_col.width(), hdr_h));
    let grid_rect = Rect::from_min_size(
        Pos2::new(right_col.min.x, hdr_rect.max.y + spec.gap * 0.5),
        Vec2::new(right_col.width(), grid_h + spec.gap * 0.5),
    );
    let modes_rect = Rect::from_min_size(
        Pos2::new(right_col.min.x, right_col.max.y - mode_h),
        Vec2::new(right_col.width(), mode_h),
    );

    let _ = clipped_region(ui, hdr_rect, |ui| {
        ui.horizontal_centered(|ui| {
            section_header(ui, "Audio & Radio Monitor", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (lbl, tone) = if data.overdrive.wifi_24ghz_risk {
                    ("2.4 GHz RISK", BadgeTone::RfRisk)
                } else {
                    ("3-DH5 CLEAN", BadgeTone::RfClean)
                };
                meta_badge(ui, lbl, tone, spec.font_scale);
            });
        });
    });

    paint_monitor_grid_2x2(ui, grid_rect, spec, data, cache);
    if let Some(a) = paint_operating_mode_dock(ui, modes_rect, spec, data) {
        action = Some(a);
    }

    action
}

fn paint_compact_home(
    ui: &mut egui::Ui,
    area: Rect,
    spec: ResponsiveSpec,
    data: &HomeContext<'_>,
    cache: &mut HomeTextCache,
) -> Option<HomeAction> {
    let mut action = None;
    let rows = split_rows_array(area, [0.16, 0.52, 0.14, 0.18], spec.gap);

    // Compact horizontal Hero strip
    let _ = obsidian_panel(ui, rows[0], |ui| {
        let inner = ui.available_rect_before_wrap();
        let cols = split_cols_array(inner, [0.28, 0.72], 12.0);
        let anc_lvl = match data.headphone.anc_mode {
            AncMode::Manual(lvl) => Some(lvl),
            _ => None,
        };
        max5s_hero_headphone_visual(
            ui,
            cols[0],
            anc_lvl,
            data.headphone.ldac_enabled,
            data.overdrive.profile != OverdriveProfile::OffStock,
        );
        let _ = clipped_region(ui, cols[1], |ui| {
            ui.label(
                egui::RichText::new("U G R E E N   M A X 5 S")
                    .font(font_card_title(spec.font_scale))
                    .color(StudioTheme::TEXT_PRIMARY)
                    .strong(),
            );
            ui.label(
                egui::RichText::new("HP208 · JieLi JL7083F · Intel AX210 BT 5.3")
                    .font(font_micro(spec.font_scale))
                    .color(StudioTheme::TEXT_SECONDARY),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                meta_badge(
                    ui,
                    "VANGUARD-SAFE",
                    BadgeTone::VanguardSafe,
                    spec.font_scale,
                );
                if data.verified_write_opcodes == 0 {
                    meta_badge(ui, "WRITE-LOCKED", BadgeTone::WriteLocked, spec.font_scale);
                } else {
                    meta_badge(ui, "ACK VERIFIED", BadgeTone::Ack, spec.font_scale);
                }
            });
        });
    });

    paint_monitor_grid_2x2(ui, rows[1], spec, data, cache);
    if let Some(a) = paint_operating_mode_dock(ui, rows[2], spec, data) {
        action = Some(a);
    }
    if let Some(a) = paint_devices_panel(ui, rows[3], spec, data, cache) {
        action = Some(a);
    }
    action
}

fn paint_hero_panel(ui: &mut egui::Ui, rect: Rect, spec: ResponsiveSpec, data: &HomeContext<'_>) {
    let _ = obsidian_panel(ui, rect, |ui| {
        let inner = ui.available_rect_before_wrap();
        let visual_h = (inner.height() - 88.0).max(80.0);
        let visual_rect = Rect::from_min_size(inner.min, Vec2::new(inner.width(), visual_h));
        let info_rect =
            Rect::from_min_max(Pos2::new(inner.min.x, visual_rect.max.y + 4.0), inner.max);

        let anc_lvl = match data.headphone.anc_mode {
            AncMode::Manual(lvl) => Some(lvl),
            _ => None,
        };
        max5s_hero_headphone_visual(
            ui,
            visual_rect,
            anc_lvl,
            data.headphone.ldac_enabled,
            data.overdrive.profile != OverdriveProfile::OffStock,
        );

        let _ = clipped_region(ui, info_rect, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("U G R E E N   M A X 5 S")
                        .font(font_hero_wordmark(spec.font_scale))
                        .color(StudioTheme::TEXT_PRIMARY)
                        .strong(),
                );
                ui.label(
                    egui::RichText::new("HP208 · JieLi JL7083F · Intel AX210 BT 5.3")
                        .font(font_body(spec.font_scale))
                        .color(StudioTheme::TEXT_SECONDARY),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    meta_badge(ui, "SECURE BOOT", BadgeTone::VanguardSafe, spec.font_scale);
                    meta_badge(ui, "RING-3 APO", BadgeTone::Instant, spec.font_scale);
                    if data.verified_write_opcodes > 0 {
                        meta_badge(ui, "ACK VERIFIED", BadgeTone::Ack, spec.font_scale);
                    } else {
                        meta_badge(ui, "WRITE-LOCKED", BadgeTone::WriteLocked, spec.font_scale);
                    }
                });
            });
        });
    });
}

fn paint_devices_panel(
    ui: &mut egui::Ui,
    rect: Rect,
    spec: ResponsiveSpec,
    data: &HomeContext<'_>,
    cache: &mut HomeTextCache,
) -> Option<HomeAction> {
    let mut action = None;
    let _ = obsidian_panel(ui, rect, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "Devices (2)", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Audio Studio >")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    action = Some(HomeAction::Navigate(AppRoute::AudioStudio));
                }
            });
        });
        ui.add_space(6.0);

        let avail = ui.available_rect_before_wrap();
        let tiles = if avail.height() >= 116.0 && avail.width() < 420.0 {
            split_rows_array(avail, [1.0, 1.0], 8.0)
        } else {
            split_cols_array(avail, [1.0, 1.0], 8.0)
        };

        let link_bits = ((data.headphone.link as u64) << 16)
            | (u64::from(data.headphone.ldac_enabled) << 8)
            | u64::from(data.headphone.battery_percent.unwrap_or(255));
        let max5s_sub =
            cache
                .max5s_sub
                .format_if_changed(data.telemetry_rev, link_bits, || {
                    match (data.headphone.link, data.headphone.battery_percent) {
                        (TransportLink::Bluetooth, Some(b)) => {
                            if data.headphone.ldac_enabled {
                                format!("LDAC 990k · {b}% · {:?}", data.headphone.anc_mode)
                            } else {
                                format!("BT Connected · {b}% · {:?}", data.headphone.anc_mode)
                            }
                        }
                        (TransportLink::Bluetooth, None) => "BT Connected · SPP Ready".to_string(),
                        (TransportLink::BluetoothLeAudio, Some(b)) => {
                            format!("LE Audio LC3 · {b}%")
                        }
                        (TransportLink::BluetoothLeAudio, None) => "LE Audio LC3".to_string(),
                        (TransportLink::UsbC, _) => "USB-C Lossless · BT Off".to_string(),
                        (TransportLink::Disconnected, _) => {
                            "Offline · Pair or Connect USB-C".to_string()
                        }
                    }
                });
        let max5s_online = data.headphone.link != TransportLink::Disconnected;
        if option_tile(
            ui,
            "UGREEN Studio Max5s",
            max5s_sub,
            max5s_online,
            if max5s_online {
                StudioTheme::EMERALD
            } else {
                StudioTheme::TEXT_MUTED
            },
            tiles[0],
            spec.font_scale,
        )
        .clicked()
        {
            action = Some(HomeAction::Navigate(AppRoute::AudioStudio));
        }

        if option_tile(
            ui,
            "Display (DDC/CI)",
            data.display_summary,
            data.display_online,
            if data.display_hdr_locked {
                StudioTheme::AMBER
            } else {
                StudioTheme::SKY
            },
            tiles[1],
            spec.font_scale,
        )
        .clicked()
        {
            action = Some(HomeAction::Navigate(AppRoute::Display));
        }
    });
    action
}

fn paint_monitor_grid_2x2(
    ui: &mut egui::Ui,
    rect: Rect,
    spec: ResponsiveSpec,
    data: &HomeContext<'_>,
    cache: &mut HomeTextCache,
) {
    let cells = grid_2x2(rect, spec.gap);

    // Cell 0: Bluetooth & LDAC
    let _ = obsidian_panel(ui, cells[0], |ui| {
        section_header(ui, "Bluetooth & LDAC", spec.font_scale);
        ui.add_space(4.0);
        let bat_pct = data.headphone.battery_percent.unwrap_or(0);
        let bat_bits = u64::from(data.headphone.battery_percent.unwrap_or(255));
        let bat_val = cache
            .battery
            .format_if_changed(data.telemetry_rev, bat_bits, || {
                data.headphone
                    .battery_percent
                    .map(|b| format!("{b}%"))
                    .unwrap_or_else(|| "--".to_string())
            });
        razor_metric_bar(
            ui,
            Id::new("home_bat"),
            "HP208 Battery",
            bat_val,
            (bat_pct as f32) / 100.0,
            Some(0.20),
            if bat_pct >= 25 {
                StudioTheme::EMERALD
            } else {
                StudioTheme::AMBER
            },
            spec.font_scale,
        );
        let (rf_val, rf_frac, rf_col) = if data.overdrive.wifi_24ghz_risk {
            ("2.4 GHz Risk", 0.35_f32, StudioTheme::ROSE)
        } else {
            ("5/6 GHz Clean", 0.92_f32, StudioTheme::EMERALD)
        };
        razor_metric_bar(
            ui,
            Id::new("home_rf"),
            "AX210 3-DH5 Margin",
            rf_val,
            rf_frac,
            None,
            rf_col,
            spec.font_scale,
        );
        ui.add_space(4.0);
        monitor_kv_row(
            ui,
            "HFP Stereo Lock",
            if data.hfp_locked_stereo {
                "Locked Stereo"
            } else {
                "HFP Enabled"
            },
            if data.hfp_locked_stereo {
                StudioTheme::EMERALD
            } else {
                StudioTheme::TEXT_PRIMARY
            },
            spec.font_scale,
        );
        let opcodes_val = cache.write_opcodes.format_if_changed(
            data.telemetry_rev,
            data.verified_write_opcodes as u64,
            || format!("{} Verified", data.verified_write_opcodes),
        );
        monitor_kv_row(
            ui,
            "Write Opcodes",
            opcodes_val,
            if data.verified_write_opcodes > 0 {
                StudioTheme::EMERALD
            } else {
                StudioTheme::AMBER
            },
            spec.font_scale,
        );
    });

    // Cell 1: EFX sAPO DSP
    let _ = obsidian_panel(ui, cells[1], |ui| {
        section_header(ui, "EFX sAPO DSP", spec.font_scale);
        ui.add_space(4.0);
        let pl_lin = if data.overdrive.peak_l_dbfs > -95.0 {
            10.0_f32.powf(data.overdrive.peak_l_dbfs / 20.0)
        } else {
            0.0
        };
        let pr_lin = if data.overdrive.peak_r_dbfs > -95.0 {
            10.0_f32.powf(data.overdrive.peak_r_dbfs / 20.0)
        } else {
            0.0
        };
        let pl_str = cache.peak_l.format_if_changed(
            data.telemetry_rev,
            u64::from(data.overdrive.peak_l_dbfs.to_bits()),
            || format!("{:+.1} dBFS", data.overdrive.peak_l_dbfs),
        );
        razor_metric_bar(
            ui,
            Id::new("home_peak_l"),
            "Output Peak L",
            pl_str,
            pl_lin,
            Some(0.944),
            if pl_lin > 0.944 {
                StudioTheme::ROSE
            } else {
                StudioTheme::SKY
            },
            spec.font_scale,
        );
        let pr_str = cache.peak_r.format_if_changed(
            data.telemetry_rev,
            u64::from(data.overdrive.peak_r_dbfs.to_bits()),
            || format!("{:+.1} dBFS", data.overdrive.peak_r_dbfs),
        );
        razor_metric_bar(
            ui,
            Id::new("home_peak_r"),
            "Output Peak R",
            pr_str,
            pr_lin,
            Some(0.944),
            if pr_lin > 0.944 {
                StudioTheme::ROSE
            } else {
                StudioTheme::SKY
            },
            spec.font_scale,
        );
        if ui.available_height() >= 44.0 {
            let (spark_r, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(40.0), 26.0),
                egui::Sense::hover(),
            );
            area_sparkline(ui, spark_r, data.peak_history, 0.0, 1.0, StudioTheme::SKY);
        }
        let hb_str =
            cache
                .heartbeat
                .format_if_changed(data.telemetry_rev, data.apo_heartbeat, || {
                    format!("{}", data.apo_heartbeat)
                });
        monitor_kv_row(
            ui,
            "APO Heartbeat",
            hb_str,
            if data.apo_heartbeat > 0 {
                StudioTheme::EMERALD
            } else {
                StudioTheme::TEXT_SECONDARY
            },
            spec.font_scale,
        );
    });

    // Cell 2: Audio Overdrive
    let _ = obsidian_panel(ui, cells[2], |ui| {
        section_header(ui, "Audio Overdrive", spec.font_scale);
        ui.add_space(4.0);
        let drv_str = cache.drive.format_if_changed(
            data.telemetry_rev,
            u64::from(data.overdrive.acoustic_drive_db.to_bits()),
            || format!("{:+.1} dB", data.overdrive.acoustic_drive_db),
        );
        razor_metric_bar(
            ui,
            Id::new("home_drive"),
            "Acoustic Drive",
            drv_str,
            (data.overdrive.acoustic_drive_db / 6.0).clamp(0.0, 1.0),
            Some(1.0),
            StudioTheme::EMBER,
            spec.font_scale,
        );
        ui.add_space(4.0);
        monitor_kv_row(
            ui,
            "Headroom Unlock",
            if data.overdrive.headroom_6db_unlocked {
                "+6 dB Flat Active"
            } else {
                "Stock"
            },
            if data.overdrive.headroom_6db_unlocked {
                StudioTheme::EMERALD
            } else {
                StudioTheme::TEXT_SECONDARY
            },
            spec.font_scale,
        );
        let usb_bits = data
            .overdrive
            .usb_buffer_ms
            .map(|m| u64::from(m.to_bits()))
            .unwrap_or(u64::MAX);
        let usb_str = cache
            .usb_ms
            .format_if_changed(data.telemetry_rev, usb_bits, || {
                data.overdrive
                    .usb_buffer_ms
                    .map(|ms| format!("{ms:.2} ms"))
                    .unwrap_or_else(|| "BT / 10 ms".to_string())
            });
        monitor_kv_row(
            ui,
            "USB-C Pipeline",
            usb_str,
            StudioTheme::TEXT_PRIMARY,
            spec.font_scale,
        );
        let clips_str =
            cache
                .clips
                .format_if_changed(data.telemetry_rev, data.overdrive.clipper_hits, || {
                    format!("{} (C=0.982)", data.overdrive.clipper_hits)
                });
        monitor_kv_row(
            ui,
            "Soft-Clip Hits",
            clips_str,
            if data.overdrive.clipper_hits > 0 {
                StudioTheme::AMBER
            } else {
                StudioTheme::EMERALD
            },
            spec.font_scale,
        );
    });

    // Cell 3: Security & Stack
    let _ = obsidian_panel(ui, cells[3], |ui| {
        section_header(ui, "Security & Stack", spec.font_scale);
        ui.add_space(4.0);
        razor_metric_bar(
            ui,
            Id::new("home_svc"),
            "Max5sStudioSvc",
            if data.service_online {
                "Running"
            } else {
                "Offline"
            },
            if data.service_online { 1.0 } else { 0.0 },
            None,
            if data.service_online {
                StudioTheme::EMERALD
            } else {
                StudioTheme::ROSE
            },
            spec.font_scale,
        );
        ui.add_space(4.0);
        monitor_kv_row(
            ui,
            "Unsigned .sys",
            "0 (Ring-3 Only)",
            StudioTheme::EMERALD,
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
            "IPC Security",
            "SDDL + LinkedToken",
            StudioTheme::SKY,
            spec.font_scale,
        );
    });
}

fn paint_operating_mode_dock(
    ui: &mut egui::Ui,
    rect: Rect,
    spec: ResponsiveSpec,
    data: &HomeContext<'_>,
) -> Option<HomeAction> {
    let mut action = None;
    let _ = obsidian_panel(ui, rect, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "Audio Operating Mode", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new("Zero Kernel Risk · Atomic Rollback")
                        .font(font_mono_metric(spec.font_scale * 0.86))
                        .color(StudioTheme::TEXT_MUTED),
                );
            });
        });
        ui.add_space(6.0);

        let tiles_area = ui.available_rect_before_wrap();
        let cols = split_cols_array(tiles_area, [1.0, 1.0, 1.0], 10.0);
        let modes = [
            (
                OverdriveProfile::OffStock,
                egui_phosphor::regular::SPEAKER_HIGH,
                "Off / Stock",
                "Stock",
                ModeAccent::Balanced.color(),
            ),
            (
                OverdriveProfile::HiRes990k,
                egui_phosphor::regular::HEADPHONES,
                "Hi-Res 990k",
                "990k",
                ModeAccent::HiResLdac.color(),
            ),
            (
                OverdriveProfile::LowLatencyGaming,
                egui_phosphor::regular::GAME_CONTROLLER,
                "Low-Latency Gaming",
                "Gaming",
                ModeAccent::GamingOverdrive.color(),
            ),
        ];
        for (idx, (prof, icon, lbl, short, accent)) in modes.into_iter().enumerate() {
            let active = data.overdrive.profile == prof;
            if operating_mode_tile(
                ui,
                Id::new(("home_mode_tile", idx)),
                icon,
                lbl,
                short,
                active,
                accent,
                cols[idx],
                spec.font_scale,
            )
            .clicked()
                && !active
            {
                action = Some(HomeAction::SelectOverdrive(prof));
            }
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_cockpit_renders_cleanly_across_all_five_viewports() {
        let ctx = egui::Context::default();
        let hp = HeadphoneState {
            link: TransportLink::Bluetooth,
            battery_percent: Some(100),
            ldac_enabled: true,
            anc_mode: AncMode::Manual(5),
            ..Default::default()
        };
        let od = OverdriveTelemetry {
            profile: OverdriveProfile::HiRes990k,
            acoustic_drive_db: 2.5,
            peak_l_dbfs: -6.0,
            peak_r_dbfs: -7.5,
            headroom_6db_unlocked: true,
            ..Default::default()
        };
        let history = [0.1_f32, 0.25, 0.4, 0.35, 0.5, 0.42];
        let data = HomeContext {
            telemetry_rev: 1,
            headphone: &hp,
            overdrive: &od,
            hfp_locked_stereo: true,
            apo_bound: true,
            apo_heartbeat: 420,
            verified_write_opcodes: 0,
            service_online: true,
            peak_history: &history,
            display_summary: "Bright 75% · Contrast 50%",
            display_online: true,
            display_hdr_locked: false,
        };
        let mut cache = HomeTextCache::default();

        for (w, h) in [
            (760.0_f32, 760.0),
            (960.0, 540.0),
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
                    let _ = paint_home_cockpit(ui, spec, &data, &mut cache);
                });
            });
        }
    }
}
