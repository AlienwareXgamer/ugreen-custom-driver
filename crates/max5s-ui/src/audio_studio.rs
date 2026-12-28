use crate::hero_visuals::max5s_hero_headphone_visual;
use crate::layout::{
    ResponsiveSpec, ResponsiveTier, clipped_region, grid_2x2, responsive_body, sample_bode_curve,
    split_cols_array, split_rows_array,
};
use crate::theme::{
    BadgeTone, MetricTextCache, ModeAccent, StudioTheme, font_body, font_hero_kpi, font_micro,
    font_mono_metric,
};
use crate::tuf_v6::{
    filled_slider_row, meta_badge, obsidian_panel, operating_mode_tile, pill_toggle,
    section_header, segmented_bar, underlined_subtabs, vertical_stereo_meter, well_frame,
};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Mesh, Pos2, Rect, Sense, Shape, Stroke, Vec2,
};
use max5s_dsp::autoeq::parse_autoeq_txt;
use max5s_dsp::bs2b::Bs2bPreset;
use max5s_dsp::peq::{MAX_BANDS, compute_auto_preamp_db};
use max5s_dsp::presets::CompareSlot;
use max5s_dsp::svf::{BandParams, FilterKind};
use max5s_ipc::{
    AudioAutomationConfig, HeadphoneCommand, HostEqConfig, OverdriveProfile, OverdriveTelemetry,
};
use max5s_proto::state::{
    AncMode, HeadphoneState, ONBOARD_EQ_BANDS_HZ, TransportLink, VoicePromptMode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioSubTab {
    EqStudioRack,
    HeadphoneOverdrive,
    CalibrationDiag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqViewMode {
    Graphic10,
    Parametric16,
}

pub const GRAPHIC_10_FREQS_HZ: [f64; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

const GRAPHIC_10_LABELS: [&str; 10] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

const BAND_NUMBER_LABELS: [&str; MAX_BANDS] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

const BODE_DB_TICKS: [(f32, &str); 5] = [
    (-12.0, "-12"),
    (-6.0, "-6"),
    (0.0, "0"),
    (6.0, "+6"),
    (12.0, "+12"),
];

const ONBOARD_BAND_LABELS: [&str; 8] = [
    "65Hz", "250Hz", "500Hz", "1kHz", "2kHz", "4kHz", "8kHz", "16kHz",
];

#[derive(Debug, Clone, Default)]
pub struct AudioStudioTextCache {
    pub usbc_ribbon: MetricTextCache,
    pub battery: MetricTextCache,
    pub apo_badge: MetricTextCache,
    pub auto_preamp: MetricTextCache,
    pub fader_gains: [MetricTextCache; 10],
    pub loudness_shelves: MetricTextCache,
    pub usbc_od: MetricTextCache,
    pub clip_badge: MetricTextCache,
    pub loopback_dev: MetricTextCache,
    pub loopback_meta: MetricTextCache,
}

const BUTTON_ACTIONS: &[(u8, &str)] = &[
    (0, "Play / Pause"),
    (1, "Next Track"),
    (2, "Previous Track"),
    (3, "Cycle ANC Mode"),
    (4, "Voice Assistant"),
    (5, "Toggle Game Mode"),
];

pub struct AudioStudioState {
    pub subtab: AudioSubTab,
    pub eq_mode: EqViewMode,
    pub slot_a: [BandParams; MAX_BANDS],
    pub slot_b: [BandParams; MAX_BANDS],
    pub compare_slot: CompareSlot,
    pub active_preset_name: String,
    pub selected_band: usize,
    pub bs2b: Bs2bPreset,
    pub loudness_enabled: bool,
    pub loudness_ref_vol: f32,
    pub trim_l_db: f32,
    pub trim_r_db: f32,
    pub device_profile: String,
    pub onboard_draft_db: [i8; 8],
    pub drive_draft_db: f32,
    pub autoeq_paste: String,
    pub button_left_action: u8,
    pub button_right_action: u8,
    pub loopback_points: Vec<(f64, f64)>,
    pub loopback_max_err_db: Option<f64>,
    pub loopback_passed: Option<bool>,
    pub loopback_limiter_pumping: bool,
    pub loopback_nan_faults: u64,
    pub show_loopback_overlay: bool,
    pub text_cache: AudioStudioTextCache,
}

impl Default for AudioStudioState {
    fn default() -> Self {
        Self {
            subtab: AudioSubTab::EqStudioRack,
            eq_mode: EqViewMode::Parametric16,
            slot_a: preset_reference_flat(),
            slot_b: preset_harman_2018(),
            compare_slot: CompareSlot::ProfileA,
            active_preset_name: "Reference Flat".to_string(),
            selected_band: 0,
            bs2b: Bs2bPreset::Off,
            loudness_enabled: false,
            loudness_ref_vol: 0.75,
            trim_l_db: 0.0,
            trim_r_db: 0.0,
            device_profile: "UGREEN Studio Max5s (HP208)".to_string(),
            onboard_draft_db: [0; 8],
            drive_draft_db: 0.0,
            autoeq_paste: String::new(),
            button_left_action: 3,
            button_right_action: 0,
            loopback_points: Vec::new(),
            loopback_max_err_db: None,
            loopback_passed: None,
            loopback_limiter_pumping: false,
            loopback_nan_faults: 0,
            show_loopback_overlay: true,
            text_cache: AudioStudioTextCache::default(),
        }
    }
}

impl AudioStudioState {
    pub fn active_bands(&self) -> &[BandParams; MAX_BANDS] {
        match self.compare_slot {
            CompareSlot::ProfileA | CompareSlot::Bypass => &self.slot_a,
            CompareSlot::ProfileB => &self.slot_b,
        }
    }

    pub fn active_bands_mut(&mut self) -> &mut [BandParams; MAX_BANDS] {
        match self.compare_slot {
            CompareSlot::ProfileB => &mut self.slot_b,
            CompareSlot::ProfileA | CompareSlot::Bypass => &mut self.slot_a,
        }
    }

    pub fn sync_from_host_eq(&mut self, cfg: &HostEqConfig) {
        self.bs2b = cfg.bs2b;
        self.loudness_enabled = cfg.loudness_enabled;
        self.loudness_ref_vol = cfg.loudness_ref_vol;
        self.trim_l_db = cfg.trim_l_db;
        self.trim_r_db = cfg.trim_r_db;
        if !cfg.enabled {
            self.compare_slot = CompareSlot::Bypass;
        } else if cfg.bands.iter().any(|b| b.enabled) {
            *self.active_bands_mut() = cfg.bands;
        }
    }

    pub fn to_host_eq_config(&self) -> HostEqConfig {
        let enabled = self.compare_slot != CompareSlot::Bypass;
        HostEqConfig {
            enabled,
            bands: *self.active_bands(),
            manual_preamp_db: None,
            bs2b: self.bs2b,
            loudness_enabled: self.loudness_enabled,
            loudness_ref_vol: self.loudness_ref_vol,
            trim_l_db: self.trim_l_db,
            trim_r_db: self.trim_r_db,
        }
    }

    pub fn apply_builtin_preset(&mut self, name: &str, bands: [BandParams; MAX_BANDS]) {
        if self.compare_slot == CompareSlot::Bypass {
            self.compare_slot = CompareSlot::ProfileA;
        }
        *self.active_bands_mut() = bands;
        self.active_preset_name = name.to_string();
    }

    /// Parses stdout from `max5s-svc.exe audio-calibrate` into structured calibration points & pass status.
    pub fn parse_calibration_output(&mut self, raw: &str) {
        let mut pts = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if let Some(hz_pos) = trimmed.find(" Hz |") {
                let freq_str = trimmed[..hz_pos].trim();
                if let Ok(freq) = freq_str.parse::<f64>()
                    && let Some(meas_idx) = trimmed.find("measured=")
                {
                    let rest = &trimmed[meas_idx + "measured=".len()..];
                    if let Some(db_pos) = rest.find(" dB")
                        && let Ok(meas_db) = rest[..db_pos].trim().parse::<f64>()
                    {
                        pts.push((freq, meas_db));
                    }
                }
            }
            if let Some(idx) = trimmed.find("Max |err|:") {
                let rest = &trimmed[idx + "Max |err|:".len()..];
                if let Some(db_pos) = rest.find(" dB")
                    && let Ok(val) = rest[..db_pos].trim().parse::<f64>()
                {
                    self.loopback_max_err_db = Some(val);
                }
            }
            if let Some(idx) = trimmed.find("Limiter Pumping:") {
                let rest = &trimmed[idx + "Limiter Pumping:".len()..];
                self.loopback_limiter_pumping = rest.trim_start().starts_with("true");
            }
            if let Some(idx) = trimmed.find("NaN Faults:") {
                let rest = &trimmed[idx + "NaN Faults:".len()..];
                if let Some(tok) = rest.split_whitespace().next()
                    && let Ok(cnt) = tok.parse::<u64>()
                {
                    self.loopback_nan_faults = cnt;
                }
            }
            if trimmed.contains("Result: PASS") {
                self.loopback_passed = Some(true);
            } else if trimmed.contains("Result: FAIL") {
                self.loopback_passed = Some(false);
            }
        }
        if !pts.is_empty() {
            self.loopback_points = pts;
        }
    }
}

pub enum AudioStudioAction {
    ApplyHostEq(Box<HostEqConfig>),
    SelectOverdrive(OverdriveProfile),
    SetAcousticDrive(f32),
    SendBtCommand(&'static str, HeadphoneCommand),
    SetHfpStereoLock(bool),
    SetAutomation(AudioAutomationConfig),
    RestoreAudioScoped,
    RunSvcCli(&'static str, Vec<&'static str>),
    LaunchWprLdac,
    ImportAutoEqText(String),
}

pub struct AudioStudioContext<'a> {
    pub telemetry_rev: u64,
    pub headphone: &'a HeadphoneState,
    pub overdrive: &'a OverdriveTelemetry,
    pub automation: &'a AudioAutomationConfig,
    pub hfp_locked_stereo: bool,
    pub apo_bound: bool,
    pub apo_heartbeat: u64,
    pub verified_write_opcodes: usize,
    pub in_match_mode: bool,
    pub diag_output: &'a str,
}

pub fn preset_reference_flat() -> [BandParams; MAX_BANDS] {
    let mut bands = [BandParams::default(); MAX_BANDS];
    for (idx, &freq) in GRAPHIC_10_FREQS_HZ.iter().enumerate() {
        bands[idx] = BandParams {
            enabled: false,
            kind: FilterKind::Peak,
            freq_hz: freq,
            gain_db: 0.0,
            q: 1.414,
        };
    }
    bands
}

pub fn preset_harman_2018() -> [BandParams; MAX_BANDS] {
    let mut bands = preset_reference_flat();
    bands[0] = BandParams {
        enabled: true,
        kind: FilterKind::LowShelf,
        freq_hz: 105.0,
        gain_db: 4.5,
        q: 0.71,
    };
    bands[4] = BandParams {
        enabled: true,
        kind: FilterKind::Peak,
        freq_hz: 520.0,
        gain_db: -1.5,
        q: 1.1,
    };
    bands[6] = BandParams {
        enabled: true,
        kind: FilterKind::Peak,
        freq_hz: 2850.0,
        gain_db: 2.8,
        q: 1.3,
    };
    bands[8] = BandParams {
        enabled: true,
        kind: FilterKind::HighShelf,
        freq_hz: 9500.0,
        gain_db: -1.2,
        q: 0.71,
    };
    bands
}

pub fn preset_valorant_hrtf_safe() -> [BandParams; MAX_BANDS] {
    let mut bands = preset_reference_flat();
    bands[1] = BandParams {
        enabled: true,
        kind: FilterKind::HighPass,
        freq_hz: 45.0,
        gain_db: 0.0,
        q: 0.707,
    };
    bands[3] = BandParams {
        enabled: true,
        kind: FilterKind::Peak,
        freq_hz: 220.0,
        gain_db: -2.0,
        q: 1.2,
    };
    bands[6] = BandParams {
        enabled: true,
        kind: FilterKind::Peak,
        freq_hz: 2400.0,
        gain_db: 2.5,
        q: 1.4,
    };
    bands[7] = BandParams {
        enabled: true,
        kind: FilterKind::Peak,
        freq_hz: 4500.0,
        gain_db: 1.8,
        q: 1.6,
    };
    bands
}

pub fn preset_10band_graphic_seed() -> [BandParams; MAX_BANDS] {
    let mut bands = [BandParams::default(); MAX_BANDS];
    for (idx, &freq) in GRAPHIC_10_FREQS_HZ.iter().enumerate() {
        bands[idx] = BandParams {
            enabled: true,
            kind: FilterKind::Peak,
            freq_hz: freq,
            gain_db: 0.0,
            q: 1.414,
        };
    }
    bands
}

pub fn paint_audio_studio(
    ui: &mut egui::Ui,
    spec: ResponsiveSpec,
    st: &mut AudioStudioState,
    data: &AudioStudioContext<'_>,
) -> Vec<AudioStudioAction> {
    let mut actions = Vec::new();
    let accent = match data.overdrive.profile {
        OverdriveProfile::OffStock => ModeAccent::Balanced.color(),
        OverdriveProfile::HiRes990k => ModeAccent::HiResLdac.color(),
        OverdriveProfile::LowLatencyGaming => ModeAccent::GamingOverdrive.color(),
    };

    let min_h = match (st.subtab, spec.tier) {
        (AudioSubTab::EqStudioRack, ResponsiveTier::Compact) => 820.0,
        (AudioSubTab::EqStudioRack, _) => 560.0,
        (_, ResponsiveTier::Compact) => 860.0,
        _ => 560.0,
    };

    responsive_body(ui, min_h, spec, |ui, area| {
        let ribbon_h = if matches!(spec.tier, ResponsiveTier::Compact) || area.width() < 740.0 {
            92.0
        } else {
            62.0
        };
        let tabs_h = 30.0_f32;
        let ribbon_r = Rect::from_min_size(area.min, Vec2::new(area.width(), ribbon_h));
        let tabs_r = Rect::from_min_size(
            Pos2::new(area.min.x, ribbon_r.max.y + 8.0),
            Vec2::new(area.width(), tabs_h),
        );
        let body_r = Rect::from_min_max(Pos2::new(area.min.x, tabs_r.max.y + 8.0), area.max);

        paint_telemetry_ribbon(ui, ribbon_r, spec, st, data, accent, &mut actions);

        let _ = clipped_region(ui, tabs_r, |ui| {
            if let Some(next) = underlined_subtabs(
                ui,
                Id::new("audio_studio_subtabs"),
                st.subtab,
                &[
                    ("EQ & Studio Rack", AudioSubTab::EqStudioRack),
                    ("Headphone & Overdrive", AudioSubTab::HeadphoneOverdrive),
                    ("Calibration & Diagnostics", AudioSubTab::CalibrationDiag),
                ],
                accent,
                spec.font_scale,
            ) {
                st.subtab = next;
            }
        });

        match st.subtab {
            AudioSubTab::EqStudioRack => {
                paint_eq_studio_rack(ui, body_r, spec, st, data, accent, &mut actions);
            }
            AudioSubTab::HeadphoneOverdrive => {
                paint_headphone_overdrive(ui, body_r, spec, st, data, &mut actions);
            }
            AudioSubTab::CalibrationDiag => {
                paint_calibration_diag(ui, body_r, spec, st, data, &mut actions);
            }
        }
    });

    actions
}

#[allow(clippy::too_many_arguments)]
fn paint_telemetry_ribbon(
    ui: &mut egui::Ui,
    rect: Rect,
    spec: ResponsiveSpec,
    st: &mut AudioStudioState,
    data: &AudioStudioContext<'_>,
    accent: Color32,
    actions: &mut Vec<AudioStudioAction>,
) {
    let _ = obsidian_panel(ui, rect, |ui| {
        let inner = ui.available_rect_before_wrap();
        let two_rows = rect.height() >= 82.0 || inner.width() < 700.0;
        if two_rows {
            let rows = split_rows_array(inner, [0.50, 0.50], 4.0);
            let _ = clipped_region(ui, rows[0], |ui| {
                ui.horizontal_centered(|ui| {
                    paint_ribbon_left_status(ui, spec, st, data);
                });
            });
            let _ = clipped_region(ui, rows[1], |ui| {
                ui.horizontal_centered(|ui| {
                    paint_ribbon_right_controls(ui, spec, st, accent, actions);
                });
            });
        } else {
            ui.horizontal_centered(|ui| {
                paint_ribbon_left_status(ui, spec, st, data);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    paint_ribbon_right_controls(ui, spec, st, accent, actions);
                });
            });
        }
    });
}

