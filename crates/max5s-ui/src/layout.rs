#![allow(dead_code)]

use crate::theme::StudioTheme;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, UiBuilder, Vec2,
};
use max5s_dsp::peq::MAX_BANDS;
use max5s_dsp::svf::{BandParams, CytomicSvf, FilterKind};

/// Backwards-compatible alias retained while views migrate to `StudioTheme` in Phases F2–F4.
pub struct ObsidianPalette;

impl ObsidianPalette {
    pub const CANVAS: Color32 = StudioTheme::BG_CANVAS;
    pub const CARD: Color32 = StudioTheme::BG_PANEL;
    pub const SURFACE_ALT: Color32 = StudioTheme::BG_CONTROL;
    pub const HAIRLINE: Color32 = StudioTheme::BORDER_HAIRLINE;
    pub const AMBER: Color32 = StudioTheme::AMBER;
    pub const AMBER_SOFT: Color32 = StudioTheme::AMBER_BRIGHT;
    pub const TEXT: Color32 = StudioTheme::TEXT_PRIMARY;
    pub const MUTED: Color32 = StudioTheme::TEXT_SECONDARY;
    pub const EMERALD: Color32 = StudioTheme::EMERALD;
    pub const ALERT: Color32 = StudioTheme::ROSE;
}

pub fn obsidian_visuals() -> egui::Visuals {
    crate::theme::studio_visuals()
}

pub const ULTRAWIDE_MAX_WIDTH: f32 = 1600.0;
pub const ULTRAWIDE_MAX_HEIGHT: f32 = 920.0;
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 56.0;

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
    pub sidebar_width: f32,
    pub sidebar_collapsed: bool,
    pub outer_pad_x: f32,
    pub outer_pad_y: f32,
    /// Legacy scalar alias (horizontal pad) kept for existing Phase B3 callers.
    pub outer_pad: f32,
    pub gap: f32,
    pub bento_cols: usize,
    pub two_col: bool,
    pub font_scale: f32,
}

impl ResponsiveSpec {
    /// Computes deterministic 4-tier layout parameters from logical viewport dimensions.
    pub fn from_viewport(viewport: Vec2, manual_sidebar_collapsed: Option<bool>) -> Self {
        let w = viewport.x;
        let tier = if w <= 860.0 {
            ResponsiveTier::Compact
        } else if w <= 1220.0 {
            ResponsiveTier::Standard
        } else if w <= 1640.0 {
            ResponsiveTier::Expanded
        } else {
            ResponsiveTier::Ultrawide
        };

        let auto_collapsed = matches!(tier, ResponsiveTier::Compact);
        let sidebar_collapsed = manual_sidebar_collapsed.unwrap_or(auto_collapsed);
        let expanded_sidebar_w = match tier {
            ResponsiveTier::Compact | ResponsiveTier::Standard => 192.0,
            ResponsiveTier::Expanded => 208.0,
            ResponsiveTier::Ultrawide => 220.0,
        };
        let sidebar_width = if sidebar_collapsed {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            expanded_sidebar_w
        };

        let (outer_pad_x, outer_pad_y, gap, bento_cols, font_scale) = match tier {
            ResponsiveTier::Compact => (14.0, 12.0, 12.0, 1, 0.94),
            ResponsiveTier::Standard => (20.0, 16.0, 16.0, 2, 1.00),
            ResponsiveTier::Expanded => (24.0, 18.0, 20.0, 2, 1.04),
            ResponsiveTier::Ultrawide => (28.0, 20.0, 24.0, 2, 1.06),
        };

        Self {
            tier,
            sidebar_width,
            sidebar_collapsed,
            outer_pad_x,
            outer_pad_y,
            outer_pad: outer_pad_x,
            gap,
            bento_cols,
            two_col: bento_cols >= 2,
            font_scale,
        }
    }

    /// Legacy single-width constructor forwarding to `from_viewport`.
    pub fn for_width(width: f32) -> Self {
        Self::from_viewport(Vec2::new(width, 680.0), None)
    }

    pub fn should_scroll(&self, avail_height: f32, min_comfortable_height: f32) -> bool {
        matches!(self.tier, ResponsiveTier::Compact) || avail_height < min_comfortable_height
    }
}

