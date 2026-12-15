//! Drawn widgets: sidebar icons, ring gauges, usage bars, status pills, game monograms.
//! Everything is painted with egui shapes (no icon font, no images), so it stays tiny.

use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui};

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Home,
    Live,
    Sessions,
    Library,
    Settings,
    AddOns,
    System,
    Performance,
}

/// Simple line icons drawn in a square.
pub fn icon(p: &egui::Painter, r: Rect, which: Icon, c: Color32) {
    let s = Stroke::new(1.8, c);
    let (x0, y0, w, h) = (r.left(), r.top(), r.width(), r.height());
    let at = |fx: f32, fy: f32| pos2(x0 + fx * w, y0 + fy * h);
    match which {
        Icon::Home => {
            p.add(Shape::line(vec![at(0.12, 0.5), at(0.5, 0.15), at(0.88, 0.5)], s));
            p.add(Shape::line(vec![at(0.22, 0.42), at(0.22, 0.86), at(0.78, 0.86), at(0.78, 0.42)], s));
            p.line_segment([at(0.42, 0.86), at(0.42, 0.62)], s);
            p.line_segment([at(0.42, 0.62), at(0.58, 0.62)], s);
            p.line_segment([at(0.58, 0.62), at(0.58, 0.86)], s);
        }
        Icon::Live => {
            p.add(Shape::line(
                vec![at(0.05, 0.55), at(0.3, 0.55), at(0.4, 0.25), at(0.55, 0.8), at(0.65, 0.45), at(0.95, 0.45)],
                s,
            ));
        }
        Icon::Sessions => {
            for (i, fy) in [0.25f32, 0.5, 0.75].iter().enumerate() {
                p.circle_filled(at(0.15, *fy), 1.8, c);
                p.line_segment([at(0.3, *fy), at(if i == 2 { 0.7 } else { 0.88 }, *fy)], s);
            }
        }
        Icon::Library => {
            for (fx, fy) in [(0.12, 0.12), (0.55, 0.12), (0.12, 0.55), (0.55, 0.55)] {
                p.rect_stroke(Rect::from_min_size(at(fx, fy), vec2(0.33 * w, 0.33 * h)), 2.0, s, egui::StrokeKind::Middle);
            }
        }
        Icon::Settings => {
            let c0 = r.center();
            p.circle_stroke(c0, w * 0.22, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (sn, cs) = a.sin_cos();
                p.line_segment([pos2(c0.x + cs * w * 0.3, c0.y + sn * h * 0.3), pos2(c0.x + cs * w * 0.42, c0.y + sn * h * 0.42)], s);
            }
        }
        Icon::Performance => {
            // A gauge: an arc with a needle.
            let c0 = at(0.5, 0.62);
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                    pos2(c0.x + a.cos() * w * 0.4, c0.y + a.sin() * h * 0.4)
                })
                .collect();
            p.add(Shape::line(pts, s));
            p.line_segment([c0, at(0.72, 0.36)], s);
        }
        Icon::System => {
            // A screen on a stand.
            p.rect_stroke(Rect::from_min_max(at(0.1, 0.15), at(0.9, 0.68)), 2.0, s, egui::StrokeKind::Middle);
            p.line_segment([at(0.5, 0.68), at(0.5, 0.84)], s);
            p.line_segment([at(0.3, 0.86), at(0.7, 0.86)], s);
        }
        Icon::AddOns => {
            // A plus in a rounded square.
            p.rect_stroke(Rect::from_min_max(at(0.14, 0.14), at(0.86, 0.86)), 4.0, s, egui::StrokeKind::Middle);
            p.line_segment([at(0.5, 0.32), at(0.5, 0.68)], s);
            p.line_segment([at(0.32, 0.5), at(0.68, 0.5)], s);
        }
    }
}

/// A full-width sidebar entry: icon + label, highlighted when selected. Returns true when clicked.
pub fn nav_item(ui: &mut Ui, which: Icon, label: &str, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    let p = ui.painter();
    let bg = if selected || resp.hovered() { HOVER } else { Color32::TRANSPARENT };
    p.rect_filled(rect, 10.0, bg);
    if selected {
        p.rect_filled(Rect::from_min_size(pos2(rect.left(), rect.top() + 10.0), vec2(3.0, rect.height() - 20.0)), 2.0, GOLD);
    }
    let c = if selected { GOLD } else { MUTED };
    let ir = Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), vec2(20.0, 20.0));
    icon(p, ir, which, c);
    p.text(pos2(rect.left() + 48.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(15.0), if selected { TEXT } else { MUTED });
    resp.clicked()
}

/// Rounded tag like "CPU POWER LIMIT".
pub fn pill(ui: &mut Ui, text: &str, c: Color32) {
    egui::Frame::new()
        .fill(c.gamma_multiply(0.16))
        .stroke(Stroke::new(1.0, c.gamma_multiply(0.55)))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(c).size(12.0).strong().monospace());
        });
}