fn paint_ribbon_left_status(
    ui: &mut egui::Ui,
    spec: ResponsiveSpec,
    st: &mut AudioStudioState,
    data: &AudioStudioContext<'_>,
) {
    let (icon_r, _) = ui.allocate_exact_size(Vec2::new(34.0, 34.0), Sense::hover());
    let anc_lvl = match data.headphone.anc_mode {
        AncMode::Manual(l) => Some(l),
        _ => None,
    };
    max5s_hero_headphone_visual(
        ui,
        icon_r,
        anc_lvl,
        data.headphone.ldac_enabled,
        data.overdrive.profile != OverdriveProfile::OffStock,
    );

    egui::ComboBox::from_id_salt("studio_device_profile")
        .selected_text(&st.device_profile)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                &mut st.device_profile,
                "UGREEN Studio Max5s (HP208)".to_string(),
                "UGREEN Studio Max5s (HP208)",
            );
            ui.selectable_value(
                &mut st.device_profile,
                "UGREEN HiTune Max5c (HP203)".to_string(),
                "UGREEN HiTune Max5c (HP203)",
            );
        });

    match data.headphone.link {
        TransportLink::Bluetooth if data.headphone.ldac_enabled => {
            meta_badge(ui, "LDAC 990K · 3-DH5", BadgeTone::Ack, spec.font_scale);
        }
        TransportLink::Bluetooth => {
            meta_badge(ui, "BT SBC FALLBACK", BadgeTone::Active, spec.font_scale);
        }
        TransportLink::BluetoothLeAudio => {
            meta_badge(ui, "LE AUDIO LC3", BadgeTone::Instant, spec.font_scale);
        }
        TransportLink::UsbC => {
            let ms_bits = data
                .overdrive
                .usb_buffer_ms
                .map(|m| u64::from(m.to_bits()))
                .unwrap_or(u64::MAX);
            let lbl =
                st.text_cache
                    .usbc_ribbon
                    .format_if_changed(data.telemetry_rev, ms_bits, || {
                        data.overdrive
                            .usb_buffer_ms
                            .map(|m| format!("USB-C · {m:.1} MS"))
                            .unwrap_or_else(|| "USB-C LOSSLESS".to_string())
                    });
            meta_badge(ui, lbl, BadgeTone::Ack, spec.font_scale);
        }
        TransportLink::Disconnected => {
            meta_badge(ui, "OFFLINE", BadgeTone::Offline, spec.font_scale);
        }
    }

    if let Some(bat) = data.headphone.battery_percent {
        let bat_str =
            st.text_cache
                .battery
                .format_if_changed(data.telemetry_rev, u64::from(bat), || format!("{bat}%"));
        ui.label(
            egui::RichText::new(bat_str)
                .font(font_mono_metric(spec.font_scale * 0.92))
                .color(StudioTheme::EMERALD),
        );
    }

    let apo_bits = (data.apo_heartbeat << 1) | u64::from(data.apo_bound);
    let apo_lbl = st
        .text_cache
        .apo_badge
        .format_if_changed(data.telemetry_rev, apo_bits, || {
            if data.apo_bound {
                format!("APO BOUND · HB {}", data.apo_heartbeat)
            } else {
                format!("APO UNBOUND · HB {}", data.apo_heartbeat)
            }
        });
    meta_badge(
        ui,
        apo_lbl,
        if data.apo_bound && data.apo_heartbeat > 0 {
            BadgeTone::Ack
        } else if data.apo_bound {
            BadgeTone::Instant
        } else {
            BadgeTone::Offline
        },
        spec.font_scale,
    );
}

