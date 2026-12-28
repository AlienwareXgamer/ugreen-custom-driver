#![allow(dead_code)]

use crate::layout::{clipped_region, paint_label_and_value};
use crate::theme::{
    BadgeTone, StudioTheme, font_body, font_card_title, font_eyebrow, font_micro, font_mono_metric,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Mesh, Pos2, Rect, Response, Sense,
    Shape, Stroke, StrokeKind, Vec2,
};

const ANIM_DURATION_S: f32 = 0.14;

/// Elevated matte obsidian panel with `1 px` hairline frame and `1 px` top specular sheen.
pub fn obsidian_panel<R>(
    ui: &mut egui::Ui,
    rect: Rect,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    if rect.width() < 10.0 || rect.height() < 10.0 {
        return None;
    }
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        CornerRadius::same(StudioTheme::PANEL_RADIUS),
        StudioTheme::BG_PANEL,
        Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE),
        StrokeKind::Inside,
    );
    // Crisp 1 px studio specular highlight along top inner edge
    let sheen_y = rect.min.y + 1.0;
    painter.line_segment(
        [
            Pos2::new(rect.min.x + 8.0, sheen_y),
            Pos2::new(rect.max.x - 8.0, sheen_y),
        ],
        Stroke::new(1.0_f32, StudioTheme::SHEEN_TOP),
    );

    let inner = rect.shrink2(Vec2::new(14.0, 12.0));
    clipped_region(ui, inner, add_contents)
}

