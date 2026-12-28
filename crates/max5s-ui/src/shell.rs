use crate::layout::{ResponsiveSpec, ResponsiveTier};
use crate::theme::{
    BadgeTone, MetricTextCache, StudioTheme, font_body, font_card_title, font_micro,
    font_mono_metric, font_route_title,
};
use crate::tuf_v6::{
    meta_badge, paint_triple_slash, pill_toggle, sidebar_nav_item, status_dot_pill,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Id, Pos2, Sense, Stroke, Vec2,
};
use max5s_ipc::OverdriveProfile;
use max5s_proto::state::{HeadphoneState, TransportLink};

/// Standalone Audio Studio capability-gated routes (ASUS-only routes cleanly omitted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppRoute {
    Home,
    AudioStudio,
    Display,
    Diagnostics,
}

impl AppRoute {
    pub fn title(self) -> &'static str {
        match self {
            Self::Home => "Studio Overview",
            Self::AudioStudio => "Audio Studio",
            Self::Display => "Display (DDC/CI)",
            Self::Diagnostics => "Diagnostics",
        }
    }

    pub fn nav_label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::AudioStudio => "Audio Studio",
            Self::Display => "Display",
            Self::Diagnostics => "Diagnostics",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Home => egui_phosphor::regular::HOUSE,
            Self::AudioStudio => egui_phosphor::regular::HEADPHONES,
            Self::Display => egui_phosphor::regular::MONITOR,
            Self::Diagnostics => egui_phosphor::regular::SHIELD_CHECK,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShellSettings {
    pub ui_zoom: f32,
    pub mica_alt: bool,
    pub auto_start: bool,
    pub start_minimized: bool,
    pub manual_sidebar_collapsed: Option<bool>,
    pub settings_open: bool,
    pub transport_popover_open: bool,
    pub footer_hb_cache: MetricTextCache,
    pub sidebar_log_cache: MetricTextCache,
}

