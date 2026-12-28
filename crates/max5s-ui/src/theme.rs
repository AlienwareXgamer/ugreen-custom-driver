#![allow(dead_code)]

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Vec2,
};
use std::sync::Arc;

/// TUF Obsidian Minimal · Studio Edition layered surface & semantic palette.
pub struct StudioTheme;

impl StudioTheme {
    pub const BG_CANVAS: Color32 = Color32::from_rgb(0x07, 0x08, 0x0B);
    pub const BG_CHROME: Color32 = Color32::from_rgb(0x0D, 0x0F, 0x14);
    pub const BG_PANEL: Color32 = Color32::from_rgb(0x11, 0x14, 0x1B);
    pub const BG_WELL: Color32 = Color32::from_rgb(0x09, 0x0B, 0x0F);
    pub const BG_CONTROL: Color32 = Color32::from_rgb(0x17, 0x1B, 0x24);
    pub const BG_HOVER: Color32 = Color32::from_rgb(0x20, 0x25, 0x32);

    pub const BORDER_HAIRLINE: Color32 = Color32::from_rgb(0x1E, 0x22, 0x2B);
    pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x30, 0x37, 0x47);
    pub const SHEEN_TOP: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
    pub const HERO_GLOW_AMBER: Color32 = Color32::from_rgba_premultiplied(13, 9, 2, 14);
    pub const WATERMARK_SLASH: Color32 = Color32::from_rgb(0x1C, 0x20, 0x2A);
    pub const TRACK_BG: Color32 = Color32::from_rgb(0x28, 0x2C, 0x36);

    pub const AMBER: Color32 = Color32::from_rgb(0xF5, 0xA6, 0x23);
    pub const AMBER_BRIGHT: Color32 = Color32::from_rgb(0xFF, 0xC4, 0x3D);
    pub const EMBER: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x35);
    pub const SKY: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
    pub const EMERALD: Color32 = Color32::from_rgb(0x10, 0xB9, 0x81);
    pub const ROSE: Color32 = Color32::from_rgb(0xF4, 0x3F, 0x5E);

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF4, 0xF5, 0xF8);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9C, 0xA3, 0xB2);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x63, 0x6A, 0x78);

    pub const PANEL_RADIUS: u8 = 9;
    pub const CONTROL_RADIUS: u8 = 6;
    pub const GRID_STEP: f32 = 4.0;

    pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
    }

    pub fn selected_fill(accent: Color32) -> Color32 {
        Self::with_alpha(accent, 33) // ~13% tint
    }

    pub fn destructive_fill() -> Color32 {
        Self::with_alpha(Self::ROSE, 28) // ~11% tint
    }
}

/// Adaptive atmospheric accent palette across operating & audio overdrive modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeAccent {
    Eco,
    Balanced,
    HiResLdac,
    GamingOverdrive,
    Neutral,
}

impl ModeAccent {
    pub fn color(self) -> Color32 {
        match self {
            Self::Eco => StudioTheme::EMERALD,
            Self::Balanced => StudioTheme::SKY,
            Self::HiResLdac => StudioTheme::AMBER,
            Self::GamingOverdrive => StudioTheme::EMBER,
            Self::Neutral => StudioTheme::TEXT_SECONDARY,
        }
    }
}

/// Semantic pill badge tones with guaranteed contrast on obsidian surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Active,
    Ack,
    Instant,
    Reboot,
    Rollback,
    VanguardSafe,
    RfClean,
    RfRisk,
    HdrLocked,
    Offline,
    WriteLocked,
}

impl BadgeTone {
    pub fn colors(self) -> (Color32, Color32, Color32) {
        let accent = match self {
            Self::Active | Self::Reboot | Self::HdrLocked | Self::WriteLocked => StudioTheme::AMBER,
            Self::Ack | Self::VanguardSafe | Self::RfClean => StudioTheme::EMERALD,
            Self::Instant => StudioTheme::SKY,
            Self::Rollback | Self::RfRisk => StudioTheme::ROSE,
            Self::Offline => StudioTheme::TEXT_MUTED,
        };
        let fill = StudioTheme::with_alpha(accent, 28);
        let stroke = StudioTheme::with_alpha(accent, 115);
        (fill, stroke, accent)
    }
}

/// Scaled studio typography helpers (`font_scale` from `ResponsiveSpec`).
pub fn font_route_title(scale: f32) -> FontId {
    FontId::proportional((19.0 * scale).clamp(16.0, 22.0))
}

pub fn font_hero_wordmark(scale: f32) -> FontId {
    FontId::proportional((21.0 * scale).clamp(18.0, 26.0))
}

pub fn font_cell_heading(scale: f32) -> FontId {
    FontId::proportional((17.5 * scale).clamp(15.5, 20.0))
}

pub fn font_card_title(scale: f32) -> FontId {
    FontId::proportional((13.5 * scale).clamp(12.0, 15.5))
}

pub fn font_eyebrow(scale: f32) -> FontId {
    FontId::proportional((13.0 * scale).clamp(11.5, 14.5))
}

pub fn font_mono_metric(scale: f32) -> FontId {
    FontId::monospace((12.8 * scale).clamp(11.0, 14.5))
}

pub fn font_hero_kpi(scale: f32) -> FontId {
    FontId::monospace((23.0 * scale).clamp(20.0, 27.0))
}

pub fn font_body(scale: f32) -> FontId {
    FontId::proportional((12.0 * scale).clamp(10.8, 13.5))
}

pub fn font_micro(scale: f32) -> FontId {
    FontId::proportional((10.0 * scale).clamp(9.0, 11.5))
}