/// Recessed obsidian plot/control well (`#090B0F` + hairline rim).
pub fn well_frame(ui: &egui::Ui, rect: Rect) {
    if rect.width() < 6.0 || rect.height() < 6.0 {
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
}

/// Paints signature geometric triple-slash (`\\\`) TUF accent bars.
pub fn paint_triple_slash(painter: &egui::Painter, pos: Pos2, height: f32, color: Color32) {
    let slant = height * 0.34;
    let bar_w = (height * 0.17).clamp(1.6, 3.0);
    let step = bar_w * 2.15;
    for i in 0..3 {
        let x0 = pos.x + (i as f32) * step;
        let pts = vec![
            Pos2::new(x0, pos.y),
            Pos2::new(x0 + bar_w, pos.y),
            Pos2::new(x0 + bar_w + slant, pos.y + height),
            Pos2::new(x0 + slant, pos.y + height),
        ];
        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// Renders a crisp section header (`\\\ Title`) with procedural triple-slash geometry.
pub fn section_header(ui: &mut egui::Ui, title: &str, font_scale: f32) {
    ui.horizontal(|ui| {
        let slash_h = (12.0 * font_scale).clamp(10.0, 14.0);
        let (slash_rect, _) =
            ui.allocate_exact_size(Vec2::new(slash_h * 1.45, slash_h), Sense::hover());
        paint_triple_slash(
            &ui.painter_at(slash_rect),
            slash_rect.min,
            slash_h,
            StudioTheme::AMBER,
        );
        ui.label(
            egui::RichText::new(title)
                .font(font_eyebrow(font_scale))
                .color(StudioTheme::TEXT_PRIMARY)
                .strong(),
        );
    });
}

/// `36 pt` sidebar navigation item with horizontal amber `egui::Mesh` wash + `2.5 px` edge bar.
#[allow(clippy::too_many_arguments)]
pub fn sidebar_nav_item(
    ui: &mut egui::Ui,
    id: Id,
    icon: &str,
    label: &str,
    active: bool,
    collapsed: bool,
    badge: Option<&str>,
    accent: Color32,
    font_scale: f32,
) -> Response {
    let desired = Vec2::new(ui.available_width().max(40.0), 36.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let active_t = ui
        .ctx()
        .animate_bool_with_time(id.with("act"), active, ANIM_DURATION_S);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hov"), resp.hovered(), ANIM_DURATION_S);

    let painter = ui.painter_at(rect);
    if hover_t > 0.01 && active_t < 0.99 {
        painter.rect_filled(
            rect,
            CornerRadius::same(StudioTheme::CONTROL_RADIUS),
            StudioTheme::with_alpha(StudioTheme::BG_HOVER, (hover_t * 210.0) as u8),
        );
    }

    if active_t > 0.01 {
        let left_alpha = (58.0 * active_t) as u8;
        let mut mesh = Mesh::default();
        let c_left = StudioTheme::with_alpha(accent, left_alpha);
        let c_right = StudioTheme::with_alpha(accent, 0);
        mesh.colored_vertex(rect.left_top(), c_left);
        mesh.colored_vertex(rect.right_top(), c_right);
        mesh.colored_vertex(rect.right_bottom(), c_right);
        mesh.colored_vertex(rect.left_bottom(), c_left);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(Shape::mesh(mesh));

        let bar_rect = Rect::from_min_size(
            Pos2::new(rect.min.x, rect.min.y + 4.0),
            Vec2::new(2.5, (rect.height() - 8.0).max(4.0)),
        );
        painter.rect_filled(
            bar_rect,
            CornerRadius::same(2),
            StudioTheme::with_alpha(StudioTheme::AMBER_BRIGHT, (255.0 * active_t) as u8),
        );
    }

    if resp.has_focus() {
        painter.rect_stroke(
            rect,
            CornerRadius::same(StudioTheme::CONTROL_RADIUS),
            Stroke::new(1.5_f32, StudioTheme::AMBER_BRIGHT),
            StrokeKind::Inside,
        );
    }

    let icon_color = if active {
        StudioTheme::AMBER_BRIGHT
    } else if resp.hovered() {
        StudioTheme::TEXT_PRIMARY
    } else {
        StudioTheme::TEXT_SECONDARY
    };

    if collapsed {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon,
            FontId::proportional(16.0 * font_scale),
            icon_color,
        );
        resp = resp.on_hover_text(label);
    } else {
        painter.text(
            Pos2::new(rect.min.x + 14.0, rect.center().y),
            Align2::LEFT_CENTER,
            icon,
            FontId::proportional(15.0 * font_scale),
            icon_color,
        );
        let text_color = if active || resp.hovered() {
            StudioTheme::TEXT_PRIMARY
        } else {
            StudioTheme::TEXT_SECONDARY
        };
        let label_rect = Rect::from_min_max(
            Pos2::new(rect.min.x + 36.0, rect.min.y),
            Pos2::new(rect.max.x - 10.0, rect.max.y),
        );
        paint_label_and_value(
            ui,
            label_rect,
            label,
            font_body(font_scale),
            text_color,
            badge.unwrap_or(""),
            font_micro(font_scale),
            StudioTheme::AMBER,
        );
    }
    resp
}

/// Collision-guarded razor metric bar (`1 px` `#282C36` rail + `2.5 px` slanted-tip fill + cap tick).
#[allow(clippy::too_many_arguments)]
pub fn razor_metric_bar(
    ui: &mut egui::Ui,
    id: Id,
    label: &str,
    val_str: &str,
    frac: f32,
    marker_opt: Option<f32>,
    accent: Color32,
    font_scale: f32,
) {
    let clamped = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let anim_frac = ui
        .ctx()
        .animate_value_with_time(id, clamped, ANIM_DURATION_S);

    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(60.0), 28.0),
        Sense::hover(),
    );
    let text_rect = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + 17.0));
    paint_label_and_value(
        ui,
        text_rect,
        label,
        font_body(font_scale),
        StudioTheme::TEXT_SECONDARY,
        val_str,
        font_mono_metric(font_scale),
        StudioTheme::TEXT_PRIMARY,
    );

    let painter = ui.painter_at(rect);
    let rail_y = rect.max.y - 4.0;
    painter.line_segment(
        [Pos2::new(rect.min.x, rail_y), Pos2::new(rect.max.x, rail_y)],
        Stroke::new(1.0_f32, StudioTheme::TRACK_BG),
    );

    let fill_w = rect.width() * anim_frac;
    if fill_w > 1.0 {
        let slant = 3.0_f32.min(fill_w * 0.35);
        let top = rail_y - 1.25;
        let bot = rail_y + 1.25;
        let pts = vec![
            Pos2::new(rect.min.x, top),
            Pos2::new(rect.min.x + fill_w, top),
            Pos2::new((rect.min.x + fill_w - slant).max(rect.min.x), bot),
            Pos2::new(rect.min.x, bot),
        ];
        painter.add(Shape::convex_polygon(pts, accent, Stroke::NONE));
    }

    if let Some(marker) = marker_opt
        && marker.is_finite()
    {
        let mx = rect.min.x + rect.width() * marker.clamp(0.0, 1.0);
        let tri = vec![
            Pos2::new(mx, rail_y - 2.0),
            Pos2::new(mx - 3.0, rail_y - 6.0),
            Pos2::new(mx + 3.0, rail_y - 6.0),
        ];
        painter.add(Shape::convex_polygon(
            tri,
            StudioTheme::TEXT_MUTED,
            Stroke::NONE,
        ));
    }
}