impl Default for ShellSettings {
    fn default() -> Self {
        Self {
            ui_zoom: 1.0,
            mica_alt: false,
            auto_start: false,
            start_minimized: false,
            manual_sidebar_collapsed: None,
            settings_open: false,
            transport_popover_open: false,
            footer_hb_cache: MetricTextCache::default(),
            sidebar_log_cache: MetricTextCache::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShellAction {
    Navigate(AppRoute),
    RefreshSnapshot,
    OpenRollbackModal,
    ToggleLogDrawer,
    MinimizeToTray,
    ToggleSidebarCollapse,
    SetZoom(f32),
    SetMicaAlt(bool),
    SetAutoStart(bool),
}

pub fn link_pill_summary(state: &HeadphoneState) -> (&'static str, Color32) {
    match state.link {
        TransportLink::Bluetooth if state.ldac_enabled => ("LDAC 990k", StudioTheme::EMERALD),
        TransportLink::Bluetooth => ("BT Connected (SBC)", StudioTheme::AMBER),
        TransportLink::BluetoothLeAudio => ("LE Audio LC3", StudioTheme::SKY),
        TransportLink::UsbC => ("USB-C Lossless", StudioTheme::EMERALD),
        TransportLink::Disconnected => ("HP208 Offline", StudioTheme::TEXT_MUTED),
    }
}

pub fn overdrive_short_label(profile: OverdriveProfile) -> (&'static str, Color32) {
    match profile {
        OverdriveProfile::OffStock => ("Stock", StudioTheme::SKY),
        OverdriveProfile::HiRes990k => ("Hi-Res 990k", StudioTheme::AMBER),
        OverdriveProfile::LowLatencyGaming => ("Gaming OD", StudioTheme::EMBER),
    }
}

/// Collapsible grouped sidebar (`56 pt` rail / `192–220 pt` expanded) with measured `112 pt`
/// bottom utility dock (zero empty box, zero bottom overlap).
#[allow(clippy::too_many_arguments)]
pub fn paint_sidebar(
    ctx: &egui::Context,
    spec: ResponsiveSpec,
    active_route: AppRoute,
    warn_count: usize,
    log_count: usize,
    accent: Color32,
    settings: &mut ShellSettings,
) -> Option<ShellAction> {
    let mut action = None;
    let collapsed = spec.sidebar_collapsed;

    egui::SidePanel::left("studio_sidebar")
        .resizable(false)
        .exact_width(spec.sidebar_width)
        .frame(
            egui::Frame::new()
                .fill(StudioTheme::BG_CHROME)
                .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE))
                .inner_margin(egui::Margin::symmetric(8, 10)),
        )
        .show(ctx, |ui| {
            // Top collapse toggle + MAX5S geometric monogram
            ui.horizontal(|ui| {
                let btn = egui::Button::new(
                    egui::RichText::new(egui_phosphor::regular::LIST)
                        .font(FontId::proportional(15.0 * spec.font_scale))
                        .color(StudioTheme::TEXT_PRIMARY),
                )
                .fill(StudioTheme::BG_CONTROL)
                .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE))
                .min_size(Vec2::new(34.0, 28.0));
                if ui
                    .add(btn)
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(if collapsed {
                        "Expand sidebar"
                    } else {
                        "Collapse sidebar"
                    })
                    .clicked()
                {
                    action = Some(ShellAction::ToggleSidebarCollapse);
                }

                if !collapsed {
                    ui.add_space(4.0);
                    let (slash_rect, _) =
                        ui.allocate_exact_size(Vec2::new(16.0, 12.0), Sense::hover());
                    paint_triple_slash(
                        &ui.painter_at(slash_rect),
                        slash_rect.min,
                        12.0,
                        StudioTheme::AMBER,
                    );
                    ui.label(
                        egui::RichText::new("MAX5S")
                            .font(font_card_title(spec.font_scale))
                            .color(StudioTheme::TEXT_PRIMARY)
                            .strong(),
                    );
                }
            });

            ui.add_space(12.0);

            // Primary routes
            for route in [AppRoute::Home, AppRoute::AudioStudio] {
                if sidebar_nav_item(
                    ui,
                    Id::new(("nav", route.nav_label())),
                    route.icon(),
                    route.nav_label(),
                    active_route == route,
                    collapsed,
                    None,
                    accent,
                    spec.font_scale,
                )
                .clicked()
                {
                    action = Some(ShellAction::Navigate(route));
                }
                ui.add_space(2.0);
            }

            // DEVICES group
            ui.add_space(10.0);
            if !collapsed {
                ui.label(
                    egui::RichText::new("  DEVICES")
                        .font(font_micro(spec.font_scale))
                        .color(StudioTheme::TEXT_MUTED),
                );
                ui.add_space(4.0);
            } else {
                ui.separator();
            }
            if sidebar_nav_item(
                ui,
                Id::new("nav_display"),
                AppRoute::Display.icon(),
                AppRoute::Display.nav_label(),
                active_route == AppRoute::Display,
                collapsed,
                None,
                accent,
                spec.font_scale,
            )
            .clicked()
            {
                action = Some(ShellAction::Navigate(AppRoute::Display));
            }

            // SYSTEM group
            ui.add_space(10.0);
            if !collapsed {
                ui.label(
                    egui::RichText::new("  SYSTEM")
                        .font(font_micro(spec.font_scale))
                        .color(StudioTheme::TEXT_MUTED),
                );
                ui.add_space(4.0);
            } else {
                ui.separator();
            }
            if sidebar_nav_item(
                ui,
                Id::new("nav_diag"),
                AppRoute::Diagnostics.icon(),
                AppRoute::Diagnostics.nav_label(),
                active_route == AppRoute::Diagnostics,
                collapsed,
                None,
                accent,
                spec.font_scale,
            )
            .clicked()
            {
                action = Some(ShellAction::Navigate(AppRoute::Diagnostics));
            }

            // Flex spacer pushing measured 112 pt utility dock to bottom cleanly
            let bottom_block_h = 112.0_f32;
            let spacer_h = (ui.available_height() - bottom_block_h).max(8.0);
            ui.add_space(spacer_h);

            // Top hairline for bottom utility dock
            let line_y = ui.cursor().min.y;
            ui.painter().line_segment(
                [
                    Pos2::new(ui.min_rect().min.x, line_y),
                    Pos2::new(ui.max_rect().max.x, line_y),
                ],
                Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE),
            );
            ui.add_space(8.0);

