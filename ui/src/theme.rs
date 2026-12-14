//! Hone-like dark navy theme and the card / tile widgets used everywhere.

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Ui};

pub const BG: Color32 = Color32::from_rgb(10, 15, 28);
pub const PANEL: Color32 = Color32::from_rgb(13, 20, 36);
pub const CARD: Color32 = Color32::from_rgb(19, 28, 49);
pub const CARD_HI: Color32 = Color32::from_rgb(25, 36, 62);
pub const BORDER: Color32 = Color32::from_rgb(33, 45, 72);
pub const TEXT: Color32 = Color32::from_rgb(226, 232, 240);
pub const MUTED: Color32 = Color32::from_rgb(140, 152, 175);
pub const FPS: Color32 = Color32::from_rgb(236, 72, 153);
pub const CPU: Color32 = Color32::from_rgb(34, 211, 238);
pub const GPU: Color32 = Color32::from_rgb(168, 85, 247);
pub const RAM: Color32 = Color32::from_rgb(59, 130, 246);
pub const ACCENT: Color32 = Color32::from_rgb(245, 158, 11);
pub const GOOD: Color32 = Color32::from_rgb(34, 197, 94);
pub const BAD: Color32 = Color32::from_rgb(239, 68, 68);
pub const NET: Color32 = Color32::from_rgb(45, 212, 191);

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = CARD;
    v.extreme_bg_color = BG;
    v.faint_bg_color = CARD;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = Color32::from_rgb(37, 99, 235);
    v.hyperlink_color = CPU;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.inactive.weak_bg_fill = CARD_HI;
    v.widgets.inactive.bg_fill = CARD_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(35, 50, 84);
    v.widgets.hovered.bg_fill = Color32::from_rgb(35, 50, 84);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 10.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
    });
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(12)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(17.0).strong().color(TEXT));
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(MUTED).size(13.0)
}

/// A stat tile: small label, big value, optional sub-line. `accent` colours the value.
pub fn tile(ui: &mut Ui, label: &str, value: &str, sub: Option<&str>, accent: Color32) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(label).size(12.5).color(MUTED));
            ui.label(RichText::new(value).size(26.0).strong().color(accent));
            ui.label(RichText::new(sub.unwrap_or(" ")).size(12.0).color(MUTED));
        });
}

pub fn fmt_opt(v: Option<f64>, digits: usize, unit: &str) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.digits$}{unit}"),
        _ => "–".into(),
    }
}

pub fn fmt_dur(secs: f64) -> String {
    let s = secs.max(0.0) as i64;
    if s >= 3600 {
        format!("{}h {:02}m", s / 3600, (s % 3600) / 60)
    } else {
        format!("{}m {:02}s", s / 60, s % 60)
    }
}

pub fn severity_color(s: rigpulse_common::report::Severity) -> Color32 {
    use rigpulse_common::report::Severity::*;
    match s {
        Good => GOOD,
        Info => CPU,
        Warn => ACCENT,
        Bad => BAD,
    }
}