/// Severity badge with its word ("PROBLEM", "WARNING"). Only problems are solid red; everything else is a
/// fine outline, so gold stays a thin accent and the real problems are the loudest thing on screen.
pub fn severity_badge(ui: &mut Ui, sev: rigpulse_common::report::Severity) {
    let c = severity_color(sev);
    let solid = sev == rigpulse_common::report::Severity::Bad;
    egui::Frame::new()
        .fill(if solid { c } else { Color32::TRANSPARENT })
        .stroke(Stroke::new(1.0, c))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(severity_label(sev)).color(if solid { PANEL } else { c }).size(11.5).strong().monospace());
        });
}

/// The one main call to action on a screen: gold outline and gold text on indigo, like the brand reference.
pub fn gold_button(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(GOLD).strong())
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, GOLD))
            .corner_radius(15)
            .min_size(vec2(96.0, 30.0)),
    )
}

/// Label, horizontal bar and value, as on the Home "Right now" card.
pub fn usage_bar(ui: &mut Ui, label: &str, v: Option<f64>, c: Color32) {
    ui.horizontal(|ui| {
        ui.add_sized([48.0, 20.0], egui::Label::new(RichText::new(label).strong().color(TEXT)));
        let w = (ui.available_width() - 56.0).max(40.0);
        let (rect, _) = ui.allocate_exact_size(vec2(w, 8.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 4.0, BORDER);
        if let Some(x) = v {
            let f = (x / 100.0).clamp(0.0, 1.0) as f32;
            p.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width() * f, rect.height())), 4.0, c);
        }
        ui.label(RichText::new(fmt_opt(v, 0, "%")).color(MUTED));
    });
}

/// Ring gauge with the value in the middle.
pub fn ring(ui: &mut Ui, size: f32, v: Option<f64>, max: f64, center: &str, c: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let p = ui.painter();
    let ctr = rect.center();
    let r = size * 0.4;
    p.circle_stroke(ctr, r, Stroke::new(size * 0.07, BORDER));
    if let Some(x) = v {
        let f = (x / max).clamp(0.0, 1.0) as f32;
        let n = (64.0 * f).ceil().max(2.0) as usize;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * f * i as f32 / n as f32;
                pos2(ctr.x + r * a.cos(), ctr.y + r * a.sin())
            })
            .collect();
        p.add(Shape::line(pts, Stroke::new(size * 0.07, c)));
    }
    p.text(ctr, Align2::CENTER_CENTER, center, FontId::new(size * 0.2, semibold_family()), TEXT);
}

/// "label … value" row. The value is right-aligned and never runs over the label: if the row is too narrow
/// it is cut with "…" and the full text shows on hover.
pub fn kv(ui: &mut Ui, k: &str, v: String) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).color(MUTED).size(13.0));
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let full = ui.painter().layout_no_wrap(v.clone(), FontId::proportional(13.0), TEXT).size().x;
            let fits = full <= ui.available_width();
            let r = ui.add(egui::Label::new(RichText::new(&v).color(TEXT).size(13.0)).truncate());
            if !fits {
                r.on_hover_text(v);
            }
        });
    });
}

/// Component card: title, status line, ring gauge, then detail rows.
/// Component card (Live and Performance): title with an optional temperature dot, a status line, a ring gauge for
/// `v` (a %), then the detail rows `rows` draws. Returns the card's response, so a page can make it clickable.
pub fn gauge_card(ui: &mut Ui, title: &str, sub: &str, v: Option<f64>, c: Color32, dot: Option<Color32>, rows: impl FnOnce(&mut Ui)) -> egui::Response {
    let inner = egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(12)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(18.0).family(semibold_family()));
                if let Some(tc) = dot {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, tc);
                    });
                }
            });
            ui.add(egui::Label::new(muted(sub)).truncate());
            ui.vertical_centered(|ui| ring(ui, 120.0, v, 100.0, &fmt_opt(v, 0, "%"), c));
            rows(ui);
        });
    inner.response.interact(Sense::click())
}

const MONO: [Color32; 3] = [CELADON, CELADON_DEEP, SLATE];

fn tint_for(name: &str) -> Color32 {
    let hash = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    MONO[(hash % MONO.len() as u32) as usize]
}