            // 1. Force Rollback (destructive rose tint -> opens confirmation modal)
            let rb_text = if collapsed {
                egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE.to_string()
            } else {
                format!(
                    "{}  Force Rollback",
                    egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE
                )
            };
            let rb_btn = egui::Button::new(
                egui::RichText::new(rb_text)
                    .font(font_body(spec.font_scale))
                    .color(StudioTheme::ROSE),
            )
            .fill(StudioTheme::destructive_fill())
            .stroke(Stroke::new(
                1.0_f32,
                StudioTheme::with_alpha(StudioTheme::ROSE, 120),
            ))
            .min_size(Vec2::new(ui.available_width(), 28.0));
            let rb_resp = ui
                .add(rb_btn)
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(
                    "Atomically restore FxProperties, HFP, AVRCP, AX210 power, and Overdrive",
                );
            if rb_resp.clicked() {
                action = Some(ShellAction::OpenRollbackModal);
            }
            ui.add_space(5.0);

            // 2. Activity Log (with compact ! N badge -> opens slide-over drawer)
            let log_key = ((log_count as u64) << 16) | (warn_count as u64);
            let log_text: &str = if collapsed {
                egui_phosphor::regular::SCROLL
            } else {
                settings
                    .sidebar_log_cache
                    .format_if_changed(log_key, warn_count as u64, || {
                        if warn_count > 0 {
                            format!(
                                "{}  Activity ({log_count})  ! {warn_count}",
                                egui_phosphor::regular::SCROLL
                            )
                        } else {
                            format!(
                                "{}  Activity Log ({log_count})",
                                egui_phosphor::regular::SCROLL
                            )
                        }
                    })
            };
            let log_col = if warn_count > 0 {
                StudioTheme::AMBER_BRIGHT
            } else {
                StudioTheme::TEXT_SECONDARY
            };
            let log_btn = egui::Button::new(
                egui::RichText::new(log_text)
                    .font(font_body(spec.font_scale))
                    .color(log_col),
            )
            .fill(StudioTheme::BG_CONTROL)
            .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE))
            .min_size(Vec2::new(ui.available_width(), 28.0));
            if ui
                .add(log_btn)
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Open slide-over Activity Log drawer")
                .clicked()
            {
                action = Some(ShellAction::ToggleLogDrawer);
            }
            ui.add_space(5.0);

            // 3. Minimize to Tray
            let tray_text = if collapsed {
                egui_phosphor::regular::MINUS.to_string()
            } else {
                format!("{}  Minimize to Tray", egui_phosphor::regular::MINUS)
            };
            let tray_btn = egui::Button::new(
                egui::RichText::new(tray_text)
                    .font(font_body(spec.font_scale))
                    .color(StudioTheme::TEXT_SECONDARY),
            )
            .fill(StudioTheme::BG_CONTROL)
            .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE))
            .min_size(Vec2::new(ui.available_width(), 28.0));
            if ui
                .add(tray_btn)
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Hide console to Windows system tray (0% CPU idle)")
                .clicked()
            {
                action = Some(ShellAction::MinimizeToTray);
            }
        });

    action
}

