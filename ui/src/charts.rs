//! Stacked charts that share one time axis, so cause and effect line up vertically.
//! Grey bands mark time the game wasn't in front (alt-tab); red lines mark stutters.

use crate::theme::*;
use eframe::egui::{self, Color32, RichText, Ui};
use egui_plot::{HLine, Legend, Line, Plot, PlotPoints, Span, VLine};
use rigpulse_common::db::Sample;

pub struct Series {
    pub name: &'static str,
    pub color: Color32,
    pub get: fn(&Sample) -> Option<f64>,
}

/// Averages samples into at most `max` buckets so long sessions stay cheap to draw, and splits the line
/// wherever recording stopped (a gap much longer than the sample interval), so no line jumps across it.
fn points(samples: &[Sample], t0: i64, get: fn(&Sample) -> Option<f64>, max: usize) -> Vec<Vec<[f64; 2]>> {
    let step = (samples.len() / max.max(1)).max(1);
    let pts: Vec<[f64; 2]> = samples
        .chunks(step)
        .filter_map(|c| {
            let vals: Vec<f64> = c.iter().filter_map(get).filter(|v| v.is_finite()).collect();
            (!vals.is_empty()).then(|| {
                let x = (c[c.len() / 2].t - t0) as f64 / 1000.0;
                [x, vals.iter().sum::<f64>() / vals.len() as f64]
            })
        })
        .collect();
    let mut dx: Vec<f64> = pts.windows(2).map(|w| w[1][0] - w[0][0]).collect();
    dx.sort_by(|a, b| a.total_cmp(b));
    let typical = dx.get(dx.len() / 2).copied().unwrap_or(1.0);
    let break_at = (typical * 5.0).max(10.0);
    let mut out: Vec<Vec<[f64; 2]>> = vec![Vec::new()];
    for p in pts {
        if let Some(last) = out.last().and_then(|s| s.last()) {
            if p[0] - last[0] > break_at {
                out.push(Vec::new());
            }
        }
        out.last_mut().unwrap().push(p);
    }
    out
}

/// Time ranges (seconds from t0) where the game wasn't in front.
fn background_ranges(samples: &[Sample], t0: i64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for s in samples.iter().filter(|s| !s.fg) {
        let x = (s.t - t0) as f64 / 1000.0;
        match out.last_mut() {
            Some(r) if x - r.1 <= 2.5 => r.1 = x,
            _ => out.push((x, x)),
        }
    }
    out.retain(|r| r.1 - r.0 >= 3.0);
    out
}

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0) as i64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[derive(Clone, Copy)]
pub struct ChartOpts<'a> {
    pub link: &'a str,
    pub height: f32,
    pub max_points: usize,
    pub interactive: bool,
    pub markers: &'a [i64],
    pub y_max: Option<f64>,
    pub threshold: Option<(f64, Color32)>,
}

fn chart(ui: &mut Ui, id: &str, title: &str, samples: &[Sample], t0: i64, series: &[Series], bg: &[(f64, f64)], o: &ChartOpts) {
    ui.label(muted(title));
    let link = egui::Id::unique(o.link);
    let mut plot = Plot::new(id)
        .height(o.height)
        .link_axis(link, [true, false])
        .link_cursor(link, [true, false])
        .legend(Legend::default())
        .show_background(false)
        .allow_scroll(false)
        .allow_zoom(o.interactive)
        .allow_drag(o.interactive)
        .allow_boxed_zoom(o.interactive)
        .y_axis_min_width(38.0)
        .include_y(0.0)
        .x_axis_formatter(|m, _| mmss(m.value));
    if let Some(y) = o.y_max {
        plot = plot.include_y(y);
    }
    let lines: Vec<(Vec<Vec<[f64; 2]>>, &Series)> = series.iter().map(|s| (points(samples, t0, s.get, o.max_points), s)).collect();
    let markers: Vec<f64> = o.markers.iter().map(|t| (*t - t0) as f64 / 1000.0).collect();
    let threshold = o.threshold;
    let bg = bg.to_vec();
    plot.show(ui, move |p| {
        for (a, b) in bg {
            p.span(Span::new("alt-tab", a..=b).fill(Color32::from_rgba_unmultiplied(148, 163, 184, 18)).border_width(0.0));
        }
        for x in markers {
            p.vline(VLine::new("stutter", x).color(Color32::from_rgba_unmultiplied(239, 68, 68, 90)).width(1.0));
        }
        if let Some((y, c)) = threshold {
            p.hline(HLine::new("", y).color(c).width(1.0));
        }
        for (segments, s) in lines {
            // Same name for every segment keeps one legend entry per series.
            for pts in segments.into_iter().filter(|v| !v.is_empty()) {
                p.line(Line::new(s.name, PlotPoints::from(pts)).color(s.color).width(1.6));
            }
        }
    });
}

