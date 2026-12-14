//! Test page: every colour the window uses, as swatches with name, hex, RGB and job, on a white background.

use crate::theme::*;
use eframe::egui::{self, vec2, Color32, RichText, Stroke};

const INK: Color32 = Color32::from_rgb(25, 25, 25);
const INK_MUTED: Color32 = Color32::from_rgb(95, 95, 95);

/// (name, colour, what it's used for)
type Swatch = (&'static str, Color32, &'static str);

const GROUPS: &[(&str, &[Swatch])] = &[
    ("Brand", &[
        ("PANEL", PANEL, "Indigo: every background"),
        ("CELADON", CELADON, "Secondary: headlines, numbers, chart lines"),
        ("GOLD", GOLD, "Fine lines: logo, title rule, selected page, main button"),
    ]),
    ("Status", &[
        ("GREEN", GREEN, "Good / low load / 60+ FPS"),
        ("ORANGE", ORANGE, "Warning / medium load / 30-59 FPS"),
        ("RED", RED, "Problem / near full / under 30 FPS"),
    ]),
    ("Surfaces", &[
        ("BG", BG, "Charts and text boxes (same as PANEL)"),
        ("CARD", CARD, "Cards and tiles (same as PANEL)"),
        ("CARD_HI", CARD_HI, "Buttons, rows (same as PANEL)"),
        ("HOVER", HOVER, "Under the mouse, selected sidebar item"),
        ("BORDER", BORDER, "Card edges, empty part of bars and rings"),
        ("SELECT", SELECT, "Selected text"),
    ]),
    ("Text", &[
        ("TEXT", TEXT, "Normal text"),
        ("MUTED", MUTED, "Helper text, labels"),
    ]),
    ("Charts", &[
        ("CELADON_DEEP", CELADON_DEEP, "Game initials tiles"),
        ("SLATE", SLATE, "Info badges, the session verdict tag, E-core tags"),
    ]),
];

/// Tints made from a base colour at run time, shown composited over indigo as they appear in the window.
const TINTS: &[(&str, Color32, f32, &str)] = &[
    ("MUTED 7%", MUTED, 0.07, "Alt-tab bands on charts"),
    ("RED 35%", RED, 0.35, "Stutter lines on charts"),
    ("CELADON 16%", CELADON, 0.16, "Pill fill"),
    ("CELADON 55%", CELADON, 0.55, "Pill outline"),
    ("CELADON 18%", CELADON, 0.18, "Icon tile fill (library art)"),
];

fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

fn swatch(ui: &mut egui::Ui, fill: Color32, name: &str, rgb: Color32, job: &str) {
    ui.allocate_ui_with_layout(vec2(200.0, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(200.0);
        let (rect, _) = ui.allocate_exact_size(vec2(200.0, 80.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 8.0, fill);
        ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, Color32::from_gray(200)), egui::StrokeKind::Inside);
        ui.label(RichText::new(name).size(15.0).strong().color(INK));
        ui.label(RichText::new(hex(rgb)).monospace().size(13.0).color(INK));
        ui.label(RichText::new(format!("rgb({}, {}, {})", rgb.r(), rgb.g(), rgb.b())).monospace().size(12.5).color(INK_MUTED));
        ui.label(RichText::new(job).size(12.5).color(INK_MUTED));
    });
}

pub fn colours_page(ui: &mut egui::Ui) {
    ui.label(RichText::new("Colours").size(28.0).strong().color(INK));
    ui.label(RichText::new("Test page: every colour in ui/src/theme.rs, shown on white.").color(INK_MUTED));
    ui.add_space(12.0);
    for (group, list) in GROUPS {
        ui.label(RichText::new(*group).size(18.0).strong().color(INK));
        row(ui, |ui| {
            for (name, c, job) in list.iter() {
                swatch(ui, *c, name, *c, job);
            }
        });
        ui.add_space(14.0);
    }
    ui.label(RichText::new("Tints (over indigo, as seen in the window)").size(18.0).strong().color(INK));
    row(ui, |ui| {
        for (name, c, a, job) in TINTS {
            let mixed = blend(PANEL, *c, *a);
            swatch(ui, mixed, name, mixed, job);
        }
    });
}

/// Swatches side by side, tops aligned, wrapping to a new row when the window is narrow.
fn row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
        ui.spacing_mut().item_spacing = vec2(16.0, 16.0);
        add(ui);
    });
}

/// `top` at `alpha` over `base`, like the window's translucent fills.
fn blend(base: Color32, top: Color32, alpha: f32) -> Color32 {
    let m = |b: u8, t: u8| (b as f32 + (t as f32 - b as f32) * alpha).round() as u8;
    Color32::from_rgb(m(base.r(), top.r()), m(base.g(), top.g()), m(base.b(), top.b()))
}