/// `46 pt` top command bar with route title, live codec status pill popover, read-only mode
/// indicator, `Vanguard Ready` badge, `Refresh`, `Settings` gear popover, and `ONLINE` dot.
#[allow(clippy::too_many_arguments)]
pub fn paint_top_bar(
    ctx: &egui::Context,
    spec: ResponsiveSpec,
    route: AppRoute,
    headphone: &HeadphoneState,
    overdrive_profile: OverdriveProfile,
    verified_write_opcodes: usize,
    service_online: bool,
    settings: &mut ShellSettings,
) -> Vec<ShellAction> {
    let mut actions = Vec::new();
    let is_compact = matches!(spec.tier, ResponsiveTier::Compact);

    egui::TopBottomPanel::top("studio_top_bar")
        .exact_height(46.0)
        .frame(
            egui::Frame::new()
                .fill(StudioTheme::BG_CHROME)
                .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE))
                .inner_margin(egui::Margin::symmetric(14, 6)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(
                    egui::RichText::new(route.title())
                        .font(font_route_title(spec.font_scale))
                        .color(StudioTheme::TEXT_PRIMARY)
                        .strong(),
                );
                ui.add_space(10.0);

                let (link_lbl, link_col) = link_pill_summary(headphone);
                let link_resp = status_dot_pill(ui, link_col, link_lbl, spec.font_scale)
                    .on_hover_text(
                        "Click for live Bluetooth / USB-C transport & write-lock details",
                    );
                if link_resp.clicked() {
                    settings.transport_popover_open = !settings.transport_popover_open;
                    settings.settings_open = false;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Service ONLINE / OFFLINE indicator
                    let (svc_lbl, svc_col) = if service_online {
                        ("ONLINE", StudioTheme::EMERALD)
                    } else {
                        ("OFFLINE", StudioTheme::ROSE)
                    };
                    ui.horizontal(|ui| {
                        let (dot_r, _) =
                            ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 3.5, svc_col);
                        ui.label(
                            egui::RichText::new(svc_lbl)
                                .font(font_micro(spec.font_scale))
                                .color(svc_col),
                        );
                    });
                    ui.add_space(6.0);

                    // Settings gear popover button
                    let gear_btn = egui::Button::new(
                        egui::RichText::new(egui_phosphor::regular::GEAR)
                            .font(FontId::proportional(15.0 * spec.font_scale))
                            .color(if settings.settings_open {
                                StudioTheme::AMBER_BRIGHT
                            } else {
                                StudioTheme::TEXT_PRIMARY
                            }),
                    )
                    .fill(if settings.settings_open {
                        StudioTheme::selected_fill(StudioTheme::AMBER)
                    } else {
                        StudioTheme::BG_CONTROL
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if settings.settings_open {
                            StudioTheme::AMBER
                        } else {
                            StudioTheme::BORDER_HAIRLINE
                        },
                    ))
                    .min_size(Vec2::new(30.0, 28.0));
                    if ui
                        .add(gear_btn)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Settings (UI Zoom, Mica Alt, Tray)")
                        .clicked()
                    {
                        settings.settings_open = !settings.settings_open;
                        settings.transport_popover_open = false;
                    }

                    // Refresh button
                    let ref_btn = egui::Button::new(
                        egui::RichText::new(egui_phosphor::regular::ARROWS_CLOCKWISE)
                            .font(FontId::proportional(14.0 * spec.font_scale))
                            .color(StudioTheme::TEXT_PRIMARY),
                    )
                    .fill(StudioTheme::BG_CONTROL)
                    .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE))
                    .min_size(Vec2::new(30.0, 28.0));
                    if ui
                        .add(ref_btn)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Refresh live snapshot from Max5sStudioSvc")
                        .clicked()
                    {
                        actions.push(ShellAction::RefreshSnapshot);
                    }

                    if !is_compact {
                        meta_badge(
                            ui,
                            "VANGUARD-SAFE",
                            BadgeTone::VanguardSafe,
                            spec.font_scale,
                        );
                        ui.add_space(4.0);
                        let (mode_lbl, mode_col) = overdrive_short_label(overdrive_profile);
                        let _ = status_dot_pill(ui, mode_col, mode_lbl, spec.font_scale)
                            .on_hover_text(
                                "Active Audio Overdrive mode (switch from Home or Audio Studio)",
                            );
                    }
                });
            });
        });

    // Settings gear popover (SSOT for Zoom, Mica Alt, Start Minimized)
    if settings.settings_open {
        let screen = ctx.screen_rect();
        let pop_w = 270.0_f32.min((screen.width() - 24.0).max(210.0));
        let pop_pos = Pos2::new((screen.max.x - pop_w - 14.0).max(12.0), 52.0);
        egui::Area::new(Id::new("settings_gear_popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(pop_pos)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(StudioTheme::BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(StudioTheme::PANEL_RADIUS))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(pop_w - 24.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Console Settings")
                                    .font(font_card_title(spec.font_scale))
                                    .color(StudioTheme::TEXT_PRIMARY)
                                    .strong(),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .button(egui_phosphor::regular::X)
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        settings.settings_open = false;
                                    }
                                },
                            );
                        });
                        ui.separator();
                        ui.label(
                            egui::RichText::new("In-App UI Zoom (85% - 130%)")
                                .font(font_micro(spec.font_scale))
                                .color(StudioTheme::TEXT_SECONDARY),
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for (z, lbl) in [
                                (0.85_f32, "85%"),
                                (1.00, "100%"),
                                (1.15, "115%"),
                                (1.30, "130%"),
                            ] {
                                let active = (settings.ui_zoom - z).abs() < 0.02;
                                let b = egui::Button::new(
                                    egui::RichText::new(lbl)
                                        .font(font_mono_metric(spec.font_scale * 0.9))
                                        .color(if active {
                                            Color32::WHITE
                                        } else {
                                            StudioTheme::TEXT_SECONDARY
                                        }),
                                )
                                .fill(if active {
                                    StudioTheme::selected_fill(StudioTheme::AMBER)
                                } else {
                                    StudioTheme::BG_CONTROL
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if active {
                                        StudioTheme::AMBER
                                    } else {
                                        StudioTheme::BORDER_HAIRLINE
                                    },
                                ));
                                if ui
                                    .add(b)
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    settings.ui_zoom = z;
                                    actions.push(ShellAction::SetZoom(z));
                                }
                            }
                        });
                        ui.add_space(8.0);
                        let prev_mica = settings.mica_alt;
                        let _ = pill_toggle(
                            ui,
                            Id::new("set_mica_alt"),
                            &mut settings.mica_alt,
                            "Mica Alt Window Chrome",
                            StudioTheme::AMBER,
                            spec.font_scale,
                        );
                        if settings.mica_alt != prev_mica {
                            actions.push(ShellAction::SetMicaAlt(settings.mica_alt));
                        }
                        ui.add_space(6.0);
                        let prev_auto = settings.auto_start;
                        let _ = pill_toggle(
                            ui,
                            Id::new("set_auto_start"),
                            &mut settings.auto_start,
                            "Auto-Start with Windows",
                            StudioTheme::EMERALD,
                            spec.font_scale,
                        );
                        if settings.auto_start != prev_auto {
                            actions.push(ShellAction::SetAutoStart(settings.auto_start));
                        }
                        ui.add_space(6.0);
                        let _ = pill_toggle(
                            ui,
                            Id::new("set_start_min"),
                            &mut settings.start_minimized,
                            "Start Minimized to Tray",
                            StudioTheme::SKY,
                            spec.font_scale,
                        );
                        if is_compact {
                            ui.add_space(6.0);
                            ui.separator();
                            meta_badge(
                                ui,
                                "VANGUARD-SAFE · 0 .SYS",
                                BadgeTone::VanguardSafe,
                                spec.font_scale,
                            );
                        }
                    });
            });
    }

    // Transport / Write-Lock info popover
    if settings.transport_popover_open {
        let pop_pos = Pos2::new(spec.sidebar_width + 18.0, 52.0);
        egui::Area::new(Id::new("transport_info_popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(pop_pos)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(StudioTheme::BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(StudioTheme::PANEL_RADIUS))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(300.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("HP208 Transport & Firmware Lock")
                                    .font(font_card_title(spec.font_scale))
                                    .color(StudioTheme::TEXT_PRIMARY)
                                    .strong(),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .button(egui_phosphor::regular::X)
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        settings.transport_popover_open = false;
                                    }
                                },
                            );
                        });
                        ui.separator();
                        ui.label(
                            egui::RichText::new(format!("Active Transport: {:?}", headphone.link))
                                .font(font_mono_metric(spec.font_scale * 0.92))
                                .color(StudioTheme::TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "Verified Write Opcodes: {verified_write_opcodes}"
                            ))
                            .font(font_mono_metric(spec.font_scale * 0.92))
                            .color(if verified_write_opcodes > 0 {
                                StudioTheme::EMERALD
                            } else {
                                StudioTheme::AMBER
                            }),
                        );
                        if verified_write_opcodes == 0 {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(
                                    "Firmware writes stay locked until confirmed via Android UgreenAudio btsnoop_hci.log -> max5s-svc decode-btsnoop.",
                                )
                                .font(font_micro(spec.font_scale))
                                .color(StudioTheme::TEXT_SECONDARY),
                            );
                        }
                    });
            });
    }

    actions
}

