//! Indigo / celadon / gold theme and the card / tile widgets used everywhere.
//! The vault note `2 Areas/Design system.md` documents every colour below; keep it in step.

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Ui};

// Brand: indigo is every background, celadon the secondary colour (headlines, chart lines, links, fixes),
// gold a premium touch in fine lines only (logo, title rule, selected page, the main button).
pub const PANEL: Color32 = Color32::from_rgb(11, 19, 37); // indigo #0B1325
pub const CELADON: Color32 = Color32::from_rgb(169, 205, 190); // #A9CDBE
pub const GOLD: Color32 = Color32::from_rgb(242, 181, 58); // #F2B53A

// Load and status: green = low or good, orange = medium (busy but fine), red = near full or a problem.
// Always shown next to a number or a word, never as colour alone.
pub const GREEN: Color32 = Color32::from_rgb(117, 223, 143); // #75DF8F
pub const ORANGE: Color32 = Color32::from_rgb(253, 133, 55); // #FD8537, kept well apart from the gold
pub const RED: Color32 = Color32::from_rgb(248, 75, 75); // #F84B4B, a true red

// Surfaces: every background is exactly indigo. Cards and rows are told apart by a fine celadon-tinted
// edge, not by a different fill.
pub const BG: Color32 = PANEL;
pub const CARD: Color32 = PANEL;
pub const CARD_HI: Color32 = PANEL;
pub const HOVER: Color32 = Color32::from_rgb(24, 34, 49); // celadon at 8% over indigo, only under the mouse / selected
pub const BORDER: Color32 = Color32::from_rgb(39, 52, 65); // celadon at 18% over indigo
pub const SELECT: Color32 = Color32::from_rgb(44, 87, 71); // selected text, deep celadon

// Text: off-white tinted celadon (no pure white on dark) and a muted slate, both over 4.5:1 on indigo.
pub const TEXT: Color32 = Color32::from_rgb(230, 240, 235);
pub const MUTED: Color32 = Color32::from_rgb(158, 175, 189);

// Chart helpers: a deep celadon for a measurement's second line, and a neutral slate for background lines.
pub const CELADON_DEEP: Color32 = Color32::from_rgb(28, 123, 90); // #1C7B5A
pub const SLATE: Color32 = Color32::from_rgb(125, 146, 167); // #7D92A7

/// What counts as good, ok or bad on this PC, worked out from its hardware (shown on the System page).
/// Until the hardware has been read, a 60 Hz screen is assumed and RAM uses plain percentages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Main screen refresh rate: the FPS at which a game looks fully smooth on this PC.
    pub hz: f64,
    /// Installed RAM in GB (0 = unknown).
    pub ram_gb: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { hz: 60.0, ram_gb: 0.0 }
    }
}

impl Limits {
    /// Average FPS: green from 90% of the refresh rate, red below 40% of it (never above 30 FPS as "fine").
    pub fn fps_good(&self) -> f64 {
        (self.hz * 0.9).round()
    }
    pub fn fps_bad(&self) -> f64 {
        (self.hz * 0.4).max(30.0).round()
    }
    /// 1% low (the worst frames): green from 60% of the refresh rate, red below 30% of it or under 30 FPS.
    pub fn low_good(&self) -> f64 {
        (self.hz * 0.6).max(30.0).round()
    }
    pub fn low_bad(&self) -> f64 {
        (self.hz * 0.3).max(30.0).min(self.low_good()).round()
    }
    /// RAM: orange when less than 20% (at least 2 GB) is free, red under 8% (at least 1 GB). As "% used".
    /// The same limits the report uses (`report::ram_limits_pct`).
    pub fn ram_warn_pct(&self) -> f64 {
        rigpulse_common::report::ram_limits_pct(self.ram_gb).0
    }
    pub fn ram_bad_pct(&self) -> f64 {
        rigpulse_common::report::ram_limits_pct(self.ram_gb).1
    }
}

static LIMITS: std::sync::RwLock<Limits> = std::sync::RwLock::new(Limits { hz: 60.0, ram_gb: 0.0 });

pub fn set_limits(l: Limits) {
    if let Ok(mut g) = LIMITS.write() {
        *g = l;
    }
}

pub fn limits() -> Limits {
    LIMITS.read().map(|g| *g).unwrap_or_default()
}

fn rate(v: Option<f64>, good: f64, bad: f64, higher_is_better: bool) -> Color32 {
    match v {
        None => MUTED,
        Some(v) if higher_is_better => {
            if v >= good { GREEN } else if v >= bad { ORANGE } else { RED }
        }
        Some(v) => {
            if v >= bad { RED } else if v >= good { ORANGE } else { GREEN }
        }
    }
}

/// CPU total load: green under 60%, orange up to 90%, red when almost full.
pub fn load_color(pct: Option<f64>) -> Color32 {
    rate(pct, 60.0, 90.0, false)
}

/// GPU load has no traffic light: a GPU near 100% in a game is normal (the game is using the card fully).
pub fn gpu_color(pct: Option<f64>) -> Color32 {
    if pct.is_some() { CELADON } else { MUTED }
}

/// RAM used %, rated by how many GB are left free on this PC.
pub fn ram_color(pct: Option<f64>) -> Color32 {
    let l = limits();
    if l.ram_gb <= 0.0 {
        return load_color(pct);
    }
    rate(pct, l.ram_warn_pct(), l.ram_bad_pct(), false)
}

/// Average FPS against this PC's screen refresh rate.
pub fn fps_color(fps: Option<f64>) -> Color32 {
    let l = limits();
    rate(fps, l.fps_good(), l.fps_bad(), true)
}

/// 1% low FPS against this PC's screen refresh rate.
pub fn low_color(fps: Option<f64>) -> Color32 {
    let l = limits();
    rate(fps, l.low_good(), l.low_bad(), true)
}