/// Applies outer padding and centers content within `1600 × 920` on `Ultrawide` displays.
pub fn content_frame(avail: Rect, spec: ResponsiveSpec) -> Rect {
    let padded = Rect::from_min_max(
        Pos2::new(
            (avail.min.x + spec.outer_pad_x).min(avail.max.x),
            (avail.min.y + spec.outer_pad_y).min(avail.max.y),
        ),
        Pos2::new(
            (avail.max.x - spec.outer_pad_x).max(avail.min.x),
            (avail.max.y - spec.outer_pad_y).max(avail.min.y),
        ),
    );
    if !matches!(spec.tier, ResponsiveTier::Ultrawide) {
        return padded;
    }

    let w = padded.width().min(ULTRAWIDE_MAX_WIDTH);
    let h = padded.height().min(ULTRAWIDE_MAX_HEIGHT);
    let offset_x = ((padded.width() - w) * 0.5).max(0.0);
    let offset_y = ((padded.height() - h) * 0.5).max(0.0);
    Rect::from_min_size(
        Pos2::new(padded.min.x + offset_x, padded.min.y + offset_y),
        Vec2::new(w, h),
    )
}

/// Zero-allocation stack column splitter producing `N` non-overlapping `Rect` partitions.
pub fn split_cols_array<const N: usize>(bounds: Rect, weights: [f32; N], gap: f32) -> [Rect; N] {
    let mut out = [Rect::NOTHING; N];
    if N == 0 {
        return out;
    }
    let total_gap = gap * ((N.saturating_sub(1)) as f32);
    let usable_w = (bounds.width() - total_gap).max(0.0);
    let sum_w: f32 = weights.iter().copied().sum::<f32>().max(1e-6);

    let mut x = bounds.min.x;
    for i in 0..N {
        let col_w = if i + 1 == N {
            (bounds.max.x - x).max(0.0)
        } else {
            usable_w * (weights[i] / sum_w)
        };
        out[i] = Rect::from_min_size(
            Pos2::new(x, bounds.min.y),
            Vec2::new(col_w, bounds.height().max(0.0)),
        );
        x += col_w + gap;
    }
    out
}

/// Zero-allocation stack row splitter producing `N` non-overlapping `Rect` partitions.
pub fn split_rows_array<const N: usize>(bounds: Rect, weights: [f32; N], gap: f32) -> [Rect; N] {
    let mut out = [Rect::NOTHING; N];
    if N == 0 {
        return out;
    }
    let total_gap = gap * ((N.saturating_sub(1)) as f32);
    let usable_h = (bounds.height() - total_gap).max(0.0);
    let sum_w: f32 = weights.iter().copied().sum::<f32>().max(1e-6);

    let mut y = bounds.min.y;
    for i in 0..N {
        let row_h = if i + 1 == N {
            (bounds.max.y - y).max(0.0)
        } else {
            usable_h * (weights[i] / sum_w)
        };
        out[i] = Rect::from_min_size(
            Pos2::new(bounds.min.x, y),
            Vec2::new(bounds.width().max(0.0), row_h),
        );
        y += row_h + gap;
    }
    out
}

/// Deterministic 2×2 grid splitter returning `[top_left, top_right, bottom_left, bottom_right]`.
pub fn grid_2x2(bounds: Rect, gap: f32) -> [Rect; 4] {
    let rows = split_rows_array(bounds, [1.0, 1.0], gap);
    let top = split_cols_array(rows[0], [1.0, 1.0], gap);
    let bot = split_cols_array(rows[1], [1.0, 1.0], gap);
    [top[0], top[1], bot[0], bot[1]]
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

/// Renders `add_contents` strictly inside `rect` with `UiBuilder::max_rect` + `set_clip_rect`.
pub fn clipped_region<R>(
    ui: &mut egui::Ui,
    rect: Rect,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    if rect.width() < 4.0 || rect.height() < 4.0 {
        return None;
    }
    let inner = ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect);
        add_contents(ui)
    });
    Some(inner.inner)
}

