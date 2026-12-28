#![allow(dead_code)]

use crate::theme::StudioTheme;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};
use std::f32::consts::PI;

/// Studio-lit procedural **UGREEN Studio Max5s (`HP208`)** headphone visual with concentric
/// acoustic wave halo, matte obsidian headband with top specular sheen, and brushed yokes.
pub fn max5s_hero_headphone_visual(
    ui: &egui::Ui,
    rect: Rect,
    anc_level: Option<u8>,
    ldac_active: bool,
    overdrive_active: bool,
) {
    if rect.width() < 40.0 || rect.height() < 40.0 {
        return;
    }
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let unit = rect.width().min(rect.height());
    let radius = (unit * 0.34).clamp(16.0, 92.0);

    let aura_col = if overdrive_active {
        StudioTheme::EMBER
    } else if ldac_active {
        StudioTheme::EMERALD
    } else if anc_level.is_some() {
        StudioTheme::SKY
    } else {
        StudioTheme::AMBER
    };

    // Soft studio radial floor shadow + ambient glow
    for step in (1..=4).rev() {
        let f = (step as f32) / 4.0;
        let alpha = ((1.0 - f * 0.72) * 26.0) as u8;
        painter.circle_filled(
            center,
            radius * (0.95 + f * 0.65),
            StudioTheme::with_alpha(aura_col, alpha),
        );
    }

    // Concentric acoustic / ANC wave halo rings
    let ring_count = if anc_level.is_some() || ldac_active {
        3
    } else {
        1
    };
    for r_idx in 0..ring_count {
        let ring_r = radius * (1.08 + (r_idx as f32) * 0.16);
        let alpha = (68_i32 - r_idx * 18).max(16) as u8;
        painter.circle_stroke(
            center,
            ring_r,
            Stroke::new(1.1_f32, StudioTheme::with_alpha(aura_col, alpha)),
        );
    }

    // Headband outer arch (17 points from -155 deg to -25 deg)
    const ARC_PTS: usize = 19;
    let mut band_pts = Vec::with_capacity(ARC_PTS);
    let mut sheen_pts = Vec::with_capacity(ARC_PTS);
    for i in 0..ARC_PTS {
        let t = (i as f32) / ((ARC_PTS - 1) as f32);
        let angle = PI * (1.08 + t * 0.84); // spans upper semi-circle cleanly
        let x = center.x + angle.cos() * (radius * 0.84);
        let y = center.y + angle.sin() * (radius * 0.88) + radius * 0.08;
        band_pts.push(Pos2::new(x, y));
        sheen_pts.push(Pos2::new(x, y - (radius * 0.06).max(1.2)));
    }
    let band_thick = (radius * 0.16).clamp(3.0, 12.0);
    painter.add(Shape::line(
        band_pts.clone(),
        Stroke::new(band_thick, Color32::from_rgb(0x1B, 0x20, 0x2B)),
    ));
    painter.add(Shape::line(
        sheen_pts,
        Stroke::new((band_thick * 0.22).max(1.0), StudioTheme::SHEEN_TOP),
    ));

    // Brushed gunmetal yokes + oval over-ear cups
    let cup_w = (radius * 0.36).clamp(8.0, 30.0);
    let cup_h = (radius * 0.64).clamp(14.0, 52.0);
    let cup_y = center.y + radius * 0.22;
    let left_cup = Rect::from_center_size(
        Pos2::new(center.x - radius * 0.72, cup_y),
        Vec2::new(cup_w, cup_h),
    );
    let right_cup = Rect::from_center_size(
        Pos2::new(center.x + radius * 0.72, cup_y),
        Vec2::new(cup_w, cup_h),
    );

    let yoke_stroke = Stroke::new((radius * 0.05).clamp(1.2, 3.0), StudioTheme::BORDER_STRONG);
    painter.line_segment(
        [
            Pos2::new(left_cup.center().x, center.y - radius * 0.16),
            Pos2::new(left_cup.center().x, left_cup.min.y + 2.0),
        ],
        yoke_stroke,
    );
    painter.line_segment(
        [
            Pos2::new(right_cup.center().x, center.y - radius * 0.16),
            Pos2::new(right_cup.center().x, right_cup.min.y + 2.0),
        ],
        yoke_stroke,
    );

    for cup in [left_cup, right_cup] {
        // Cushion inner shadow
        painter.rect_filled(
            cup.expand(1.2),
            CornerRadius::same((cup_w * 0.45) as u8),
            StudioTheme::BG_WELL,
        );
        // Matte obsidian cup shell
        painter.rect(
            cup,
            CornerRadius::same((cup_w * 0.42) as u8),
            Color32::from_rgb(0x18, 0x1D, 0x28),
            Stroke::new(1.1_f32, StudioTheme::BORDER_STRONG),
            StrokeKind::Inside,
        );
        // Subtle acoustic accent strip along outer cup rim
        let trim = Rect::from_center_size(
            cup.center(),
            Vec2::new(
                (cup.width() * 0.42).max(2.0),
                (cup.height() * 0.56).max(4.0),
            ),
        );
        painter.rect_stroke(
            trim,
            CornerRadius::same((trim.width() * 0.45) as u8),
            Stroke::new(1.0_f32, StudioTheme::with_alpha(aura_col, 150)),
            StrokeKind::Inside,
        );
    }

    // Status LED on right earcup base
    painter.circle_filled(
        Pos2::new(
            right_cup.center().x,
            right_cup.max.y - (cup_h * 0.18).max(3.0),
        ),
        (radius * 0.045).clamp(1.5, 3.2),
        aura_col,
    );

    if unit >= 110.0 {
        let caption = if let Some(lvl) = anc_level {
            format!("MAX5S · ANC L{lvl}")
        } else if ldac_active {
            "MAX5S · LDAC 990K".to_string()
        } else {
            "UGREEN MAX5S".to_string()
        };
        painter.text(
            Pos2::new(center.x, rect.max.y - 10.0),
            Align2::CENTER_CENTER,
            caption,
            FontId::monospace(10.0),
            StudioTheme::TEXT_MUTED,
        );
    }
}