fn paint_ribbon_right_controls(
    ui: &mut egui::Ui,
    spec: ResponsiveSpec,
    st: &mut AudioStudioState,
    accent: Color32,
    actions: &mut Vec<AudioStudioAction>,
) {
    if ui
        .button("Restore Audio")
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Reset Host PEQ, BS2B, Loudness, Trim & Overdrive to Off/Flat")
        .clicked()
    {
        st.apply_builtin_preset("Reference Flat", preset_reference_flat());
        st.bs2b = Bs2bPreset::Off;
        st.loudness_enabled = false;
        st.trim_l_db = 0.0;
        st.trim_r_db = 0.0;
        actions.push(AudioStudioAction::RestoreAudioScoped);
    }

    ui.allocate_ui(Vec2::new(205.0, 28.0), |ui| {
        if let Some(next_slot) = segmented_bar(
            ui,
            Id::new("ribbon_ab_compare"),
            st.compare_slot,
            &[
                ("Profile A", CompareSlot::ProfileA),
                ("Profile B", CompareSlot::ProfileB),
                ("Bypass", CompareSlot::Bypass),
            ],
            accent,
            spec.font_scale,
        ) {
            st.compare_slot = next_slot;
            actions.push(AudioStudioAction::ApplyHostEq(Box::new(
                st.to_host_eq_config(),
            )));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_eq_studio_rack(
    ui: &mut egui::Ui,
    area: Rect,
    spec: ResponsiveSpec,
    st: &mut AudioStudioState,
    data: &AudioStudioContext<'_>,
    accent: Color32,
    actions: &mut Vec<AudioStudioAction>,
) {
    let rack_h = if matches!(spec.tier, ResponsiveTier::Compact) {
        118.0
    } else {
        76.0
    };
    let bottom_h = if st.eq_mode == EqViewMode::Graphic10 {
        158.0
    } else {
        122.0
    };
    let top_bar_h = 34.0;
    let bode_h =
        (area.height() - top_bar_h - bottom_h - rack_h - spec.gap * 3.0).clamp(155.0, 310.0);

    let bar_r = Rect::from_min_size(area.min, Vec2::new(area.width(), top_bar_h));
    let bode_r = Rect::from_min_size(
        Pos2::new(area.min.x, bar_r.max.y + spec.gap),
        Vec2::new(area.width(), bode_h),
    );
    let bottom_r = Rect::from_min_size(
        Pos2::new(area.min.x, bode_r.max.y + spec.gap),
        Vec2::new(area.width(), bottom_h),
    );
    let rack_r = Rect::from_min_size(
        Pos2::new(area.min.x, bottom_r.max.y + spec.gap),
        Vec2::new(
            area.width(),
            (area.max.y - (bottom_r.max.y + spec.gap)).max(60.0),
        ),
    );

    let auto_preamp = compute_auto_preamp_db(st.active_bands(), 48_000.0);

    // 1. Preset & Mode Bar
    let _ = clipped_region(ui, bar_r, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (label, builder) in [
                (
                    "Reference Flat",
                    preset_reference_flat as fn() -> [BandParams; MAX_BANDS],
                ),
                (
                    "Harman 2018",
                    preset_harman_2018 as fn() -> [BandParams; MAX_BANDS],
                ),
                (
                    "Valorant HRTF-Safe",
                    preset_valorant_hrtf_safe as fn() -> [BandParams; MAX_BANDS],
                ),
            ] {
                let active = st.active_preset_name == label;
                let b = egui::Button::new(
                    egui::RichText::new(label)
                        .font(font_body(spec.font_scale))
                        .color(if active {
                            Color32::WHITE
                        } else {
                            StudioTheme::TEXT_SECONDARY
                        }),
                )
                .fill(if active {
                    StudioTheme::selected_fill(accent)
                } else {
                    StudioTheme::BG_CONTROL
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if active {
                        accent
                    } else {
                        StudioTheme::BORDER_HAIRLINE
                    },
                ));
                if ui
                    .add(b)
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    st.apply_builtin_preset(label, builder());
                }
            }

            ui.allocate_ui(Vec2::new(195.0, 28.0), |ui| {
                if let Some(m) = segmented_bar(
                    ui,
                    Id::new("eq_mode_seg"),
                    st.eq_mode,
                    &[
                        ("Graphic 10", EqViewMode::Graphic10),
                        ("Parametric 16", EqViewMode::Parametric16),
                    ],
                    accent,
                    spec.font_scale,
                ) {
                    st.eq_mode = m;
                    if m == EqViewMode::Graphic10 && st.active_bands().iter().all(|b| !b.enabled) {
                        *st.active_bands_mut() = preset_10band_graphic_seed();
                    }
                }
            });

            let preamp_bits = (auto_preamp * 100.0).round() as i64 as u64;
            let preamp_txt =
                st.text_cache
                    .auto_preamp
                    .format_if_changed(preamp_bits, preamp_bits, || {
                        format!("Auto-Preamp: {auto_preamp:+.2} dB")
                    });
            ui.label(
                egui::RichText::new(preamp_txt)
                    .font(font_mono_metric(spec.font_scale * 0.92))
                    .color(StudioTheme::SKY),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let apply_btn = egui::Button::new(
                    egui::RichText::new("Apply EQ")
                        .font(font_body(spec.font_scale))
                        .color(StudioTheme::BG_CANVAS)
                        .strong(),
                )
                .fill(StudioTheme::AMBER)
                .stroke(Stroke::new(1.0_f32, StudioTheme::AMBER_BRIGHT));
                if ui
                    .add(apply_btn)
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Push Host 16-Band PEQ + Studio Rack live into EFX sAPO Seqlock")
                    .clicked()
                {
                    actions.push(AudioStudioAction::ApplyHostEq(Box::new(
                        st.to_host_eq_config(),
                    )));
                }
            });
        });
    });

    // 2. Hero Interactive Logarithmic Bode Canvas
    paint_interactive_bode_canvas(ui, bode_r, st, spec.font_scale);

    // 3. Bottom Bank (10-Band Faders or Band Inspector + AutoEQ Import | Vertical Stereo Peak Meter)
    let meter_w = 84.0_f32;
    let left_w = (bottom_r.width() - meter_w - spec.gap).max(160.0);
    let left_bank = Rect::from_min_size(bottom_r.min, Vec2::new(left_w, bottom_r.height()));
    let meter_bank = Rect::from_min_size(
        Pos2::new(left_bank.max.x + spec.gap, bottom_r.min.y),
        Vec2::new(meter_w, bottom_r.height()),
    );

    let _ = obsidian_panel(ui, left_bank, |ui| {
        if st.eq_mode == EqViewMode::Graphic10 {
            paint_10band_vertical_faders(ui, st, accent, spec.font_scale);
        } else {
            paint_parametric_inspector_and_import(ui, st, spec.font_scale, actions);
        }
    });

    let peak_l_lin = if data.overdrive.peak_l_dbfs > -95.0 {
        10.0_f32.powf(data.overdrive.peak_l_dbfs / 20.0)
    } else {
        0.0
    };
    let peak_r_lin = if data.overdrive.peak_r_dbfs > -95.0 {
        10.0_f32.powf(data.overdrive.peak_r_dbfs / 20.0)
    } else {
        0.0
    };
    vertical_stereo_meter(
        ui,
        meter_bank,
        peak_l_lin,
        peak_r_lin,
        data.overdrive.clipper_hits,
        st.loopback_nan_faults,
        spec.font_scale,
    );

    // 4. Compact Studio Rack Strip (BS2B Crossfeed, Dynamic Loudness, L/R Balance Trim)
    paint_studio_rack_strip(ui, rack_r, spec, st, data, accent, actions);
}