/// Bottom-lit operating/overdrive mode tile with vertical floor-to-top `egui::Mesh` glow + `3 px` bar.
#[allow(clippy::too_many_arguments)]
pub fn operating_mode_tile(
    ui: &mut egui::Ui,
    id: Id,
    icon: &str,
    label: &str,
    short_label: &str,
    active: bool,
    accent: Color32,
    rect: Rect,
    font_scale: f32,
) -> Response {
    let mut resp = ui.allocate_rect(rect, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let active_t = ui
        .ctx()
        .animate_bool_with_time(id.with("act"), active, ANIM_DURATION_S);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hov"), resp.hovered(), ANIM_DURATION_S);

    let painter = ui.painter_at(rect);
    let bg = if hover_t > 0.01 && !active {
        StudioTheme::BG_HOVER
    } else {
        StudioTheme::BG_CONTROL
    };
    let border = if active {
        Stroke::new(1.25_f32, accent)
    } else if resp.hovered() {
        Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG)
    } else {
        Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE)
    };
    painter.rect(
        rect,
        CornerRadius::same(StudioTheme::CONTROL_RADIUS),
        bg,
        border,
        StrokeKind::Inside,
    );

    if active_t > 0.01 {
        let mut mesh = Mesh::default();
        let top_c = StudioTheme::with_alpha(accent, 0);
        let bot_c = StudioTheme::with_alpha(accent, (74.0 * active_t) as u8);
        mesh.colored_vertex(rect.left_top(), top_c);
        mesh.colored_vertex(rect.right_top(), top_c);
        mesh.colored_vertex(rect.right_bottom(), bot_c);
        mesh.colored_vertex(rect.left_bottom(), bot_c);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(Shape::mesh(mesh));

        let edge = Rect::from_min_max(
            Pos2::new(rect.min.x + 2.0, rect.max.y - 3.0),
            Pos2::new(rect.max.x - 2.0, rect.max.y),
        );
        painter.rect_filled(edge, CornerRadius::same(1), accent);
        painter.circle_filled(Pos2::new(rect.max.x - 9.0, rect.min.y + 9.0), 2.5, accent);
    }

    if resp.has_focus() {
        painter.rect_stroke(
            rect,
            CornerRadius::same(StudioTheme::CONTROL_RADIUS),
            Stroke::new(1.5_f32, StudioTheme::AMBER_BRIGHT),
            StrokeKind::Inside,
        );
    }

    let text_col = if active {
        Color32::WHITE
    } else if resp.hovered() {
        StudioTheme::TEXT_PRIMARY
    } else {
        StudioTheme::TEXT_SECONDARY
    };
    let shown = if rect.width() < 110.0 {
        short_label
    } else {
        label
    };
    painter.text(
        Pos2::new(rect.center().x, rect.center().y - 9.0),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(16.0 * font_scale),
        if active { accent } else { text_col },
    );
    painter.text(
        Pos2::new(rect.center().x, rect.center().y + 11.0),
        Align2::CENTER_CENTER,
        shown,
        font_body(font_scale),
        text_col,
    );
    resp
}

