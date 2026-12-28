use crate::layout::clipped_region;
use crate::theme::{
    StudioTheme, font_body, font_card_title, font_eyebrow, font_micro, font_mono_metric,
};
use crate::tuf_v6::section_header;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Order, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2,
};
use std::collections::VecDeque;

const MAX_LOG_ENTRIES: usize = 120;
const MAX_TOASTS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogSeverity {
    Info,
    Ack,
    Warn,
    Error,
}

impl LogSeverity {
    pub fn color(self) -> Color32 {
        match self {
            Self::Info => StudioTheme::SKY,
            Self::Ack => StudioTheme::EMERALD,
            Self::Warn => StudioTheme::AMBER,
            Self::Error => StudioTheme::ROSE,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Ack => "ACK",
            Self::Warn => "WARN",
            Self::Error => "ERR",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub seq: u64,
    pub severity: LogSeverity,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct ActivityLog {
    entries: VecDeque<LogEntry>,
    next_seq: u64,
}

impl ActivityLog {
    pub fn push(
        &mut self,
        severity: LogSeverity,
        source: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.next_seq = self.next_seq.saturating_add(1);
        if self.entries.len() >= MAX_LOG_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(LogEntry {
            seq: self.next_seq,
            severity,
            source: source.into(),
            message: message.into(),
        });
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn warning_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e.severity, LogSeverity::Warn | LogSeverity::Error))
            .count()
    }

    pub fn iter_recent(&self) -> impl Iterator<Item = &LogEntry> {
        self.entries.iter().rev()
    }
}

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub id: u64,
    pub severity: LogSeverity,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct ToastStack {
    items: VecDeque<ToastItem>,
    next_id: u64,
}

impl ToastStack {
    pub fn push(
        &mut self,
        severity: LogSeverity,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) {
        self.next_id = self.next_id.saturating_add(1);
        if self.items.len() >= MAX_TOASTS {
            self.items.pop_front();
        }
        self.items.push_back(ToastItem {
            id: self.next_id,
            severity,
            title: title.into(),
            detail: detail.into(),
        });
    }

    pub fn dismiss(&mut self, id: u64) {
        self.items.retain(|t| t.id != id);
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollbackDecision {
    None,
    Cancel,
    Confirm,
}

/// Slide-over right-edge Activity Log Drawer replacing raw footer error strings.
pub fn paint_activity_log_drawer(
    ctx: &egui::Context,
    open: &mut bool,
    log: &mut ActivityLog,
    font_scale: f32,
) {
    if !*open {
        return;
    }

    let screen = ctx.screen_rect();
    let drawer_w = (screen.width() * 0.38).clamp(280.0, 380.0);
    let scrim_rect = Rect::from_min_max(
        screen.min,
        Pos2::new((screen.max.x - drawer_w).max(screen.min.x), screen.max.y),
    );
    let drawer_rect = Rect::from_min_max(
        Pos2::new((screen.max.x - drawer_w).max(screen.min.x), screen.min.y),
        screen.max,
    );

    egui::Area::new(Id::new("activity_log_scrim"))
        .order(Order::Foreground)
        .fixed_pos(scrim_rect.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(scrim_rect, Sense::click());
            ui.painter().rect_filled(
                scrim_rect,
                CornerRadius::ZERO,
                Color32::from_black_alpha(135),
            );
            if resp.clicked() {
                *open = false;
            }
        });

    egui::Area::new(Id::new("activity_log_drawer"))
        .order(Order::Foreground)
        .fixed_pos(drawer_rect.min)
        .show(ctx, |ui| {
            let painter = ui.painter_at(drawer_rect);
            painter.rect(
                drawer_rect,
                CornerRadius::ZERO,
                StudioTheme::BG_CHROME,
                Stroke::new(1.0_f32, StudioTheme::BORDER_STRONG),
                StrokeKind::Inside,
            );

            let inner = drawer_rect.shrink2(Vec2::new(14.0, 14.0));
            let _ = clipped_region(ui, inner, |ui| {
                ui.horizontal(|ui| {
                    section_header(ui, "Activity Log", font_scale);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(egui_phosphor::regular::X)
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            *open = false;
                        }
                        if ui
                            .button("Clear")
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            log.clear();
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Confirmed ACKs, write-lock notices, and service diagnostics.",
                    )
                    .font(font_micro(font_scale))
                    .color(StudioTheme::TEXT_MUTED),
                );
                ui.separator();

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if log.len() == 0 {
                            ui.add_space(16.0);
                            ui.label(
                                egui::RichText::new("No activity events recorded yet.")
                                    .font(font_body(font_scale))
                                    .color(StudioTheme::TEXT_MUTED),
                            );
                        } else {
                            for entry in log.iter_recent() {
                                let card_frame = egui::Frame::new()
                                    .fill(StudioTheme::BG_PANEL)
                                    .stroke(Stroke::new(1.0_f32, StudioTheme::BORDER_HAIRLINE))
                                    .corner_radius(CornerRadius::same(StudioTheme::CONTROL_RADIUS))
                                    .inner_margin(egui::Margin::symmetric(10, 8));
                                card_frame.show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "[{}]",
                                                entry.severity.tag()
                                            ))
                                            .font(font_mono_metric(font_scale * 0.9))
                                            .color(entry.severity.color()),
                                        );
                                        ui.label(
                                            egui::RichText::new(&entry.source)
                                                .font(font_card_title(font_scale * 0.92))
                                                .color(StudioTheme::TEXT_PRIMARY),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(format!("#{}", entry.seq))
                                                        .font(font_micro(font_scale))
                                                        .color(StudioTheme::TEXT_MUTED),
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(2.0);
                                    ui.label(
                                        egui::RichText::new(&entry.message)
                                            .font(font_body(font_scale))
                                            .color(StudioTheme::TEXT_SECONDARY),
                                    );
                                });
                                ui.add_space(6.0);
                            }
                        }
                    });
            });
        });
}