/// Slim `26 pt` footer with zero raw error text and zero sidebar collision.
pub fn paint_footer(
    ctx: &egui::Context,
    spec: ResponsiveSpec,
    verified_write_opcodes: usize,
    apo_heartbeat: u64,
    service_online: bool,
    settings: &mut ShellSettings,
) -> Option<ShellAction> {
    let mut action = None;

    egui::TopBottomPanel::bottom("studio_footer")
        .exact_height(26.0)
        .frame(
            egui::Frame::new()
                .fill(StudioTheme::BG_CHROME)
                .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE))
                .inner_margin(egui::Margin::symmetric(14, 3)),
        )
        .show(ctx, |ui| {
            let narrow = ui.available_width() < 560.0;
            ui.horizontal_centered(|ui| {
                let (pill_col, pill_txt) = if !service_online {
                    (
                        StudioTheme::ROSE,
                        if narrow {
                            "Svc Offline"
                        } else {
                            "Max5sStudioSvc Offline"
                        },
                    )
                } else if verified_write_opcodes > 0 {
                    (StudioTheme::EMERALD, "Auto-LDAC Armed")
                } else {
                    (
                        StudioTheme::AMBER,
                        if narrow {
                            "Write-Locked"
                        } else {
                            "Write Lock Active (0 Verified Opcodes)"
                        },
                    )
                };
                if status_dot_pill(ui, pill_col, pill_txt, spec.font_scale * 0.92)
                    .on_hover_text("Click to inspect Activity Log")
                    .clicked()
                {
                    action = Some(ShellAction::ToggleLogDrawer);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !narrow {
                        ui.label(
                            egui::RichText::new("glow iGPU · 0 Hz Idle")
                                .font(font_micro(spec.font_scale))
                                .color(StudioTheme::TEXT_MUTED),
                        );
                        ui.separator();
                    }
                    let hb_txt = settings.footer_hb_cache.format_if_changed(
                        apo_heartbeat,
                        apo_heartbeat,
                        || format!("APO HB: {apo_heartbeat}"),
                    );
                    ui.label(
                        egui::RichText::new(hb_txt)
                            .font(font_mono_metric(spec.font_scale * 0.88))
                            .color(if apo_heartbeat > 0 {
                                StudioTheme::EMERALD
                            } else {
                                StudioTheme::TEXT_SECONDARY
                            }),
                    );
                });
            });
        });

    action
}