/// Game artwork tile: a cover fills the tile (cropped, like a poster); a wide banner is shown whole; an icon/logo
/// sits centred on a tinted tile; with no artwork, the game's initials. `radius` rounds the tile's corners (a
/// library card rounds only the top ones). Artwork is what launchers keep locally, or a cover downloaded once.
pub fn art_tile(ui: &mut Ui, name: &str, tex: Option<&egui::TextureHandle>, kind: &str, size: egui::Vec2, radius: egui::CornerRadius) {
    let (w, h) = (size.x, size.y);
    let Some(t) = tex else { return monogram(ui, name, w, h, radius) };
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let [iw, ih] = t.resolution();
    let (iw, ih) = (iw as f32, ih as f32);
    if kind == "icon" {
        let c = tint_for(name);
        let p = ui.painter();
        p.rect_filled(rect, radius, c.gamma_multiply(0.18));
        p.rect_stroke(rect, radius, Stroke::new(1.0, c.gamma_multiply(0.45)), egui::StrokeKind::Inside);
        let side = (w.min(h) * 0.55).min(iw.max(ih) * 1.5);
        let scale = side / iw.max(ih);
        let r = Rect::from_center_size(rect.center(), vec2(iw * scale, ih * scale));
        egui::Image::from_texture(t).paint_at(ui, r);
    } else if kind == "wide" {
        // Wide banner (Steam header when no portrait cover exists): whole image across the tile, not cropped.
        let c = tint_for(name);
        let p = ui.painter();
        p.rect_filled(rect, radius, c.gamma_multiply(0.18));
        p.rect_stroke(rect, radius, Stroke::new(1.0, c.gamma_multiply(0.45)), egui::StrokeKind::Inside);
        let scale = (w / iw).min(h / ih);
        let r = Rect::from_center_size(rect.center(), vec2(iw * scale, ih * scale));
        egui::Image::from_texture(t).paint_at(ui, r);
    } else {
        // Cover fit: crop the image so it fills the tile without stretching.
        let (ia, ra) = (iw / ih, w / h);
        let uv = if ia > ra {
            let k = (1.0 - ra / ia) / 2.0;
            Rect::from_min_max(pos2(k, 0.0), pos2(1.0 - k, 1.0))
        } else {
            let k = (1.0 - ia / ra) / 2.0;
            Rect::from_min_max(pos2(0.0, k), pos2(1.0, 1.0 - k))
        };
        egui::Image::from_texture(t).uv(uv).corner_radius(radius).paint_at(ui, rect);
    }
}

/// Coloured tile with the game's initials (used when no local artwork exists).
pub fn monogram(ui: &mut Ui, name: &str, w: f32, h: f32, radius: egui::CornerRadius) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let c = tint_for(name);
    let p = ui.painter();
    p.rect_filled(rect, radius, c.gamma_multiply(0.22));
    p.rect_stroke(rect, radius, Stroke::new(1.0, c.gamma_multiply(0.5)), egui::StrokeKind::Inside);
    const SMALL: [&str; 6] = ["of", "the", "and", "a", "an", "to"];
    let initials: String = name
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|w| !w.is_empty() && !SMALL.contains(&w.to_lowercase().as_str()))
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(|ch| ch.to_uppercase())
        .collect();
    p.text(rect.center(), Align2::CENTER_CENTER, initials, FontId::proportional(h * 0.34), c);
}

/// The "what limits you" callout used on Live and in reports. The card itself stays neutral; only the
/// left bar and each problem's badge carry a severity colour, so separate problems stay easy to tell apart.
pub fn limiter_card(ui: &mut egui::Ui, sm: &rigpulse_common::report::Summary, heading: &str) {
    use rigpulse_common::report::Severity;
    // No findings yet (too little gameplay) is neutral, not "good".
    let accent = sm.findings.iter().map(|f| f.severity).max().map_or(SLATE, severity_color);
    let issues: Vec<_> = sm.findings.iter().filter(|f| f.severity >= Severity::Warn).collect();
    let count = |s: Severity, one: &str, many: &str| match issues.iter().filter(|f| f.severity == s).count() {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let tally: Vec<String> = [count(Severity::Bad, "problem", "problems"), count(Severity::Warn, "warning", "warnings")].into_iter().flatten().collect();
    let shown = egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(12)
        .inner_margin(egui::Margin { left: 22, right: 16, top: 16, bottom: 16 })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(eyebrow(heading));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(muted(if tally.is_empty() { "No problems found".to_string() } else { tally.join(" · ") }));
                });
            });
            ui.label(eyebrow("What limited FPS"));
            ui.label(RichText::new(&sm.limiter).size(20.0).family(semibold_family()).color(CELADON));
            // Problems first, each with its own badge; the top one keeps its full explanation.
            let list: Vec<_> = if issues.is_empty() { sm.findings.iter().take(1).collect() } else { issues.into_iter().take(3).collect() };
            for (i, f) in list.iter().enumerate() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    severity_badge(ui, f.severity);
                    ui.label(RichText::new(&f.title).strong().color(TEXT));
                });
                if i == 0 {
                    ui.label(RichText::new(&f.detail).color(MUTED));
                }
                if let Some(fix) = &f.fix {
                    ui.label(RichText::new(format!("Fix: {fix}")).color(CELADON));
                }
            }
        });
    // Severity bar down the left edge, coloured by the worst problem.
    let r = shown.response.rect;
    ui.painter().rect_filled(egui::Rect::from_min_size(r.min + egui::vec2(8.0, 16.0), egui::vec2(4.0, r.height() - 32.0)), 2.0, accent);
}

/// A labelled number (session rows, Home's last session): a small grey label, then the value in its rating colour.
pub fn stat(ui: &mut Ui, label: &str, value: String, c: Color32, size: f32) {
    ui.label(muted(label));
    ui.label(RichText::new(value).size(size).family(semibold_family()).color(c));
}