pub const CHARTS: [&str; 5] = ["FPS", "CPU", "CPU power", "GPU", "Network"];

/// Chart on/off toggles shown above a stack (Hone-style checkboxes).
pub fn toggles(ui: &mut Ui, show: &mut [bool; 5]) {
    ui.horizontal_wrapped(|ui| {
        let colors = [FPS, ACCENT, CPU, GPU, NET];
        for i in 0..5 {
            ui.checkbox(&mut show[i], RichText::new(CHARTS[i]).color(colors[i]).size(13.0));
        }
    });
}

/// The standard stack used by both the live view and reports.
pub fn stack(ui: &mut Ui, key: &str, samples: &[Sample], t0: i64, show: &[bool; 5], o: &ChartOpts) {
    let bg = background_ranges(samples, t0);
    if show[0] {
        chart(ui, &format!("{key}-fps"), "Frame rate (grey = game not in front)", samples, t0, &[
            Series { name: "FPS", color: FPS, get: |s| s.fps },
            Series { name: "1% low (60 s)", color: Color32::from_rgb(249, 168, 212), get: |s| s.low1 },
        ], &bg, &ChartOpts { y_max: Some(60.0), ..*o });
    }
    if show[1] {
        chart(ui, &format!("{key}-cpu"), "CPU load: the busiest game thread is what limits FPS", samples, t0, &[
            Series { name: "Busiest game thread", color: ACCENT, get: |s| s.game_thread },
            Series { name: "Busiest core", color: CPU, get: |s| s.core_max },
            Series { name: "CPU total", color: RAM, get: |s| s.cpu },
        ], &bg, &ChartOpts { y_max: Some(100.0), ..*o });
    }
    if show[2] {
        chart(ui, &format!("{key}-pwr"), "CPU speed (GHz) and power (W ÷ 10)", samples, t0, &[
            Series { name: "Clock GHz", color: CPU, get: |s| s.cpu_mhz.map(|m| m / 1000.0) },
            Series { name: "Power W÷10", color: ACCENT, get: |s| s.cpu_w.map(|w| w / 10.0) },
        ], &bg, o);
    }
    if show[3] {
        chart(ui, &format!("{key}-gpu"), "GPU", samples, t0, &[
            Series { name: "GPU %", color: GPU, get: |s| s.gpu },
            Series { name: "GPU °C", color: Color32::from_rgb(216, 180, 254), get: |s| s.gpu_temp },
        ], &bg, &ChartOpts { y_max: Some(100.0), ..*o });
    }
    if show[4] {
        chart(ui, &format!("{key}-net"), "Ping (ms): router = local network, internet = 1.1.1.1", samples, t0, &[
            Series { name: "Router", color: NET, get: |s| s.ping_gw },
            Series { name: "Internet", color: RAM, get: |s| s.ping_net },
        ], &bg, &ChartOpts { y_max: Some(30.0), ..*o });
    }
}