fn paint_interactive_bode_canvas(
    ui: &mut egui::Ui,
    rect: Rect,
    st: &mut AudioStudioState,
    font_scale: f32,
) {
    if rect.width() < 40.0 || rect.height() < 60.0 {
        return;
    }
    well_frame(ui, rect);
    let plot = rect.shrink2(Vec2::new(34.0, 18.0));
    if plot.width() < 20.0 || plot.height() < 20.0 {
        return;
    }

    let f_min = 20.0_f64;
    let f_max = 20_000.0_f64;
    let log_span = (f_max / f_min).ln();
    let max_db = 18.0_f64;

    let painter = ui.painter_at(rect);

    // Frequency grid & labels
    for &(hz, lbl) in &[
        (30.0_f64, "30"),
        (60.0, "60"),
        (125.0, "125"),
        (250.0, "250"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (4000.0, "4k"),
        (8000.0, "8k"),
        (16000.0, "16k"),
    ] {
        let t = ((hz / f_min).ln() / log_span) as f32;
        let x = plot.min.x + t * plot.width();
        painter.line_segment(
            [Pos2::new(x, plot.min.y), Pos2::new(x, plot.max.y)],
            Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE),
        );
        painter.text(
            Pos2::new(x, plot.max.y + 8.0),
            Align2::CENTER_CENTER,
            lbl,
            font_micro(font_scale * 0.9),
            StudioTheme::TEXT_MUTED,
        );
    }

    // Horizontal dB grid & 0 dB center axis (zero-alloc static labels)
    for (db, lbl) in BODE_DB_TICKS {
        let y_norm = ((max_db as f32) - db) / ((max_db * 2.0) as f32);
        let y = plot.min.y + y_norm * plot.height();
        let col = if db.abs() < 0.01 {
            StudioTheme::BORDER_STRONG
        } else {
            StudioTheme::BORDER_HAIRLINE
        };
        painter.line_segment(
            [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
            Stroke::new(1.0_f32, col),
        );
        painter.text(
            Pos2::new(plot.min.x - 4.0, y),
            Align2::RIGHT_CENTER,
            lbl,
            font_micro(font_scale * 0.9),
            StudioTheme::TEXT_MUTED,
        );
    }

    // Stack-allocated 128-point curve with dual amber boost / sky cut translucent `egui::Mesh` shading
    let bypass = st.compare_slot == CompareSlot::Bypass;
    const PTS: usize = 128;
    let dbs = sample_bode_curve::<PTS>(st.active_bands(), 48_000.0, bypass);
    let zero_y = plot.center().y;
    let mut curve_pts = [Pos2::ZERO; PTS];
    for (idx, pt) in curve_pts.iter_mut().enumerate() {
        let t = (idx as f32) / ((PTS - 1) as f32);
        let x = plot.min.x + t * plot.width();
        let db = dbs[idx].clamp(-(max_db as f32), max_db as f32);
        let y_norm = ((max_db as f32) - db) / ((max_db * 2.0) as f32);
        *pt = Pos2::new(x, plot.min.y + y_norm * plot.height());
    }

    if !bypass {
        let mut boost_mesh = Mesh::default();
        let mut cut_mesh = Mesh::default();
        let amber_fill = StudioTheme::with_alpha(StudioTheme::AMBER, 44);
        let sky_fill = StudioTheme::with_alpha(StudioTheme::SKY, 40);

        for pair in curve_pts.windows(2) {
            let p0 = pair[0];
            let p1 = pair[1];
            let mid_y = 0.5 * (p0.y + p1.y);
            if mid_y < zero_y {
                let y0 = p0.y.min(zero_y);
                let y1 = p1.y.min(zero_y);
                let b = boost_mesh.vertices.len() as u32;
                boost_mesh.colored_vertex(Pos2::new(p0.x, y0), amber_fill);
                boost_mesh.colored_vertex(Pos2::new(p1.x, y1), amber_fill);
                boost_mesh.colored_vertex(Pos2::new(p1.x, zero_y), Color32::TRANSPARENT);
                boost_mesh.colored_vertex(Pos2::new(p0.x, zero_y), Color32::TRANSPARENT);
                boost_mesh.add_triangle(b, b + 1, b + 2);
                boost_mesh.add_triangle(b, b + 2, b + 3);
            } else if mid_y > zero_y {
                let y0 = p0.y.max(zero_y);
                let y1 = p1.y.max(zero_y);
                let b = cut_mesh.vertices.len() as u32;
                cut_mesh.colored_vertex(Pos2::new(p0.x, zero_y), Color32::TRANSPARENT);
                cut_mesh.colored_vertex(Pos2::new(p1.x, zero_y), Color32::TRANSPARENT);
                cut_mesh.colored_vertex(Pos2::new(p1.x, y1), sky_fill);
                cut_mesh.colored_vertex(Pos2::new(p0.x, y0), sky_fill);
                cut_mesh.add_triangle(b, b + 1, b + 2);
                cut_mesh.add_triangle(b, b + 2, b + 3);
            }
        }
        painter.add(Shape::mesh(boost_mesh));
        painter.add(Shape::mesh(cut_mesh));
    }

    let trace_col = if bypass {
        StudioTheme::TEXT_MUTED
    } else {
        StudioTheme::AMBER_BRIGHT
    };
    for pair in curve_pts.windows(2) {
        painter.line_segment([pair[0], pair[1]], Stroke::new(2.0_f32, trace_col));
    }

    // Optional Loopback measured overlay (emerald dashed segments)
    if st.show_loopback_overlay && st.loopback_points.len() >= 2 {
        let mut prev_pos: Option<Pos2> = None;
        for &(freq, meas_db) in &st.loopback_points {
            let t = ((freq.clamp(f_min, f_max) / f_min).ln() / log_span) as f32;
            let x = plot.min.x + t * plot.width();
            let y_norm = ((max_db as f32)
                - (meas_db as f32).clamp(-(max_db as f32), max_db as f32))
                / ((max_db * 2.0) as f32);
            let pos = Pos2::new(x, plot.min.y + y_norm * plot.height());
            if let Some(p) = prev_pos {
                painter.line_segment([p, pos], Stroke::new(1.5_f32, StudioTheme::EMERALD));
            }
            painter.circle_filled(pos, 2.5, StudioTheme::EMERALD);
            prev_pos = Some(pos);
        }
    }

    // Interactive numbered nodes (drag Freq/Gain, scroll Q, double-click reset 0 dB, right-click FilterKind)
    let scroll_delta = ui.input(|i| i.smooth_scroll_delta.y);
    let hover_pos = ui.input(|i| i.pointer.hover_pos());
    let selected = st.selected_band;
    let mut next_selected: Option<usize> = None;

    for (idx, &band_lbl) in BAND_NUMBER_LABELS.iter().enumerate() {
        let band = &mut st.active_bands_mut()[idx];
        if !band.enabled && idx != selected {
            continue;
        }
        let t = ((band.freq_hz.clamp(f_min, f_max) / f_min).ln() / log_span) as f32;
        let x = plot.min.x + t * plot.width();
        let y_norm = ((max_db as f32)
            - (band.gain_db as f32).clamp(-(max_db as f32), max_db as f32))
            / ((max_db * 2.0) as f32);
        let pos = Pos2::new(x, plot.min.y + y_norm * plot.height());

        let hit = Rect::from_center_size(pos, Vec2::splat(20.0));
        let resp = ui
            .allocate_rect(hit, Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Grab);

        if resp.clicked() || resp.drag_started() {
            next_selected = Some(idx);
        }
        if resp.dragged() {
            band.enabled = true;
            if let Some(p) = resp.interact_pointer_pos() {
                let tx = ((p.x - plot.min.x) / plot.width()).clamp(0.0, 1.0) as f64;
                let ty = ((p.y - plot.min.y) / plot.height()).clamp(0.0, 1.0) as f64;
                band.freq_hz = (f_min * (f_max / f_min).powf(tx)).clamp(20.0, 20_000.0);
                band.gain_db = ((1.0 - ty) * (max_db * 2.0) - max_db).clamp(-18.0, 18.0);
            }
        }
        if resp.double_clicked() {
            band.gain_db = 0.0;
        }
        if resp.secondary_clicked() {
            band.enabled = true;
            band.kind = match band.kind {
                FilterKind::Peak => FilterKind::LowShelf,
                FilterKind::LowShelf => FilterKind::HighShelf,
                FilterKind::HighShelf => FilterKind::LowPass,
                FilterKind::LowPass => FilterKind::HighPass,
                FilterKind::HighPass | FilterKind::Bypass => FilterKind::Peak,
            };
        }
        if hover_pos.is_some_and(|p| hit.contains(p)) && scroll_delta.abs() > 0.1 {
            band.q = (band.q + (scroll_delta as f64) * 0.015).clamp(0.2, 12.0);
        }

        let is_sel = idx == selected;
        let node_col = if !band.enabled {
            StudioTheme::TEXT_MUTED
        } else if band.gain_db >= 0.0 {
            StudioTheme::AMBER
        } else {
            StudioTheme::SKY
        };
        painter.circle(
            pos,
            if is_sel { 8.5 } else { 7.0 },
            StudioTheme::BG_WELL,
            Stroke::new(if is_sel { 2.0_f32 } else { 1.4_f32 }, node_col),
        );
        painter.text(
            pos,
            Align2::CENTER_CENTER,
            band_lbl,
            font_micro(font_scale * 0.85),
            StudioTheme::TEXT_PRIMARY,
        );
    }
    if let Some(ns) = next_selected {
        st.selected_band = ns;
    }
}

fn paint_10band_vertical_faders(
    ui: &mut egui::Ui,
    st: &mut AudioStudioState,
    accent: Color32,
    font_scale: f32,
) {
    let avail = ui.available_rect_before_wrap();
    let cols = split_cols_array(avail, [1.0; 10], 4.0);
    for (idx, col) in cols.into_iter().enumerate() {
        let _ = clipped_region(ui, col, |ui| {
            let hz = GRAPHIC_10_FREQS_HZ[idx];
            let lbl = GRAPHIC_10_LABELS[idx];
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(lbl)
                        .font(font_micro(font_scale * 0.9))
                        .color(StudioTheme::TEXT_MUTED),
                );
                let gain_now = {
                    let band = &mut st.active_bands_mut()[idx];
                    let mut g = band.gain_db as f32;
                    let resp = ui.add_sized(
                        [20.0, (col.height() - 36.0).max(48.0)],
                        egui::Slider::new(&mut g, -12.0..=12.0)
                            .vertical()
                            .show_value(false),
                    );
                    if resp.changed() {
                        band.enabled = true;
                        band.freq_hz = hz;
                        band.gain_db = g as f64;
                    }
                    band.gain_db
                };
                let gain_key = (gain_now * 10.0).round() as i64 as u64;
                let gain_txt =
                    st.text_cache.fader_gains[idx]
                        .format_if_changed(gain_key, gain_key, || format!("{gain_now:+.1}"));
                ui.label(
                    egui::RichText::new(gain_txt)
                        .font(font_mono_metric(font_scale * 0.78))
                        .color(if gain_now.abs() > 0.05 {
                            accent
                        } else {
                            StudioTheme::TEXT_MUTED
                        }),
                );
            });
        });
    }
}