/// Collision-guarded key-value telemetry row for Systems Monitor cells.
pub fn monitor_kv_row(
    ui: &mut egui::Ui,
    key: &str,
    val: &str,
    val_color: Color32,
    font_scale: f32,
) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(40.0), 18.0),
        Sense::hover(),
    );
    paint_label_and_value(
        ui,
        rect,
        key,
        font_body(font_scale),
        StudioTheme::TEXT_SECONDARY,
        val,
        font_mono_metric(font_scale),
        val_color,
    );
}

/// Selectable studio option tile (`54–72 pt` hit area) with unambiguous active stroke & dot.
#[allow(clippy::too_many_arguments)]
pub fn option_tile(
    ui: &mut egui::Ui,
    title: &str,
    sub: &str,
    selected: bool,
    accent: Color32,
    rect: Rect,
    font_scale: f32,
) -> Response {
    let mut resp = ui.allocate_rect(rect, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter_at(rect);

    let fill = if selected {
        StudioTheme::selected_fill(accent)
    } else if resp.hovered() {
        StudioTheme::BG_HOVER
    } else {
        StudioTheme::BG_CONTROL
    };
    let stroke = if selected {
        Stroke::new(1.25_f32, accent)
    } else if resp.hovered() {
        Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG)
    } else {
        Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE)
    };
    painter.rect(
        rect,
        CornerRadius::same(StudioTheme::CONTROL_RADIUS),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    if selected {
        painter.circle_filled(Pos2::new(rect.max.x - 10.0, rect.min.y + 10.0), 2.5, accent);
    }

    let inner = rect.shrink2(Vec2::new(10.0, 8.0));
    painter.text(
        Pos2::new(inner.min.x, inner.min.y + 7.0),
        Align2::LEFT_CENTER,
        title,
        font_card_title(font_scale),
        if selected {
            Color32::WHITE
        } else {
            StudioTheme::TEXT_PRIMARY
        },
    );
    painter.text(
        Pos2::new(inner.min.x, inner.max.y - 7.0),
        Align2::LEFT_CENTER,
        sub,
        font_micro(font_scale),
        StudioTheme::TEXT_SECONDARY,
    );
    resp
}

/// Recessed segmented control returning `Some(new_val)` when clicked.
pub fn segmented_bar<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    _id: Id,
    current: T,
    items: &[(&str, T)],
    accent: Color32,
    font_scale: f32,
) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let avail_w = ui.available_width().max(120.0);
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 30.0), Sense::hover());
    well_frame(ui, track_rect);

    let inner = track_rect.shrink(3.0);
    let seg_w = inner.width() / (items.len() as f32);
    let mut picked = None;

    for (idx, &(label, value)) in items.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(inner.min.x + (idx as f32) * seg_w, inner.min.y),
            Vec2::new(seg_w, inner.height()),
        );
        let resp = ui
            .allocate_rect(seg_rect, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let selected = current == value;
        let painter = ui.painter_at(seg_rect);
        if selected {
            painter.rect(
                seg_rect,
                CornerRadius::same(4),
                StudioTheme::selected_fill(accent),
                Stroke::new(1.0_f32, accent),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            painter.rect_filled(seg_rect, CornerRadius::same(4), StudioTheme::BG_HOVER);
        }
        painter.text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            label,
            font_body(font_scale),
            if selected {
                Color32::WHITE
            } else {
                StudioTheme::TEXT_SECONDARY
            },
        );
        if resp.clicked() && !selected {
            picked = Some(value);
        }
    }
    picked
}