/// Studio-lit procedural **ASUS TUF Gaming A15** silhouette scaled cleanly to `rect`.
pub fn tuf_hero_laptop_visual(ui: &egui::Ui, rect: Rect) {
    if rect.width() < 80.0 || rect.height() < 60.0 {
        return;
    }
    let painter = ui.painter_at(rect);
    let w = (rect.width() * 0.74)
        .clamp(170.0, 360.0)
        .min(rect.width() - 12.0);
    let h = (w * 0.62).min(rect.height() - 12.0);
    let laptop = Rect::from_center_size(rect.center(), Vec2::new(w, h));

    // Radial floor shadow + warm amber desk bounce
    let floor_c = Pos2::new(laptop.center().x, laptop.max.y - h * 0.06);
    painter.circle_filled(
        floor_c,
        w * 0.32,
        StudioTheme::with_alpha(StudioTheme::AMBER, 16),
    );
    painter.rect_filled(
        Rect::from_center_size(floor_c, Vec2::new(w * 0.96, h * 0.10)),
        CornerRadius::same(8),
        Color32::from_rgba_unmultiplied(0, 0, 0, 120),
    );

    // Lid / display bezel
    let lid = Rect::from_min_max(
        Pos2::new(laptop.min.x + w * 0.08, laptop.min.y),
        Pos2::new(laptop.max.x - w * 0.08, laptop.min.y + h * 0.64),
    );
    painter.rect(
        lid,
        CornerRadius::same(6),
        Color32::from_rgb(0x16, 0x1A, 0x24),
        Stroke::new(1.2_f32, StudioTheme::BORDER_STRONG),
        StrokeKind::Inside,
    );
    painter.line_segment(
        [
            Pos2::new(lid.min.x + 6.0, lid.min.y + 1.0),
            Pos2::new(lid.max.x - 6.0, lid.min.y + 1.0),
        ],
        Stroke::new(1.0_f32, StudioTheme::SHEEN_TOP),
    );

    // Obsidian display glass + diagonal gold TUF geometric facets
    let glass = lid.shrink(5.0);
    painter.rect_filled(glass, CornerRadius::same(3), StudioTheme::BG_WELL);
    let facet = vec![
        Pos2::new(glass.min.x + glass.width() * 0.18, glass.max.y),
        Pos2::new(glass.min.x + glass.width() * 0.48, glass.min.y),
        Pos2::new(glass.min.x + glass.width() * 0.64, glass.min.y),
        Pos2::new(glass.min.x + glass.width() * 0.34, glass.max.y),
    ];
    painter.add(Shape::convex_polygon(
        facet,
        StudioTheme::with_alpha(StudioTheme::AMBER, 24),
        Stroke::NONE,
    ));
    painter.text(
        glass.center(),
        Align2::CENTER_CENTER,
        "TUF",
        FontId::monospace((w * 0.085).clamp(13.0, 26.0)),
        StudioTheme::with_alpha(StudioTheme::AMBER_BRIGHT, 210),
    );

    // Hinge & status LEDs
    let hinge_y = lid.max.y + 3.0;
    for i in 0..3 {
        painter.circle_filled(
            Pos2::new(laptop.center().x - 8.0 + (i as f32) * 8.0, hinge_y),
            1.4,
            if i == 0 {
                StudioTheme::EMERALD
            } else {
                StudioTheme::AMBER
            },
        );
    }

    // Trapezoidal backlit keyboard deck with highlighted #FFC43D WASD cluster
    let deck_top_y = lid.max.y + 6.0;
    let deck_bot_y = laptop.max.y - h * 0.06;
    let deck_poly = vec![
        Pos2::new(lid.min.x, deck_top_y),
        Pos2::new(lid.max.x, deck_top_y),
        Pos2::new(laptop.max.x, deck_bot_y),
        Pos2::new(laptop.min.x, deck_bot_y),
    ];
    painter.add(Shape::convex_polygon(
        deck_poly,
        Color32::from_rgb(0x14, 0x18, 0x22),
        Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG),
    ));

    let kbd = Rect::from_min_max(
        Pos2::new(lid.min.x + w * 0.06, deck_top_y + 5.0),
        Pos2::new(lid.max.x - w * 0.06, deck_bot_y - 6.0),
    );
    let cols = 12usize;
    let rows = 3usize;
    let cell_w = kbd.width() / (cols as f32);
    let cell_h = kbd.height() / (rows as f32);
    for r in 0..rows {
        for c in 0..cols {
            let is_wasd = (r == 0 && c == 2) || (r == 1 && (1..=3).contains(&c));
            let key_rect = Rect::from_min_size(
                Pos2::new(
                    kbd.min.x + (c as f32) * cell_w + 1.0,
                    kbd.min.y + (r as f32) * cell_h + 1.0,
                ),
                Vec2::new((cell_w - 2.0).max(2.0), (cell_h - 2.0).max(2.0)),
            );
            painter.rect_filled(
                key_rect,
                CornerRadius::same(1),
                if is_wasd {
                    StudioTheme::AMBER_BRIGHT
                } else {
                    StudioTheme::with_alpha(StudioTheme::AMBER, 55)
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hero_visuals_paint_cleanly_at_compact_and_ultrawide_sizes() {
        let ctx = egui::Context::default();
        for (w, h) in [(160.0_f32, 120.0), (540.0, 380.0)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let r = Rect::from_min_size(Pos2::new(4.0, 4.0), Vec2::new(w - 8.0, h - 8.0));
                    max5s_hero_headphone_visual(ui, r, Some(5), true, false);
                    tuf_hero_laptop_visual(ui, r);
                });
            });
        }
    }
}