fn paint_parametric_inspector_and_import(
    ui: &mut egui::Ui,
    st: &mut AudioStudioState,
    font_scale: f32,
    actions: &mut Vec<AudioStudioAction>,
) {
    let sel = st.selected_band.min(MAX_BANDS - 1);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new("Band:")
                .font(font_body(font_scale))
                .color(StudioTheme::TEXT_SECONDARY),
        );
        egui::ComboBox::from_id_salt("peq_band_sel")
            .selected_text(format!("B{}", sel + 1))
            .show_ui(ui, |ui| {
                for i in 0..MAX_BANDS {
                    ui.selectable_value(&mut st.selected_band, i, format!("Band {}", i + 1));
                }
            });

        let band = &mut st.active_bands_mut()[sel];
        ui.checkbox(&mut band.enabled, "On");
        egui::ComboBox::from_id_salt("peq_kind_sel")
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
                .range(-18.0..=18.0)
                .speed(0.1)
                .suffix(" dB"),
        );
        ui.add(
            egui::DragValue::new(&mut band.q)
                .range(0.15..=18.0)
                .speed(0.05)
                .prefix("Q "),
        );
        if ui
            .button("Reset Band")
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            band.gain_db = 0.0;
            band.enabled = false;
        }
    });

    ui.add_space(6.0);
    let input_w = (ui.available_width() - 145.0).max(80.0);
    ui.horizontal(|ui| {
        ui.add_sized(
            [input_w, 26.0],
            egui::TextEdit::singleline(&mut st.autoeq_paste)
                .hint_text("Drop AutoEQ / Squiglink .txt file anywhere or paste preset lines..."),
        );
        if ui
            .button("Import .txt")
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            let parsed = parse_autoeq_txt(&st.autoeq_paste);
            *st.active_bands_mut() = parsed.bands;
            st.active_preset_name = "Custom AutoEQ".to_string();
            actions.push(AudioStudioAction::ImportAutoEqText(format!(
                "{} bands (Preamp {:.1} dB)",
                parsed.active_count, parsed.preamp_db
            )));
            actions.push(AudioStudioAction::ApplyHostEq(Box::new(
                st.to_host_eq_config(),
            )));
        }
    });
}