/// Inline underlined sub-tabs (`2 px` bottom accent underline on active tab).
pub fn underlined_subtabs<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    _id: Id,
    current: T,
    tabs: &[(&str, T)],
    accent: Color32,
    font_scale: f32,
) -> Option<T> {
    let mut picked = None;
    let avail_w = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = if avail_w < 540.0 { 10.0 } else { 18.0 };
        for &(label, val) in tabs {
            let active = current == val;
            let font = font_card_title(font_scale);
            let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), accent));
            let (rect, mut resp) =
                ui.allocate_exact_size(Vec2::new(galley.size().x + 8.0, 28.0), Sense::click());
            resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let painter = ui.painter_at(rect);
            let col = if active {
                StudioTheme::TEXT_PRIMARY
            } else if resp.hovered() {
                StudioTheme::AMBER_BRIGHT
            } else {
                StudioTheme::TEXT_SECONDARY
            };
            painter.text(
                Pos2::new(rect.center().x, rect.center().y - 2.0),
                Align2::CENTER_CENTER,
                label,
                font,
                col,
            );
            if active {
                painter.line_segment(
                    [
                        Pos2::new(rect.min.x, rect.max.y - 1.5),
                        Pos2::new(rect.max.x, rect.max.y - 1.5),
                    ],
                    Stroke::new(2.0_f32, accent),
                );
            }
            if resp.clicked() && !active {
                picked = Some(val);
            }
        }
    });
    picked
}

/// Smoothly animated `38 × 20 pt` pill toggle settling to `0 Hz` idle after `0.14 s`.
pub fn pill_toggle(
    ui: &mut egui::Ui,
    id: Id,
    checked: &mut bool,
    label: &str,
    accent: Color32,
    font_scale: f32,
) -> Response {
    let mut toggled = false;
    let resp = ui
        .horizontal(|ui| {
            let (switch_rect, mut r) =
                ui.allocate_exact_size(Vec2::new(38.0, 20.0), Sense::click());
            r = r.on_hover_cursor(CursorIcon::PointingHand);
            if r.clicked() {
                *checked = !*checked;
                toggled = true;
            }
            let anim = ui
                .ctx()
                .animate_bool_with_time(id, *checked, ANIM_DURATION_S);
            let painter = ui.painter_at(switch_rect);
            let track_fill = if *checked {
                StudioTheme::with_alpha(accent, 90)
            } else {
                StudioTheme::BG_WELL
            };
            let track_stroke = if *checked {
                Stroke::new(1.0_f32, accent)
            } else {
                Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG)
            };
            painter.rect(
                switch_rect,
                CornerRadius::same(10),
                track_fill,
                track_stroke,
                StrokeKind::Inside,
            );
            let thumb_x = egui::lerp(
                (switch_rect.min.x + 10.0)..=(switch_rect.max.x - 10.0),
                anim,
            );
            let thumb_col = if *checked {
                accent
            } else {
                StudioTheme::TEXT_SECONDARY
            };
            painter.circle_filled(Pos2::new(thumb_x, switch_rect.center().y), 6.5, thumb_col);

            let lbl_resp = ui
                .add(
                    egui::Label::new(
                        egui::RichText::new(label)
                            .font(font_body(font_scale))
                            .color(StudioTheme::TEXT_PRIMARY),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if lbl_resp.clicked() {
                *checked = !*checked;
                toggled = true;
            }
            r.union(lbl_resp)
        })
        .inner;
    let _ = toggled;
    resp
}

/// Filled slider row (`trailing_fill(true)`) with tabular value readout and clickable preset chips.
#[allow(clippy::too_many_arguments)]
pub fn filled_slider_row(
    ui: &mut egui::Ui,
    _id: Id,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
    presets: &[(f32, &str)],
    accent: Color32,
    font_scale: f32,
) -> bool {
    let mut changed = false;
    let val_str = format!("{value:.1}{suffix}");
    let (hdr_rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(80.0), 18.0),
        Sense::hover(),
    );
    paint_label_and_value(
        ui,
        hdr_rect,
        label,
        font_body(font_scale),
        StudioTheme::TEXT_SECONDARY,
        &val_str,
        font_mono_metric(font_scale),
        StudioTheme::TEXT_PRIMARY,
    );

    ui.scope(|ui| {
        ui.visuals_mut().selection.bg_fill = accent;
        let slider = egui::Slider::new(value, range)
            .show_value(false)
            .trailing_fill(true);
        if ui
            .add_sized([ui.available_width().max(80.0), 22.0], slider)
            .changed()
        {
            changed = true;
        }
    });

    if !presets.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for &(preset_val, chip_lbl) in presets {
                let active = (*value - preset_val).abs() < 0.05;
                let btn = egui::Button::new(
                    egui::RichText::new(chip_lbl)
                        .font(font_micro(font_scale))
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
                    .add(btn)
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    *value = preset_val;
                    changed = true;
                }
            }
        });
    }
    changed
}