/// Installs crisp Windows UI & tabular monospace fonts plus `egui-phosphor` Regular icons.
pub fn install_studio_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    #[cfg(windows)]
    {
        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
            fonts
                .font_data
                .insert("segoe_ui".into(), Arc::new(FontData::from_owned(bytes)));
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                fam.insert(0, "segoe_ui".into());
            }
        }
        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
            fonts
                .font_data
                .insert("consolas".into(), Arc::new(FontData::from_owned(bytes)));
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                fam.insert(0, "consolas".into());
            }
        }
    }

    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        mono.push("phosphor".into());
    }

    ctx.set_fonts(fonts);
}

/// Returns the base obsidian visuals matching the TUF Obsidian Minimal · Studio Edition spec.
pub fn studio_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(StudioTheme::TEXT_PRIMARY);
    visuals.panel_fill = StudioTheme::BG_CANVAS;
    visuals.window_fill = StudioTheme::BG_PANEL;
    visuals.extreme_bg_color = StudioTheme::BG_WELL;
    visuals.faint_bg_color = StudioTheme::BG_CONTROL;
    visuals.window_corner_radius = CornerRadius::same(StudioTheme::PANEL_RADIUS);
    visuals.window_stroke = Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG);
    visuals.menu_corner_radius = CornerRadius::same(StudioTheme::CONTROL_RADIUS);

    visuals.widgets.noninteractive.bg_fill = StudioTheme::BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = StudioTheme::BG_WELL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, StudioTheme::TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(StudioTheme::CONTROL_RADIUS);

    visuals.widgets.inactive.bg_fill = StudioTheme::BG_CONTROL;
    visuals.widgets.inactive.weak_bg_fill = StudioTheme::BG_CONTROL;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, StudioTheme::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(StudioTheme::CONTROL_RADIUS);

    visuals.widgets.hovered.bg_fill = StudioTheme::BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = StudioTheme::BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, StudioTheme::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(StudioTheme::CONTROL_RADIUS);

    visuals.widgets.active.bg_fill = StudioTheme::selected_fill(StudioTheme::AMBER);
    visuals.widgets.active.weak_bg_fill = StudioTheme::selected_fill(StudioTheme::AMBER);
    visuals.widgets.active.bg_stroke = Stroke::new(1.25_f32, StudioTheme::AMBER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(StudioTheme::CONTROL_RADIUS);

    visuals.widgets.open.bg_fill = StudioTheme::BG_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, StudioTheme::AMBER);
    visuals.widgets.open.corner_radius = CornerRadius::same(StudioTheme::CONTROL_RADIUS);

    visuals.selection.bg_fill = StudioTheme::selected_fill(StudioTheme::AMBER);
    visuals.selection.stroke = Stroke::new(1.5_f32, StudioTheme::AMBER_BRIGHT);
    visuals
}

/// Applies obsidian visuals, spacing grid, dark tooltip delay (`0.25 s`), and scaled defaults.
pub fn apply_studio_style(ctx: &egui::Context, font_scale: f32) {
    let mut style = (*ctx.style()).clone();
    style.visuals = studio_visuals();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.interact_size = Vec2::new(40.0, 28.0);
    style.spacing.slider_rail_height = 4.0;
    style.interaction.tooltip_delay = 0.25;
    style.interaction.show_tooltips_only_when_still = false;

    style
        .text_styles
        .insert(egui::TextStyle::Heading, font_cell_heading(font_scale));
    style
        .text_styles
        .insert(egui::TextStyle::Body, font_body(font_scale));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, font_mono_metric(font_scale));
    style
        .text_styles
        .insert(egui::TextStyle::Button, font_body(font_scale));
    style
        .text_styles
        .insert(egui::TextStyle::Small, font_micro(font_scale));

    ctx.set_style(style);
}

/// Revision-keyed string cache preventing per-frame `format!()` allocations on hot telemetry paths.
#[derive(Debug, Clone, Default)]
pub struct MetricTextCache {
    last_revision: u64,
    last_bits: u64,
    cached: String,
}

impl MetricTextCache {
    pub fn format_if_changed<F>(&mut self, revision: u64, value_bits: u64, build: F) -> &str
    where
        F: FnOnce() -> String,
    {
        if self.cached.is_empty() || self.last_revision != revision || self.last_bits != value_bits
        {
            self.cached = build();
            self.last_revision = revision;
            self.last_bits = value_bits;
        }
        &self.cached
    }

    pub fn as_str(&self) -> &str {
        &self.cached
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metric_text_cache_skips_reformat_when_unchanged() {
        let mut cache = MetricTextCache::default();
        let mut calls = 0u32;

        let s1 = cache
            .format_if_changed(1, 48_000, || {
                calls += 1;
                "48.0 kHz".to_string()
            })
            .to_string();
        let s2 = cache
            .format_if_changed(1, 48_000, || {
                calls += 1;
                "should_not_run".to_string()
            })
            .to_string();
        let s3 = cache
            .format_if_changed(2, 96_000, || {
                calls += 1;
                "96.0 kHz".to_string()
            })
            .to_string();

        assert_eq!(calls, 2);
        assert_eq!(s1, "48.0 kHz");
        assert_eq!(s2, "48.0 kHz");
        assert_eq!(s3, "96.0 kHz");
    }

    #[test]
    fn mode_accents_and_badges_match_obsidian_tokens() {
        assert_eq!(ModeAccent::Eco.color(), StudioTheme::EMERALD);
        assert_eq!(ModeAccent::Balanced.color(), StudioTheme::SKY);
        assert_eq!(ModeAccent::HiResLdac.color(), StudioTheme::AMBER);
        assert_eq!(ModeAccent::GamingOverdrive.color(), StudioTheme::EMBER);

        let (_, _, fg) = BadgeTone::VanguardSafe.colors();
        assert_eq!(fg, StudioTheme::EMERALD);
    }
}