/// Mandatory confirmation dialog guarding destructive global `Force Rollback`.
pub fn paint_rollback_modal(
    ctx: &egui::Context,
    open: &mut bool,
    font_scale: f32,
) -> RollbackDecision {
    if !*open {
        return RollbackDecision::None;
    }

    let screen = ctx.screen_rect();
    let modal_w = (screen.width() - 40.0).clamp(280.0, 460.0);
    let modal_h = 250.0_f32.min((screen.height() - 40.0).max(200.0));
    let modal_rect = Rect::from_center_size(screen.center(), Vec2::new(modal_w, modal_h));
    let mut decision = RollbackDecision::None;

    egui::Area::new(Id::new("rollback_modal_scrim"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter()
                .rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(170));
            if resp.clicked() {
                decision = RollbackDecision::Cancel;
            }
        });

    egui::Area::new(Id::new("rollback_modal_box"))
        .order(Order::Foreground)
        .fixed_pos(modal_rect.min)
        .show(ctx, |ui| {
            let painter = ui.painter_at(modal_rect);
            painter.rect(
                modal_rect,
                CornerRadius::same(StudioTheme::PANEL_RADIUS),
                StudioTheme::BG_PANEL,
                Stroke::new(1.25_f32, StudioTheme::ROSE),
                StrokeKind::Inside,
            );
            let inner = modal_rect.shrink2(Vec2::new(18.0, 16.0));
            let _ = clipped_region(ui, inner, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(egui_phosphor::regular::WARNING)
                            .font(FontId::proportional(18.0 * font_scale))
                            .color(StudioTheme::ROSE),
                    );
                    ui.label(
                        egui::RichText::new("Confirm Atomic Force Rollback")
                            .font(font_eyebrow(font_scale))
                            .color(StudioTheme::TEXT_PRIMARY)
                            .strong(),
                    );
                });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(
                        "This sends RestoreDefaults to Max5sStudioSvc and atomically reverses all journaled OS state in state_journal.json:",
                    )
                    .font(font_body(font_scale))
                    .color(StudioTheme::TEXT_SECONDARY),
                );
                ui.add_space(6.0);
                for bullet in [
                    "- Restores backed-up endpoint FxProperties & DisableProtectedAudioDG",
                    "- Re-enables Hands-Free Profile (HFP) & restores AVRCP absolute volume",
                    "- Reverts Intel VID_8087 USB sleep, MMCSS Pro Audio, and Overdrive to Off",
                ] {
                    ui.label(
                        egui::RichText::new(bullet)
                            .font(font_micro(font_scale))
                            .color(StudioTheme::TEXT_MUTED),
                    );
                }

                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let confirm_btn = egui::Button::new(
                        egui::RichText::new("Execute Rollback")
                            .font(font_body(font_scale))
                            .color(Color32::WHITE)
                            .strong(),
                    )
                    .fill(StudioTheme::ROSE)
                    .stroke(Stroke::new(1.0_f32, StudioTheme::ROSE));
                    if ui
                        .add(confirm_btn)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        decision = RollbackDecision::Confirm;
                    }
                    if ui
                        .button("Cancel")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        decision = RollbackDecision::Cancel;
                    }
                });
            });
        });

    if decision != RollbackDecision::None {
        *open = false;
    }
    decision
}