fn paint_studio_rack_strip(
    ui: &mut egui::Ui,
    rect: Rect,
    spec: ResponsiveSpec,
    st: &mut AudioStudioState,
    data: &AudioStudioContext<'_>,
    accent: Color32,
    actions: &mut Vec<AudioStudioAction>,
) {
    let mut changed = false;
    let _ = obsidian_panel(ui, rect, |ui| {
        let inner = ui.available_rect_before_wrap();
        let cols = if matches!(spec.tier, ResponsiveTier::Compact) {
            split_rows_array(inner, [0.34, 0.33, 0.33], 6.0)
        } else {
            split_cols_array(inner, [0.42, 0.32, 0.26], spec.gap)
        };

        // Col 0: BS2B Crossfeed
        let _ = clipped_region(ui, cols[0], |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("BS2B Crossfeed")
                        .font(font_body(spec.font_scale))
                        .color(StudioTheme::TEXT_PRIMARY)
                        .strong(),
                );
                if data.in_match_mode {
                    meta_badge(
                        ui,
                        "AUTO-BYPASSED (MATCH)",
                        BadgeTone::Active,
                        spec.font_scale,
                    );
                }
            });
            if let Some(next_b) = segmented_bar(
                ui,
                Id::new("rack_bs2b"),
                st.bs2b,
                &[
                    ("Off", Bs2bPreset::Off),
                    ("Default", Bs2bPreset::Default700Hz45dB),
                    ("Chu Moy", Bs2bPreset::ChuMoy700Hz60dB),
                    ("Jan Meier", Bs2bPreset::JanMeier650Hz95dB),
                ],
                accent,
                spec.font_scale * 0.92,
            ) {
                st.bs2b = next_b;
                changed = true;
            }
        });

        // Col 1: Dynamic Loudness
        let _ = clipped_region(ui, cols[1], |ui| {
            let prev = st.loudness_enabled;
            let _ = pill_toggle(
                ui,
                Id::new("rack_loudness"),
                &mut st.loudness_enabled,
                "Dynamic Loudness (ISO-226)",
                StudioTheme::SKY,
                spec.font_scale * 0.95,
            );
            if st.loudness_enabled != prev {
                changed = true;
            }
            ui.horizontal(|ui| {
                let mut ref_pct = st.loudness_ref_vol * 100.0;
                if ui
                    .add_sized(
                        [(cols[1].width() - 95.0).max(50.0), 18.0],
                        egui::Slider::new(&mut ref_pct, 25.0..=100.0)
                            .show_value(false)
                            .trailing_fill(true),
                    )
                    .changed()
                {
                    st.loudness_ref_vol = ref_pct / 100.0;
                    changed = true;
                }
                let (lo, hi) = st.to_host_eq_config().loudness_shelves_db();
                let shelf_bits = ((lo * 100.0).round() as u64) << 16
                    | ((hi * 100.0).round() as u64)
                    | (u64::from(st.loudness_enabled) << 40);
                let shelf_txt = st.text_cache.loudness_shelves.format_if_changed(
                    shelf_bits,
                    shelf_bits,
                    || format!("+{lo:.1}/+{hi:.1}dB"),
                );
                ui.label(
                    egui::RichText::new(shelf_txt)
                        .font(font_mono_metric(spec.font_scale * 0.85))
                        .color(StudioTheme::SKY),
                );
            });
        });

        // Col 2: L/R Channel Balance Trim
        let _ = clipped_region(ui, cols[2], |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("L/R Trim")
                        .font(font_body(spec.font_scale))
                        .color(StudioTheme::TEXT_PRIMARY)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("Center")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        st.trim_l_db = 0.0;
                        st.trim_r_db = 0.0;
                        changed = true;
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("L").font(font_micro(spec.font_scale)));
                if ui
                    .add(
                        egui::DragValue::new(&mut st.trim_l_db)
                            .range(-6.0..=6.0)
                            .speed(0.1)
                            .suffix("dB"),
                    )
                    .changed()
                {
                    changed = true;
                }
                ui.label(egui::RichText::new("R").font(font_micro(spec.font_scale)));
                if ui
                    .add(
                        egui::DragValue::new(&mut st.trim_r_db)
                            .range(-6.0..=6.0)
                            .speed(0.1)
                            .suffix("dB"),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
        });
    });

    if changed {
        actions.push(AudioStudioAction::ApplyHostEq(Box::new(
            st.to_host_eq_config(),
        )));
    }
}