/// Smooth polyline sparkline with vertical gradient `egui::Mesh` area fade inside a recessed well.
pub fn area_sparkline(
    ui: &egui::Ui,
    rect: Rect,
    samples: &[f32],
    min_val: f32,
    max_val: f32,
    accent: Color32,
) {
    if rect.width() < 16.0 || rect.height() < 16.0 {
        return;
    }
    well_frame(ui, rect);
    if samples.len() < 2 {
        return;
    }

    let plot = rect.shrink2(Vec2::new(4.0, 4.0));
    let span = (max_val - min_val).max(1e-5);
    let count = samples.len().min(64);
    let step_x = plot.width() / ((count - 1) as f32);

    let mut pts = [Pos2::ZERO; 64];
    for i in 0..count {
        let s = samples[samples.len() - count + i];
        let norm = if s.is_finite() {
            ((s - min_val) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        pts[i] = Pos2::new(
            plot.min.x + (i as f32) * step_x,
            plot.max.y - norm * plot.height(),
        );
    }

    let mut mesh = Mesh::default();
    let top_col = StudioTheme::with_alpha(accent, 52);
    let bot_col = StudioTheme::with_alpha(accent, 0);
    for pair in pts[..count].windows(2) {
        let p0 = pair[0];
        let p1 = pair[1];
        let b0 = Pos2::new(p0.x, plot.max.y);
        let b1 = Pos2::new(p1.x, plot.max.y);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(p0, top_col);
        mesh.colored_vertex(p1, top_col);
        mesh.colored_vertex(b1, bot_col);
        mesh.colored_vertex(b0, bot_col);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }

    let painter = ui.painter_at(rect);
    painter.add(Shape::mesh(mesh));
    for pair in pts[..count].windows(2) {
        painter.line_segment([pair[0], pair[1]], Stroke::new(1.5_f32, accent));
    }
}

/// Compact uppercase risk/state pill badge (`ACTIVE`, `ACK`, `INSTANT`, `VANGUARD-SAFE`, etc.).
pub fn meta_badge(ui: &mut egui::Ui, text: &str, tone: BadgeTone, font_scale: f32) {
    let (fill, stroke, fg) = tone.colors();
    let font = font_micro(font_scale);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), fg));
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(galley.size().x + 12.0, (galley.size().y + 6.0).max(18.0)),
        Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0_f32, stroke),
        StrokeKind::Inside,
    );
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
}

/// Compact neutral pill with leading status indicator dot (for top-bar codec/routing status).
pub fn status_dot_pill(
    ui: &mut egui::Ui,
    dot_color: Color32,
    text: &str,
    font_scale: f32,
) -> Response {
    let font = font_micro(font_scale);
    let galley =
        ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), StudioTheme::TEXT_PRIMARY));
    let (rect, mut resp) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 24.0, 24.0), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        CornerRadius::same(12),
        if resp.hovered() {
            StudioTheme::BG_HOVER
        } else {
            StudioTheme::BG_CONTROL
        },
        Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE),
        StrokeKind::Inside,
    );
    painter.circle_filled(
        Pos2::new(rect.min.x + 10.0, rect.center().y),
        3.2,
        dot_color,
    );
    painter.text(
        Pos2::new(rect.min.x + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        StudioTheme::TEXT_PRIMARY,
    );
    resp
}