/// Non-blocking top-right toast stack (`0 Hz` idle, zero polling timers; dismissible via `X`).
pub fn paint_toast_stack(ctx: &egui::Context, toasts: &mut ToastStack, font_scale: f32) -> bool {
    if toasts.is_empty() {
        return false;
    }

    let screen = ctx.screen_rect();
    let toast_w = (screen.width() * 0.34).clamp(240.0, 340.0);
    let start_x = (screen.max.x - toast_w - 16.0).max(screen.min.x + 8.0);
    let mut y = screen.min.y + 54.0;
    let mut dismiss_id: Option<u64> = None;
    let mut open_log = false;

    for toast in toasts.items.iter().rev() {
        let rect = Rect::from_min_size(Pos2::new(start_x, y), Vec2::new(toast_w, 54.0));
        egui::Area::new(Id::new(("studio_toast", toast.id)))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                let painter = ui.painter_at(rect);
                let accent = toast.severity.color();
                painter.rect(
                    rect,
                    CornerRadius::same(StudioTheme::CONTROL_RADIUS),
                    StudioTheme::BG_PANEL,
                    Stroke::new(1.0_f32, StudioTheme::with_alpha(accent, 150)),
                    StrokeKind::Inside,
                );
                let edge = Rect::from_min_size(
                    Pos2::new(rect.min.x, rect.min.y + 4.0),
                    Vec2::new(3.0, rect.height() - 8.0),
                );
                painter.rect_filled(edge, CornerRadius::same(1), accent);

                let close_rect = Rect::from_min_size(
                    Pos2::new(rect.max.x - 24.0, rect.min.y + 6.0),
                    Vec2::new(18.0, 18.0),
                );
                let close_resp = ui
                    .allocate_rect(close_rect, Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                painter.text(
                    close_rect.center(),
                    Align2::CENTER_CENTER,
                    egui_phosphor::regular::X,
                    FontId::proportional(11.0 * font_scale),
                    StudioTheme::TEXT_MUTED,
                );
                if close_resp.clicked() {
                    dismiss_id = Some(toast.id);
                }

                let body_rect = Rect::from_min_max(
                    Pos2::new(rect.min.x + 12.0, rect.min.y + 6.0),
                    Pos2::new(rect.max.x - 28.0, rect.max.y - 6.0),
                );
                let body_resp = ui
                    .allocate_rect(body_rect, Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                painter.text(
                    Pos2::new(body_rect.min.x, body_rect.min.y + 8.0),
                    Align2::LEFT_CENTER,
                    &toast.title,
                    font_card_title(font_scale * 0.9),
                    StudioTheme::TEXT_PRIMARY,
                );
                painter.text(
                    Pos2::new(body_rect.min.x, body_rect.max.y - 9.0),
                    Align2::LEFT_CENTER,
                    &toast.detail,
                    font_micro(font_scale),
                    StudioTheme::TEXT_SECONDARY,
                );
                if body_resp.clicked() {
                    open_log = true;
                    dismiss_id = Some(toast.id);
                }
            });
        y += 62.0;
    }

    if let Some(id) = dismiss_id {
        toasts.dismiss(id);
    }
    open_log
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_log_bounds_and_warning_counts_work() {
        let mut log = ActivityLog::default();
        for i in 0..140 {
            let sev = if i % 10 == 0 {
                LogSeverity::Warn
            } else {
                LogSeverity::Info
            };
            log.push(sev, "test", format!("msg {i}"));
        }
        assert_eq!(log.len(), MAX_LOG_ENTRIES);
        assert_eq!(log.warning_count(), 12);
    }

    #[test]
    fn overlays_render_headlessly_without_panics() {
        let ctx = egui::Context::default();
        let mut log = ActivityLog::default();
        log.push(LogSeverity::Warn, "HP208", "Write lock active");
        let mut toasts = ToastStack::default();
        toasts.push(LogSeverity::Ack, "Snapshot", "Connected");
        let mut drawer_open = true;
        let mut modal_open = true;

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 680.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            paint_activity_log_drawer(ctx, &mut drawer_open, &mut log, 1.0);
            let _ = paint_rollback_modal(ctx, &mut modal_open, 1.0);
            let _ = paint_toast_stack(ctx, &mut toasts, 1.0);
        });
    }
}