/// Temperature against the point where the chip starts slowing itself down: red within 3 °C, orange within 12 °C.
pub fn temp_color(t: Option<f64>, limit: f64) -> Color32 {
    rate(t, limit - 12.0, limit - 3.0, false)
}

static GPU_TEMP_LIMIT: std::sync::RwLock<f64> = std::sync::RwLock::new(90.0);

/// The GPU's own slowdown temperature, once NVIDIA reports it (read on the Performance page). 90 °C until then.
pub fn set_gpu_temp_limit(c: f64) {
    if let Ok(mut g) = GPU_TEMP_LIMIT.write() {
        *g = c;
    }
}

/// GPU temperature against its slowdown point (same rule as the Performance page).
pub fn gpu_temp_color(t: Option<f64>) -> Color32 {
    temp_color(t, GPU_TEMP_LIMIT.read().map(|g| *g).unwrap_or(90.0))
}

/// Ping to the router (local network): RigPulse calls 30 ms+ a local spike, so red from 30 ms, orange from 15.
pub fn router_ping_color(ms: Option<f64>) -> Color32 {
    rate(ms, 15.0, 30.0, false)
}

/// Ping to the internet: orange from 60 ms (RigPulse's lowest internet-spike limit), red from 100 ms.
pub fn net_ping_color(ms: Option<f64>) -> Color32 {
    rate(ms, 60.0, 100.0, false)
}

/// CPU clock against its own peak (the report's 98th percentile): orange below 75% of it, the point where
/// RigPulse's power-limit finding starts. Green until a peak is known.
pub fn clock_color(ghz: Option<f64>, peak: f64) -> Color32 {
    match ghz {
        None => MUTED,
        Some(v) if peak > 0.0 && v < peak * rigpulse_common::report::POWER_HELD_SHARE => ORANGE,
        Some(_) => GREEN,
    }
}

/// Inter (SIL Open Font License, `ui/assets/fonts/OFL.txt`), built into the exe so every PC shows the same
/// letters and sizes whatever fonts it has installed. Made for screens: tall lowercase, clear digits (1 vs l,
/// 0 vs O) and steady widths, which suits a numbers-heavy dashboard. egui's own fonts stay behind it as a
/// fallback for any symbol Inter lacks.
pub fn fonts(ctx: &egui::Context) {
    const REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.otf");
    const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.otf");
    let mut defs = egui::FontDefinitions::default();
    defs.font_data.insert("inter".into(), std::sync::Arc::new(egui::FontData::from_static(REGULAR)));
    defs.font_data.insert("inter-semibold".into(), std::sync::Arc::new(egui::FontData::from_static(SEMIBOLD)));
    let base = defs.families.entry(egui::FontFamily::Proportional).or_default();
    base.insert(0, "inter".into());
    let mut strong = vec!["inter-semibold".to_string()];
    strong.extend(base.iter().cloned());
    defs.families.insert(semibold_family(), strong);
    ctx.set_fonts(defs);
}

/// Heavier face for headlines and numbers, so their colour reads at full strength.
pub fn semibold_family() -> egui::FontFamily {
    egui::FontFamily::Name("semibold".into())
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = CARD;
    v.extreme_bg_color = BG;
    v.faint_bg_color = CARD;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = SELECT;
    v.selection.stroke = Stroke::new(1.0, CELADON);
    v.hyperlink_color = CELADON;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.inactive.weak_bg_fill = CARD_HI;
    v.widgets.inactive.bg_fill = CARD_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_fill = HOVER;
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
    ui.label(RichText::new(text).size(17.0).family(semibold_family()).color(TEXT));
}

/// Small spaced-out capitals for labels above a headline ("SESSION OVERVIEW").
pub fn eyebrow(text: &str) -> RichText {
    RichText::new(text.to_uppercase()).size(11.5).color(MUTED).extra_letter_spacing(1.2)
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
            ui.label(RichText::new(value).size(26.0).family(semibold_family()).color(accent));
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
        Good => GREEN,
        Info => SLATE,
        Warn => ORANGE,
        Bad => RED,
    }
}

/// The word shown on a severity badge, so severity never relies on colour alone.
pub fn severity_label(s: rigpulse_common::report::Severity) -> &'static str {
    use rigpulse_common::report::Severity::*;
    match s {
        Good => "GOOD",
        Info => "INFO",
        Warn => "WARNING",
        Bad => "PROBLEM",
    }
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    #[test]
    fn fps_targets_follow_the_screen() {
        let l60 = Limits { hz: 60.0, ram_gb: 16.0 };
        assert_eq!((l60.fps_good(), l60.fps_bad(), l60.low_good(), l60.low_bad()), (54.0, 30.0, 36.0, 30.0));
        let l165 = Limits { hz: 165.0, ram_gb: 32.0 };
        assert_eq!((l165.fps_good(), l165.fps_bad(), l165.low_good(), l165.low_bad()), (149.0, 66.0, 99.0, 50.0));
        assert_eq!(rate(Some(120.0), l165.fps_good(), l165.fps_bad(), true), ORANGE, "120 FPS on a 165 Hz screen is not full smoothness");
        assert_eq!(rate(Some(120.0), l60.fps_good(), l60.fps_bad(), true), GREEN);
    }

    #[test]
    fn ram_limits_follow_installed_memory() {
        let l32 = Limits { hz: 60.0, ram_gb: 32.0 };
        assert_eq!((l32.ram_warn_pct().round(), l32.ram_bad_pct().round()), (80.0, 92.0));
        let l8 = Limits { hz: 60.0, ram_gb: 8.0 };
        assert_eq!((l8.ram_warn_pct().round(), l8.ram_bad_pct().round()), (75.0, 88.0));
    }
}