/// Studio dual-channel vertical ballistic stereo meter (`-60..0 dBFS`) with `CLIP`/`NaN` LEDs.
pub fn vertical_stereo_meter(
    ui: &egui::Ui,
    rect: Rect,
    peak_l_lin: f32,
    peak_r_lin: f32,
    clipper_hits: u64,
    nan_faults: u64,
    font_scale: f32,
) {
    if rect.width() < 36.0 || rect.height() < 60.0 {
        return;
    }
    well_frame(ui, rect);
    let painter = ui.painter_at(rect);
    let inner = rect.shrink2(Vec2::new(8.0, 8.0));

    let led_h = 26.0;
    let meter_area = Rect::from_min_max(
        Pos2::new(inner.min.x, inner.min.y + 14.0),
        Pos2::new(inner.max.x, (inner.max.y - led_h).max(inner.min.y + 24.0)),
    );
    painter.text(
        Pos2::new(inner.center().x, inner.min.y + 5.0),
        Align2::CENTER_CENTER,
        "L    R",
        font_micro(font_scale),
        StudioTheme::TEXT_MUTED,
    );

    let bar_w = ((meter_area.width() - 10.0) * 0.5).clamp(6.0, 18.0);
    let left_x = meter_area.center().x - bar_w - 3.0;
    let right_x = meter_area.center().x + 3.0;

    for (x, raw_lin) in [(left_x, peak_l_lin), (right_x, peak_r_lin)] {
        let bar = Rect::from_min_size(
            Pos2::new(x, meter_area.min.y),
            Vec2::new(bar_w, meter_area.height()),
        );
        painter.rect_filled(bar, CornerRadius::same(2), StudioTheme::BG_CONTROL);
        let lin = if raw_lin.is_finite() {
            raw_lin.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dbfs = if lin > 1e-4 {
            (20.0 * lin.log10()).clamp(-60.0, 0.0)
        } else {
            -60.0
        };
        let norm = (dbfs + 60.0) / 60.0;
        let fill_h = bar.height() * norm;
        if fill_h > 1.0 {
            let fill = Rect::from_min_max(Pos2::new(bar.min.x, bar.max.y - fill_h), bar.max);
            let col = if lin > 0.944 {
                StudioTheme::ROSE
            } else if lin > 0.70 {
                StudioTheme::AMBER
            } else {
                StudioTheme::EMERALD
            };
            painter.rect_filled(fill, CornerRadius::same(2), col);
        }
    }

    // Soft-clip threshold line (T = 0.944 => ~ -0.5 dBFS)
    let clip_norm = (-0.5 + 60.0) / 60.0;
    let clip_y = meter_area.max.y - meter_area.height() * clip_norm;
    painter.line_segment(
        [
            Pos2::new(meter_area.min.x, clip_y),
            Pos2::new(meter_area.max.x, clip_y),
        ],
        Stroke::new(1.0_f32, StudioTheme::with_alpha(StudioTheme::ROSE, 160)),
    );

    let clip_col = if clipper_hits > 0 {
        StudioTheme::ROSE
    } else {
        StudioTheme::TEXT_MUTED
    };
    let nan_col = if nan_faults > 0 {
        StudioTheme::ROSE
    } else {
        StudioTheme::EMERALD
    };
    painter.text(
        Pos2::new(inner.center().x, inner.max.y - 14.0),
        Align2::CENTER_CENTER,
        if clipper_hits > 0 { "CLIP!" } else { "CLIP 0" },
        font_micro(font_scale),
        clip_col,
    );
    painter.text(
        Pos2::new(inner.center().x, inner.max.y - 3.0),
        Align2::CENTER_CENTER,
        if nan_faults > 0 { "NaN!" } else { "NaN: 0" },
        font_micro(font_scale),
        nan_col,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_widgets_render_headlessly_without_panics() {
        let ctx = egui::Context::default();
        for (w, h) in [(760.0_f32, 760.0), (1920.0, 1080.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let panel = Rect::from_min_size(Pos2::new(16.0, 16.0), Vec2::new(420.0, 320.0));
                    let _ = obsidian_panel(ui, panel, |ui| {
                        section_header(ui, "Systems Monitor", 1.0);
                        let _ = sidebar_nav_item(
                            ui,
                            Id::new("nav_home"),
                            egui_phosphor::regular::HOUSE,
                            "Home",
                            true,
                            false,
                            Some("1"),
                            StudioTheme::AMBER,
                            1.0,
                        );
                        razor_metric_bar(
                            ui,
                            Id::new("bar_ldac"),
                            "LDAC Bitrate Very Long Truncated Label",
                            "990 kbps",
                            0.92,
                            Some(0.85),
                            StudioTheme::AMBER,
                            1.0,
                        );
                        monitor_kv_row(ui, "RF Band", "5 GHz Clean", StudioTheme::EMERALD, 1.0);
                        let mut on = true;
                        let _ = pill_toggle(
                            ui,
                            Id::new("tog"),
                            &mut on,
                            "Auto-LDAC",
                            StudioTheme::AMBER,
                            1.0,
                        );
                        let mut val = 3.0_f32;
                        let _ = filled_slider_row(
                            ui,
                            Id::new("drv"),
                            "Acoustic Drive",
                            &mut val,
                            0.0..=6.0,
                            " dB",
                            &[(0.0, "0 dB"), (3.0, "+3 dB")],
                            StudioTheme::EMBER,
                            1.0,
                        );
                        let _ = segmented_bar(
                            ui,
                            Id::new("seg"),
                            1u8,
                            &[("Off", 0), ("Hi-Res", 1), ("Gaming", 2)],
                            StudioTheme::AMBER,
                            1.0,
                        );
                        let _ = underlined_subtabs(
                            ui,
                            Id::new("sub"),
                            0u8,
                            &[("EQ Studio", 0), ("Overdrive", 1)],
                            StudioTheme::AMBER,
                            1.0,
                        );
                        meta_badge(ui, "VANGUARD-SAFE", BadgeTone::VanguardSafe, 1.0);
                        let _ = status_dot_pill(ui, StudioTheme::EMERALD, "LDAC 990k", 1.0);
                    });

                    let tile_rect =
                        Rect::from_min_size(Pos2::new(460.0, 16.0), Vec2::new(140.0, 64.0));
                    let _ = operating_mode_tile(
                        ui,
                        Id::new("mode_hires"),
                        egui_phosphor::regular::HEADPHONES,
                        "Hi-Res 990k",
                        "990k",
                        true,
                        StudioTheme::AMBER,
                        tile_rect,
                        1.0,
                    );
                    let opt_rect =
                        Rect::from_min_size(Pos2::new(460.0, 92.0), Vec2::new(160.0, 56.0));
                    let _ = option_tile(
                        ui,
                        "Reference",
                        "Flat 0 dB",
                        true,
                        StudioTheme::SKY,
                        opt_rect,
                        1.0,
                    );
                    let spark_rect =
                        Rect::from_min_size(Pos2::new(460.0, 160.0), Vec2::new(160.0, 48.0));
                    area_sparkline(
                        ui,
                        spark_rect,
                        &[0.1, 0.3, 0.7, 0.5, 0.85],
                        0.0,
                        1.0,
                        StudioTheme::SKY,
                    );
                    let meter_rect =
                        Rect::from_min_size(Pos2::new(630.0, 16.0), Vec2::new(84.0, 180.0));
                    vertical_stereo_meter(ui, meter_rect, 0.65, 0.96, 2, 0, 1.0);
                });
            });
        }
    }
}