/// Height-aware body container: distributes vertical space proportionally when tall enough,
/// or engages `ScrollArea::vertical()` automatically on `Compact` / short viewports.
pub fn responsive_body(
    ui: &mut egui::Ui,
    min_comfortable_height: f32,
    spec: ResponsiveSpec,
    add_contents: impl FnOnce(&mut egui::Ui, Rect),
) {
    let avail = ui.available_rect_before_wrap();
    if spec.should_scroll(avail.height(), min_comfortable_height) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let target_w = (avail.width() - 10.0).max(200.0);
                let target_h = min_comfortable_height.max(avail.height());
                let (virtual_rect, _) =
                    ui.allocate_exact_size(Vec2::new(target_w, target_h), egui::Sense::hover());
                let framed = content_frame(virtual_rect, spec);
                let _ = clipped_region(ui, framed, |ui| add_contents(ui, framed));
            });
    } else {
        let framed = content_frame(avail, spec);
        let _ = clipped_region(ui, framed, |ui| add_contents(ui, framed));
    }
}

/// Global text-collision guard: reserves right-side monospace value width + `10.0 pt` clearance
/// first, then truncates the left label with `…` via `egui::Galley` if needed.
#[allow(clippy::too_many_arguments)]
pub fn paint_label_and_value(
    ui: &egui::Ui,
    rect: Rect,
    label: &str,
    label_font: FontId,
    label_color: Color32,
    value: &str,
    value_font: FontId,
    value_color: Color32,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    let painter = ui.painter_at(rect);
    let val_galley = ui.fonts(|f| f.layout_no_wrap(value.to_string(), value_font, value_color));
    let val_w = val_galley.size().x;
    let val_pos = Pos2::new(
        (rect.max.x - val_w).max(rect.min.x),
        rect.center().y - val_galley.size().y * 0.5,
    );
    painter.galley(val_pos, val_galley, value_color);

    let max_label_w = (rect.width() - val_w - 10.0).max(0.0);
    if max_label_w < 8.0 {
        return;
    }

    let mut job = egui::text::LayoutJob::single_section(
        label.to_string(),
        egui::TextFormat::simple(label_font, label_color),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_label_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let label_galley = ui.fonts(|f| f.layout_job(job));
    let label_pos = Pos2::new(rect.min.x, rect.center().y - label_galley.size().y * 0.5);
    painter.galley(label_pos, label_galley, label_color);
}

pub fn paint_clipped_card(
    ui: &mut egui::Ui,
    rect: Rect,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    crate::tuf_v6::obsidian_panel(ui, rect, |ui| {
        crate::tuf_v6::section_header(ui, title, 1.0);
        ui.add_space(4.0);
        add_contents(ui);
    });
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

/// Precomputes `N` log-spaced `20 Hz..20 kHz` Bode response samples in a single stack pass
/// (constructing each `CytomicSvf` once instead of `16 × N` times).
pub fn sample_bode_curve<const N: usize>(
    bands: &[BandParams; MAX_BANDS],
    sample_rate: f64,
    bypass: bool,
) -> [f32; N] {
    let mut out = [0.0_f32; N];
    if bypass || N == 0 {
        return out;
    }
    let mut svfs = [CytomicSvf::new(); MAX_BANDS];
    let mut active_count = 0usize;
    for p in bands {
        if p.enabled && !matches!(p.kind, FilterKind::Bypass) {
            svfs[active_count].set_params(*p, sample_rate);
            active_count += 1;
        }
    }
    if active_count == 0 {
        return out;
    }

    let f_min = 20.0_f64;
    let f_max = 20_000.0_f64;
    let ratio = f_max / f_min;
    let denom = (N.saturating_sub(1)).max(1) as f64;
    for (idx, slot) in out.iter_mut().enumerate() {
        let t = (idx as f64) / denom;
        let freq = f_min * ratio.powf(t);
        let mut total_db = 0.0_f64;
        for svf in &svfs[..active_count] {
            total_db += svf.magnitude_db(freq, sample_rate);
        }
        *slot = total_db as f32;
    }
    out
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
        CornerRadius::same(StudioTheme::CONTROL_RADIUS),
        StudioTheme::BG_WELL,
        Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE),
        StrokeKind::Inside,
    );

    let plot = rect.shrink2(Vec2::new(8.0, 8.0));
    let f_min = 20.0_f64;
    let f_max = 20_000.0_f64;
    let log_span = (f_max / f_min).ln();

    for &hz in &[
        50.0_f64, 100.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
    ] {
        let t = ((hz / f_min).ln() / log_span) as f32;
        let x = plot.min.x + t * plot.width();
        painter.line_segment(
            [Pos2::new(x, plot.min.y), Pos2::new(x, plot.max.y)],
            Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE),
        );
    }
    let zero_y = plot.center().y;
    painter.line_segment(
        [Pos2::new(plot.min.x, zero_y), Pos2::new(plot.max.x, zero_y)],
        Stroke::new(1.0_f32, StudioTheme::TEXT_MUTED),
    );

    const PTS: usize = 64;
    let dbs = sample_bode_curve::<PTS>(bands, sample_rate, bypass);
    let mut pts = [Pos2::ZERO; PTS];
    for (idx, pt) in pts.iter_mut().enumerate() {
        let t = (idx as f32) / ((PTS - 1) as f32);
        let db = dbs[idx].clamp(-12.0, 12.0);
        let x = plot.min.x + t * plot.width();
        let y_norm = (12.0 - db) / 24.0;
        *pt = Pos2::new(x, plot.min.y + y_norm * plot.height());
    }

    let trace_color = if bypass {
        StudioTheme::TEXT_MUTED
    } else {
        StudioTheme::AMBER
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
        let txt = format!("{label}: {dbfs:+5.1} dBFS");
        ui.label(egui::RichText::new(txt).font(FontId::monospace(12.0)));
        let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(140.0, 10.0), egui::Sense::hover());
        let p = ui.painter_at(bar_rect);
        p.rect_filled(bar_rect, CornerRadius::same(2), StudioTheme::BG_CONTROL);
        let fill_w = bar_rect.width() * peak;
        let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
        let col = if peak > 0.944 {
            StudioTheme::ROSE
        } else {
            StudioTheme::EMERALD
        };
        p.rect_filled(fill_rect, CornerRadius::same(2), col);
        p.text(
            Pos2::new(bar_rect.max.x - 2.0, bar_rect.center().y),
            Align2::RIGHT_CENTER,
            "",
            FontId::monospace(9.0),
            StudioTheme::TEXT_MUTED,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responsive_rects_never_overlap_across_viewports() {
        let cases = [
            (760.0, 760.0, ResponsiveTier::Compact, true, 1),
            (960.0, 540.0, ResponsiveTier::Standard, false, 2),
            (1040.0, 680.0, ResponsiveTier::Standard, false, 2),
            (1536.0, 864.0, ResponsiveTier::Expanded, false, 2),
            (1920.0, 1080.0, ResponsiveTier::Ultrawide, false, 2),
            (2560.0, 1440.0, ResponsiveTier::Ultrawide, false, 2),
        ];
        for (w, h, exp_tier, exp_collapsed, exp_cols) in cases {
            let vp = Vec2::new(w, h);
            let spec = ResponsiveSpec::from_viewport(vp, None);
            assert_eq!(spec.tier, exp_tier);
            assert_eq!(spec.sidebar_collapsed, exp_collapsed);
            assert_eq!(spec.bento_cols, exp_cols);

            let content_bounds = Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new((w - spec.sidebar_width).max(200.0), h),
            );
            let framed = content_frame(content_bounds, spec);
            if matches!(exp_tier, ResponsiveTier::Ultrawide) {
                assert!(framed.width() <= ULTRAWIDE_MAX_WIDTH + 0.01);
                assert!(framed.height() <= ULTRAWIDE_MAX_HEIGHT + 0.01);
            }

            let cols = split_cols_array(framed, [0.38, 0.62], spec.gap);
            assert!(cols[0].max.x <= cols[1].min.x + 0.01);
            assert!(cols[1].max.x <= framed.max.x + 0.01);
            assert!(cols[0].width() > 0.0 && cols[1].width() > 0.0);

            let grid = grid_2x2(cols[1], spec.gap);
            assert!(grid[0].max.x <= grid[1].min.x + 0.01);
            assert!(grid[0].max.y <= grid[2].min.y + 0.01);
            assert!(grid[2].max.x <= grid[3].min.x + 0.01);
        }

        // Height-aware auto-scroll engages on short 960x540 windows and Compact snap
        let short_spec = ResponsiveSpec::from_viewport(Vec2::new(960.0, 540.0), None);
        assert!(short_spec.should_scroll(468.0, 620.0));
        let full_spec = ResponsiveSpec::from_viewport(Vec2::new(1536.0, 864.0), None);
        assert!(!full_spec.should_scroll(792.0, 620.0));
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

        let curve = sample_bode_curve::<64>(&bands, 48_000.0, false);
        let max_db = curve.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!((max_db - 6.0).abs() < 0.25);
    }
}