fn paint_headphone_overdrive(
    ui: &mut egui::Ui,
    area: Rect,
    spec: ResponsiveSpec,
    st: &mut AudioStudioState,
    data: &AudioStudioContext<'_>,
    actions: &mut Vec<AudioStudioAction>,
) {
    let cards = if spec.two_col {
        grid_2x2(area, spec.gap)
    } else {
        split_rows_array(area, [0.27, 0.34, 0.21, 0.18], spec.gap)
    };

    // Card 0: Audio Overdrive Control Deck
    let _ = obsidian_panel(ui, cards[0], |ui| {
        section_header(ui, "Audio Overdrive Control Deck", spec.font_scale);
        ui.add_space(6.0);
        let tile_area = Rect::from_min_size(
            ui.cursor().min,
            Vec2::new(ui.available_width().max(120.0), 56.0),
        );
        ui.allocate_rect(tile_area, Sense::hover());
        let tile_cols = split_cols_array(tile_area, [1.0, 1.0, 1.0], 8.0);
        for (idx, (prof, icon, lbl, short, col)) in [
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
                "Gaming OD",
                "Game",
                ModeAccent::GamingOverdrive.color(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let active = data.overdrive.profile == prof;
            if operating_mode_tile(
                ui,
                Id::new(("od_card_mode", idx)),
                icon,
                lbl,
                short,
                active,
                col,
                tile_cols[idx],
                spec.font_scale * 0.92,
            )
            .clicked()
                && !active
            {
                actions.push(AudioStudioAction::SelectOverdrive(prof));
            }
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if data.overdrive.wifi_24ghz_risk {
                meta_badge(ui, "2.4 GHZ RISK", BadgeTone::RfRisk, spec.font_scale);
            } else {
                meta_badge(ui, "3-DH5 CLEAN", BadgeTone::RfClean, spec.font_scale);
            }
            if data.overdrive.headroom_6db_unlocked {
                meta_badge(ui, "+6 DB UNLOCKED", BadgeTone::Ack, spec.font_scale);
            }
            let ms_bits = data
                .overdrive
                .usb_buffer_ms
                .map(|m| u64::from(m.to_bits()))
                .unwrap_or(u64::MAX);
            let buf_lbl =
                st.text_cache
                    .usbc_od
                    .format_if_changed(data.telemetry_rev, ms_bits, || {
                        data.overdrive
                            .usb_buffer_ms
                            .map(|m| format!("USB-C {m:.1} MS"))
                            .unwrap_or_else(|| "BT / 10 MS".to_string())
                    });
            meta_badge(ui, buf_lbl, BadgeTone::Instant, spec.font_scale);
            let clip_lbl = st.text_cache.clip_badge.format_if_changed(
                data.telemetry_rev,
                data.overdrive.clipper_hits,
                || format!("CLIPS: {}", data.overdrive.clipper_hits),
            );
            meta_badge(
                ui,
                clip_lbl,
                if data.overdrive.clipper_hits > 0 {
                    BadgeTone::Active
                } else {
                    BadgeTone::VanguardSafe
                },
                spec.font_scale,
            );
        });

        ui.add_space(8.0);
        if filled_slider_row(
            ui,
            Id::new("od_acoustic_slider"),
            "Acoustic Overdrive Headroom",
            &mut st.drive_draft_db,
            0.0..=6.0,
            " dB",
            &[
                (0.0, "0 dB"),
                (2.0, "+2 dB"),
                (4.0, "+4 dB"),
                (6.0, "+6 dB"),
            ],
            StudioTheme::EMBER,
            spec.font_scale,
        ) {
            actions.push(AudioStudioAction::SetAcousticDrive(st.drive_draft_db));
        }
    });

    // Card 1: Wireless Firmware & ANC Controls
    let is_usbc = data.headphone.link == TransportLink::UsbC;
    let _ = obsidian_panel(ui, cards[1], |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "HP208 Firmware & ANC", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if data.verified_write_opcodes == 0 {
                    meta_badge(ui, "WRITE-LOCKED", BadgeTone::WriteLocked, spec.font_scale);
                } else {
                    meta_badge(ui, "ACK READY", BadgeTone::Ack, spec.font_scale);
                }
            });
        });
        ui.add_space(4.0);
        if is_usbc {
            meta_badge(
                ui,
                "USB-C ACTIVE · BT RADIO OFF",
                BadgeTone::Active,
                spec.font_scale,
            );
            ui.add_space(4.0);
        }

        ui.add_enabled_ui(!is_usbc, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut ldac = data.headphone.ldac_enabled;
                if pill_toggle(
                    ui,
                    Id::new("fw_ldac"),
                    &mut ldac,
                    "Auto-LDAC 990k",
                    StudioTheme::EMERALD,
                    spec.font_scale,
                )
                .changed()
                {
                    actions.push(AudioStudioAction::SendBtCommand(
                        "Set LDAC",
                        HeadphoneCommand::SetLdac(ldac),
                    ));
                }
                let mut mp = data.headphone.multipoint_enabled;
                if pill_toggle(
                    ui,
                    Id::new("fw_mp"),
                    &mut mp,
                    "Multipoint",
                    StudioTheme::AMBER,
                    spec.font_scale,
                )
                .changed()
                {
                    actions.push(AudioStudioAction::SendBtCommand(
                        "Set Multipoint",
                        HeadphoneCommand::SetMultipoint(mp),
                    ));
                }
            });
            ui.add_space(4.0);
            if let Some(anc) = segmented_bar(
                ui,
                Id::new("fw_anc_lvl"),
                data.headphone.anc_mode,
                &[
                    ("Off", AncMode::Off),
                    ("Trans", AncMode::Transparency),
                    ("Adapt", AncMode::Adaptive),
                    ("L1", AncMode::Manual(1)),
                    ("L3", AncMode::Manual(3)),
                    ("L5", AncMode::Manual(5)),
                ],
                StudioTheme::SKY,
                spec.font_scale * 0.9,
            ) {
                actions.push(AudioStudioAction::SendBtCommand(
                    "Set ANC",
                    HeadphoneCommand::SetAnc(anc),
                ));
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let mut gm = data.headphone.game_mode_enabled;
                if pill_toggle(
                    ui,
                    Id::new("fw_gm"),
                    &mut gm,
                    "Game Mode (0.08 s)",
                    StudioTheme::EMBER,
                    spec.font_scale,
                )
                .changed()
                {
                    actions.push(AudioStudioAction::SendBtCommand(
                        "Set Game Mode",
                        HeadphoneCommand::SetGameMode(gm),
                    ));
                }
                let mut sa = data.headphone.spatial_audio_enabled;
                if pill_toggle(
                    ui,
                    Id::new("fw_spatial"),
                    &mut sa,
                    "Spatial Audio",
                    StudioTheme::SKY,
                    spec.font_scale,
                )
                .changed()
                {
                    actions.push(AudioStudioAction::SendBtCommand(
                        "Set Spatial Audio",
                        HeadphoneCommand::SetSpatialAudio(sa),
                    ));
                }
                let mut hfp = data.hfp_locked_stereo;
                if pill_toggle(
                    ui,
                    Id::new("fw_hfp_lock"),
                    &mut hfp,
                    "Stereo Lock (Disable HFP)",
                    StudioTheme::EMERALD,
                    spec.font_scale,
                )
                .changed()
                {
                    actions.push(AudioStudioAction::SetHfpStereoLock(hfp));
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (lbl, vp) in [
                    ("EN", VoicePromptMode::English),
                    ("ZH", VoicePromptMode::Chinese),
                    ("Beep", VoicePromptMode::Beep),
                ] {
                    if ui
                        .selectable_label(data.headphone.voice_prompt == vp, lbl)
                        .clicked()
                    {
                        actions.push(AudioStudioAction::SendBtCommand(
                            "Set Voice Prompt",
                            HeadphoneCommand::SetVoicePrompt(vp),
                        ));
                    }
                }
                let l_txt = BUTTON_ACTIONS
                    .iter()
                    .find(|(id, _)| *id == st.button_left_action)
                    .map(|(_, s)| *s)
                    .unwrap_or("Custom");
                egui::ComboBox::from_id_salt("fw_btn_l")
                    .selected_text(format!("L: {l_txt}"))
                    .show_ui(ui, |ui| {
                        for &(id, lbl) in BUTTON_ACTIONS {
                            ui.selectable_value(&mut st.button_left_action, id, lbl);
                        }
                    });
                let r_txt = BUTTON_ACTIONS
                    .iter()
                    .find(|(id, _)| *id == st.button_right_action)
                    .map(|(_, s)| *s)
                    .unwrap_or("Custom");
                egui::ComboBox::from_id_salt("fw_btn_r")
                    .selected_text(format!("R: {r_txt}"))
                    .show_ui(ui, |ui| {
                        for &(id, lbl) in BUTTON_ACTIONS {
                            ui.selectable_value(&mut st.button_right_action, id, lbl);
                        }
                    });
                if ui.button("Apply Remap").clicked() {
                    actions.push(AudioStudioAction::SendBtCommand(
                        "Button Remap",
                        HeadphoneCommand::SetButtonRemap {
                            left_action: st.button_left_action,
                            right_action: st.button_right_action,
                        },
                    ));
                }
            });
        });
    });

    // Card 2: Onboard 8-Band Hardware EQ
    let _ = obsidian_panel(ui, cards[2], |ui| {
        section_header(ui, "Onboard 8-Band Hardware EQ", spec.font_scale);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let flat_btn = egui::Button::new(
                egui::RichText::new("Flatten to 0 dB (+6 dB Headroom)")
                    .font(font_body(spec.font_scale))
                    .color(StudioTheme::BG_CANVAS)
                    .strong(),
            )
            .fill(StudioTheme::AMBER);
            if ui
                .add(flat_btn)
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                st.onboard_draft_db = [0; 8];
                actions.push(AudioStudioAction::SendBtCommand(
                    "Flatten Onboard EQ",
                    HeadphoneCommand::SetOnboardEq([0; 8]),
                ));
            }
            if ui
                .button("Apply 8-Band")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(AudioStudioAction::SendBtCommand(
                    "Apply Onboard EQ",
                    HeadphoneCommand::SetOnboardEq(st.onboard_draft_db),
                ));
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (i, _hz) in ONBOARD_EQ_BANDS_HZ.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(ONBOARD_BAND_LABELS[i])
                            .font(font_mono_metric(spec.font_scale * 0.82))
                            .color(StudioTheme::TEXT_MUTED),
                    );
                    ui.add(
                        egui::DragValue::new(&mut st.onboard_draft_db[i])
                            .range(-6..=6)
                            .suffix("dB"),
                    );
                });
            }
        });
    });

    // Card 3: Context Automation Rules
    let _ = obsidian_panel(ui, cards[3], |ui| {
        section_header(ui, "Context Audio Automation", spec.font_scale);
        ui.add_space(6.0);
        let mut next_auto = data.automation.clone();
        let mut auto_changed = false;
        auto_changed |= pill_toggle(
            ui,
            Id::new("auto_val"),
            &mut next_auto.etw_valorant_auto,
            "Valorant ETW Match Mode Auto-Orchestration",
            StudioTheme::EMBER,
            spec.font_scale,
        )
        .changed();
        auto_changed |= pill_toggle(
            ui,
            Id::new("auto_disc"),
            &mut next_auto.discord_stereo_shield,
            "Discord / Teams HFP Stereo Shield",
            StudioTheme::EMERALD,
            spec.font_scale,
        )
        .changed();
        auto_changed |= pill_toggle(
            ui,
            Id::new("auto_hk"),
            &mut next_auto.anc_hotkey_enabled,
            "Global ANC / Transparency Cycle Hotkey",
            StudioTheme::SKY,
            spec.font_scale,
        )
        .changed();
        auto_changed |= pill_toggle(
            ui,
            Id::new("auto_pause"),
            &mut next_auto.auto_transparency_on_pause,
            "Auto-Transparency on Media Pause",
            StudioTheme::AMBER,
            spec.font_scale,
        )
        .changed();
        if auto_changed {
            actions.push(AudioStudioAction::SetAutomation(next_auto));
        }
    });
}

