use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, UiBuilder, Vec2};
use max5s_dsp::peq::MAX_BANDS;
use max5s_dsp::svf::{BandParams, CytomicSvf, FilterKind};

pub struct ObsidianPalette;

impl ObsidianPalette {
    pub const CANVAS: Color32 = Color32::from_rgb(8, 9, 11);
    pub const CARD: Color32 = Color32::from_rgb(16, 17, 20);
    pub const SURFACE_ALT: Color32 = Color32::from_rgb(22, 24, 29);
    pub const HAIRLINE: Color32 = Color32::from_rgb(34, 37, 45);
    pub const AMBER: Color32 = Color32::from_rgb(245, 166, 35);
    pub const AMBER_SOFT: Color32 = Color32::from_rgb(255, 196, 61);
    pub const TEXT: Color32 = Color32::from_rgb(230, 232, 236);
    pub const MUTED: Color32 = Color32::from_rgb(139, 146, 165);
    pub const EMERALD: Color32 = Color32::from_rgb(34, 197, 94);
    pub const ALERT: Color32 = Color32::from_rgb(239, 68, 68);
}

pub fn obsidian_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(ObsidianPalette::TEXT);
    visuals.panel_fill = ObsidianPalette::CANVAS;
    visuals.window_fill = ObsidianPalette::CARD;
    visuals.extreme_bg_color = ObsidianPalette::CANVAS;
    visuals.faint_bg_color = ObsidianPalette::SURFACE_ALT;
    visuals.widgets.noninteractive.bg_fill = ObsidianPalette::CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, ObsidianPalette::HAIRLINE);
    visuals.widgets.inactive.bg_fill = ObsidianPalette::SURFACE_ALT;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ObsidianPalette::AMBER_SOFT);
    visuals.widgets.active.bg_fill = ObsidianPalette::AMBER;
    visuals.selection.bg_fill = ObsidianPalette::AMBER;
    visuals.selection.stroke = Stroke::new(1.0_f32, ObsidianPalette::CANVAS);
    visuals
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponsiveTier {
    Compact,
    Standard,
    Expanded,
    Ultrawide,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResponsiveSpec {
    pub tier: ResponsiveTier,
    pub outer_pad: f32,
    pub gap: f32,
    pub two_col: bool,
}

impl ResponsiveSpec {
    pub fn for_width(width: f32) -> Self {
        let tier = if width < 1100.0 {
            ResponsiveTier::Compact
        } else if width < 1440.0 {
            ResponsiveTier::Standard
        } else if width < 1760.0 {
            ResponsiveTier::Expanded
        } else {
            ResponsiveTier::Ultrawide
        };
        let outer_pad = match tier {
            ResponsiveTier::Compact => 10.0,
            ResponsiveTier::Standard => 14.0,
            ResponsiveTier::Expanded | ResponsiveTier::Ultrawide => 18.0,
        };
        let gap = match tier {
            ResponsiveTier::Compact => 10.0,
            ResponsiveTier::Standard => 12.0,
            ResponsiveTier::Expanded | ResponsiveTier::Ultrawide => 14.0,
        };
        Self {
            tier,
            outer_pad,
            gap,
            two_col: width >= 1040.0,
        }
    }
}

pub fn split_columns(bounds: Rect, weights: &[f32], gap: f32) -> Vec<Rect> {
    if weights.is_empty() {
        return Vec::new();
    }
    let count = weights.len();
    let total_gap = gap * ((count.saturating_sub(1)) as f32);
    let usable_w = (bounds.width() - total_gap).max(0.0);
    let sum_w: f32 = weights.iter().copied().sum::<f32>().max(1e-6);

    let mut out = Vec::with_capacity(count);
    let mut x = bounds.min.x;
    for (i, &w) in weights.iter().enumerate() {
        let col_w = if i + 1 == count {
            (bounds.max.x - x).max(0.0)
        } else {
            usable_w * (w / sum_w)
        };
        out.push(Rect::from_min_size(
            Pos2::new(x, bounds.min.y),
            Vec2::new(col_w, bounds.height().max(0.0)),
        ));
        x += col_w + gap;
    }
    out
}

pub fn split_rows(bounds: Rect, weights: &[f32], gap: f32) -> Vec<Rect> {
    if weights.is_empty() {
        return Vec::new();
    }
    let count = weights.len();
    let total_gap = gap * ((count.saturating_sub(1)) as f32);
    let usable_h = (bounds.height() - total_gap).max(0.0);
    let sum_w: f32 = weights.iter().copied().sum::<f32>().max(1e-6);

    let mut out = Vec::with_capacity(count);
    let mut y = bounds.min.y;
    for (i, &w) in weights.iter().enumerate() {
        let row_h = if i + 1 == count {
            (bounds.max.y - y).max(0.0)
        } else {
            usable_h * (w / sum_w)
        };
        out.push(Rect::from_min_size(
            Pos2::new(bounds.min.x, y),
            Vec2::new(bounds.width().max(0.0), row_h),
        ));
        y += row_h + gap;
    }
    out
}

pub fn paint_clipped_card(
    ui: &mut egui::Ui,
    rect: Rect,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        CornerRadius::same(6),
        ObsidianPalette::CARD,
        Stroke::new(1.0_f32, ObsidianPalette::HAIRLINE),
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink2(Vec2::new(12.0, 10.0));
    if inner.width() < 4.0 || inner.height() < 4.0 {
        return;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    child.set_clip_rect(inner);
    child.horizontal(|ui| {
        ui.colored_label(ObsidianPalette::AMBER, "///");
        ui.strong(title);
    });
    child.add_space(4.0);
    add_contents(&mut child);
}

/// Evaluates summed Bode magnitude (in dB) across all enabled PEQ bands at `freq_hz`.
pub fn bode_curve_db_at(bands: &[BandParams; MAX_BANDS], freq_hz: f64, sample_rate: f64) -> f64 {
    let mut total_db = 0.0_f64;
    for p in bands {
        if p.enabled && !matches!(p.kind, FilterKind::Bypass) {
            let mut svf = CytomicSvf::new();
            svf.set_params(*p, sample_rate);
            total_db += svf.magnitude_db(freq_hz, sample_rate);
        }
    }
    total_db
}

/// Paints a clipped logarithmic `20 Hz – 20 kHz` PEQ Bode canvas with zero heap allocations.
pub fn paint_bode_peq_canvas(
    ui: &mut egui::Ui,
    rect: Rect,
    bands: &[BandParams; MAX_BANDS],
    sample_rate: f64,
    bypass: bool,
) {
    if rect.width() < 20.0 || rect.height() < 20.0 {
        return;
    }
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        CornerRadius::same(4),
        ObsidianPalette::CANVAS,
        Stroke::new(1.0_f32, ObsidianPalette::HAIRLINE),
        egui::StrokeKind::Inside,
    );

    let plot = rect.shrink2(Vec2::new(8.0, 8.0));
    let f_min = 20.0_f64;
    let f_max = 20_000.0_f64;
    let log_span = (f_max / f_min).ln();

    // Vertical log grid lines + 0 dB center line
    for &hz in &[
        50.0_f64, 100.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
    ] {
        let t = ((hz / f_min).ln() / log_span) as f32;
        let x = plot.min.x + t * plot.width();
        painter.line_segment(
            [Pos2::new(x, plot.min.y), Pos2::new(x, plot.max.y)],
            Stroke::new(1.0_f32, ObsidianPalette::HAIRLINE),
        );
    }
    let zero_y = plot.center().y;
    painter.line_segment(
        [Pos2::new(plot.min.x, zero_y), Pos2::new(plot.max.x, zero_y)],
        Stroke::new(1.0_f32, ObsidianPalette::MUTED),
    );

    // 64-point stack-allocated Bode response curve (zero per-frame heap allocations)
    const PTS: usize = 64;
    let mut pts = [Pos2::ZERO; PTS];
    for (idx, pt) in pts.iter_mut().enumerate() {
        let t = (idx as f64) / ((PTS - 1) as f64);
        let freq = f_min * (f_max / f_min).powf(t);
        let db = if bypass {
            0.0
        } else {
            bode_curve_db_at(bands, freq, sample_rate).clamp(-12.0, 12.0)
        };
        let x = plot.min.x + (t as f32) * plot.width();
        let y_norm = ((12.0 - db) / 24.0) as f32;
        *pt = Pos2::new(x, plot.min.y + y_norm * plot.height());
    }

    let trace_color = if bypass {
        ObsidianPalette::MUTED
    } else {
        ObsidianPalette::AMBER
    };
    for pair in pts.windows(2) {
        painter.line_segment([pair[0], pair[1]], Stroke::new(2.0_f32, trace_color));
    }
}

pub fn paint_peak_meter(ui: &mut egui::Ui, label: &str, linear_peak: f32) {
    let peak = if linear_peak.is_finite() {
        linear_peak.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dbfs = if peak > 1e-5 {
        20.0 * peak.log10()
    } else {
        -96.0
    };
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("{label}: {dbfs:+5.1} dBFS")).font(FontId::monospace(12.0)),
        );
        let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(140.0, 10.0), egui::Sense::hover());
        let p = ui.painter_at(bar_rect);
        p.rect_filled(
            bar_rect,
            CornerRadius::same(2),
            ObsidianPalette::SURFACE_ALT,
        );
        let fill_w = bar_rect.width() * peak;
        let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
        let col = if peak > 0.944 {
            ObsidianPalette::ALERT
        } else {
            ObsidianPalette::EMERALD
        };
        p.rect_filled(fill_rect, CornerRadius::same(2), col);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responsive_rects_never_overlap_across_viewports() {
        for (w, h) in [
            (960.0, 600.0),
            (1280.0, 720.0),
            (1600.0, 900.0),
            (1920.0, 1080.0),
        ] {
            let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            let spec = ResponsiveSpec::for_width(w);
            let inner = bounds.shrink(spec.outer_pad);
            let cols = split_columns(inner, &[0.48, 0.52], spec.gap);
            assert_eq!(cols.len(), 2);
            assert!(cols[0].max.x <= cols[1].min.x + 0.01);
            assert!(cols[1].max.x <= inner.max.x + 0.01);
            assert!(cols[0].width() > 0.0 && cols[1].width() > 0.0);

            let rows = split_rows(inner, &[0.35, 0.65], spec.gap);
            assert_eq!(rows.len(), 2);
            assert!(rows[0].max.y <= rows[1].min.y + 0.01);
            assert!(rows[1].max.y <= inner.max.y + 0.01);
            assert!(rows[0].height() > 0.0 && rows[1].height() > 0.0);
        }
    }

    #[test]
    fn bode_curve_matches_flat_and_boosted_response() {
        let mut bands = [BandParams::default(); MAX_BANDS];
        assert!((bode_curve_db_at(&bands, 1000.0, 48_000.0)).abs() < 1e-9);

        bands[0] = BandParams {
            enabled: true,
            kind: FilterKind::Peak,
            freq_hz: 1000.0,
            gain_db: 6.0,
            q: 1.414,
        };
        assert!((bode_curve_db_at(&bands, 1000.0, 48_000.0) - 6.0).abs() < 1e-5);
    }
}