fn paint_calibration_diag(
    ui: &mut egui::Ui,
    area: Rect,
    spec: ResponsiveSpec,
    st: &mut AudioStudioState,
    data: &AudioStudioContext<'_>,
    actions: &mut Vec<AudioStudioAction>,
) {
    let cols = if spec.two_col {
        split_columns_2(area, spec.gap)
    } else {
        split_rows_array(area, [0.46, 0.54], spec.gap)
    };

    // Card 0: Studio Loopback Calibrator (Single Canonical Owner)
    let _ = obsidian_panel(ui, cols[0], |ui| {
        ui.horizontal(|ui| {
            section_header(ui, "WASAPI Loopback Calibrator", spec.font_scale);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(passed) = st.loopback_passed {
                    meta_badge(
                        ui,
                        if passed { "PASS <= 0.05 dB" } else { "FAIL" },
                        if passed {
                            BadgeTone::Ack
                        } else {
                            BadgeTone::RfRisk
                        },
                        spec.font_scale,
                    );
                } else {
                    meta_badge(ui, "NOT RUN", BadgeTone::Offline, spec.font_scale);
                }
            });
        });
        ui.add_space(8.0);
        let err_bits = st
            .loopback_max_err_db
            .map(|e| e.to_bits())
            .unwrap_or(u64::MAX);
        let kpi_str =
            st.text_cache
                .loopback_dev
                .format_if_changed(data.telemetry_rev, err_bits, || {
                    st.loopback_max_err_db
                        .map(|e| format!("{e:.4} dB max dev"))
                        .unwrap_or_else(|| "-- dB".to_string())
                });
        ui.label(
            egui::RichText::new(kpi_str)
                .font(font_hero_kpi(spec.font_scale))
                .color(if st.loopback_passed == Some(true) {
                    StudioTheme::EMERALD
                } else {
                    StudioTheme::TEXT_PRIMARY
                }),
        );
        ui.add_space(4.0);
        let meta_bits = (st.loopback_nan_faults << 16)
            | ((st.loopback_points.len() as u64) << 1)
            | u64::from(st.loopback_limiter_pumping);
        let meta_str =
            st.text_cache
                .loopback_meta
                .format_if_changed(data.telemetry_rev, meta_bits, || {
                    format!(
                        "CAudioLimiter Pumping: {} | NaN Faults: {} | Measured Points: {}",
                        st.loopback_limiter_pumping,
                        st.loopback_nan_faults,
                        st.loopback_points.len()
                    )
                });
        ui.label(
            egui::RichText::new(meta_str)
                .font(font_mono_metric(spec.font_scale * 0.9))
                .color(StudioTheme::TEXT_SECONDARY),
        );
        ui.add_space(8.0);
        let _ = pill_toggle(
            ui,
            Id::new("cal_overlay_bode"),
            &mut st.show_loopback_overlay,
            "Overlay Measured Response on Bode Canvas",
            StudioTheme::EMERALD,
            spec.font_scale,
        );
        ui.add_space(10.0);
        let sweep_btn = egui::Button::new(
            egui::RichText::new("Run Loopback Sweep")
                .font(font_body(spec.font_scale))
                .color(StudioTheme::BG_CANVAS)
                .strong(),
        )
        .fill(StudioTheme::AMBER);
        if ui
            .add(sweep_btn)
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            actions.push(AudioStudioAction::RunSvcCli(
                "Digital Loopback Calibration",
                vec!["audio-calibrate"],
            ));
        }
    });

    // Card 1: Intel AX210, EFX sAPO & WPR LDAC Proof
    let _ = obsidian_panel(ui, cols[1], |ui| {
        section_header(ui, "Intel AX210, APO & Live LDAC Proof", spec.font_scale);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Run AX210 Check").clicked() {
                actions.push(AudioStudioAction::RunSvcCli(
                    "AX210 Check",
                    vec!["ax210-check"],
                ));
            }
            if ui.button("Run BT Scan").clicked() {
                actions.push(AudioStudioAction::RunSvcCli(
                    "Bluetooth Scan",
                    vec!["bt-scan"],
                ));
            }
            if ui.button("Check APO Status").clicked() {
                actions.push(AudioStudioAction::RunSvcCli(
                    "APO Status",
                    vec!["apo-status"],
                ));
            }
            if ui.button("Verify Live LDAC (WPR)").clicked() {
                actions.push(AudioStudioAction::LaunchWprLdac);
            }
        });
        ui.add_space(6.0);
        let mut out_view = data.diag_output.to_string();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut out_view)
                        .font(font_mono_metric(spec.font_scale * 0.85))
                        .desired_width(f32::INFINITY),
                );
            });
    });
}

fn split_columns_2(bounds: Rect, gap: f32) -> [Rect; 2] {
    split_cols_array(bounds, [0.45, 0.55], gap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_calibration_output_extracts_points_and_summary() {
        let sample = "\
=== Studio Loopback Transfer Calibration (48 kHz) ===
     63 Hz | target=+0.00 dB | measured=+0.0010 dB | err=+0.0010 dB
   1000 Hz | target=+0.00 dB | measured=-0.0020 dB | err=-0.0020 dB
Max |err|: 0.0020 dB | Limiter Pumping: false | NaN Faults: 0 | Result: PASS
";
        let mut st = AudioStudioState::default();
        st.parse_calibration_output(sample);
        assert_eq!(st.loopback_points.len(), 2);
        assert_eq!(st.loopback_passed, Some(true));
        assert!(!st.loopback_limiter_pumping);
        assert_eq!(st.loopback_nan_faults, 0);
        assert!((st.loopback_max_err_db.unwrap_or(1.0) - 0.002).abs() < 1e-6);
    }

    #[test]
    fn audio_studio_all_three_subtabs_render_cleanly_across_viewports() {
        let ctx = egui::Context::default();
        let hp = HeadphoneState {
            link: TransportLink::Bluetooth,
            battery_percent: Some(100),
            ldac_enabled: true,
            anc_mode: AncMode::Manual(5),
            ..Default::default()
        };
        let od = OverdriveTelemetry::default();
        let auto = AudioAutomationConfig::default();
        let data = AudioStudioContext {
            telemetry_rev: 1,
            headphone: &hp,
            overdrive: &od,
            automation: &auto,
            hfp_locked_stereo: false,
            apo_bound: true,
            apo_heartbeat: 12,
            verified_write_opcodes: 0,
            in_match_mode: false,
            diag_output: "Test output line",
        };
        let mut st = AudioStudioState::default();
        st.apply_builtin_preset("Harman 2018", preset_harman_2018());

        for subtab in [
            AudioSubTab::EqStudioRack,
            AudioSubTab::HeadphoneOverdrive,
            AudioSubTab::CalibrationDiag,
        ] {
            st.subtab = subtab;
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
                        let _ = paint_audio_studio(ui, spec, &mut st, &data);
                    });
                });
            }
        }
    }
}
