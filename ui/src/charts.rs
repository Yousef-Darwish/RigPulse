//! Stacked charts that share one time axis, so cause and effect line up vertically.
//! Each line is coloured green, orange or red by the same limits as the numbers, changing colour exactly where
//! it crosses a limit. Grey bands mark time the game wasn't in front (alt-tab); thin red bars mark stutters.

use crate::theme::*;
use eframe::egui::{self, Color32, RichText, Ui};
use egui_plot::{HLine, Legend, Line, LineStyle, Plot, PlotPoints, Span, VLine};
use rigpulse_common::db::Sample;

pub struct Series<'a> {
    pub name: &'static str,
    /// Colour for a value: a rating from `theme` (green / orange / red), or plain celadon when unrated.
    pub rate: &'a dyn Fn(Option<f64>) -> Color32,
    pub get: fn(&Sample) -> Option<f64>,
}

/// For measures with no good/bad limit (CPU power: RigPulse doesn't know this PC's power limit).
fn unrated(v: Option<f64>) -> Color32 {
    if v.is_some() { CELADON } else { MUTED }
}

/// Splits a line into runs of one rating colour, cutting exactly where it crosses a limit (found by halving
/// the step between two points), so the colour changes at the right height on the chart.
fn colour_runs(pts: &[[f64; 2]], rate: &dyn Fn(Option<f64>) -> Color32) -> Vec<(Color32, Vec<[f64; 2]>)> {
    let col = |y: f64| rate(Some(y));
    let mut runs = Vec::new();
    let Some(&first) = pts.first() else { return runs };
    let mut c = col(first[1]);
    let mut cur = vec![first];
    for w in pts.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        // A step can cross two limits (green straight to red), so keep cutting until b's colour is reached.
        while col(b[1]) != c {
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..24 {
                let m = (lo + hi) / 2.0;
                if col(a[1] + (b[1] - a[1]) * m) == c { lo = m } else { hi = m }
            }
            let cut = [a[0] + (b[0] - a[0]) * hi, a[1] + (b[1] - a[1]) * hi];
            cur.push(cut);
            runs.push((c, std::mem::take(&mut cur)));
            c = col(cut[1]);
            cur.push(cut);
            a = cut;
        }
        cur.push(b);
    }
    runs.push((c, cur));
    runs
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
            // No label: the chart title explains the grey bands, and labels overlapped each other and the legend.
            p.span(Span::new("", a..=b).fill(MUTED.gamma_multiply(0.07)).border_width(0.0));
        }
        for x in markers {
            p.vline(VLine::new("stutter", x).color(RED.gamma_multiply(0.35)).width(1.0));
        }
        if let Some((y, c)) = threshold {
            p.hline(HLine::new("", y).color(c).width(1.0));
        }
        // The first line is drawn bright and on top; later lines are fainter and thinner, so lines that share
        // a colour stay tellable apart. Same name for every run keeps one legend entry per line.
        let multi = lines.len() > 1;
        for (i, (segments, s)) in lines.into_iter().enumerate().rev() {
            let name = if multi && i > 0 { format!("{} (faint)", s.name) } else { s.name.to_string() };
            let (alpha, width, style) = match i {
                0 => (1.0, 1.8, LineStyle::Solid),
                1 => (0.55, 1.3, LineStyle::Solid),
                _ => (0.55, 1.3, LineStyle::dotted_dense()),
            };
            for pts in segments.into_iter().filter(|v| !v.is_empty()) {
                for (c, run) in colour_runs(&pts, s.rate) {
                    p.line(Line::new(name.clone(), PlotPoints::from(run)).color(c.gamma_multiply(alpha)).width(width).style(style));
                }
            }
        }
    });
}

pub const CHARTS: [&str; 5] = ["FPS", "CPU", "CPU power", "GPU", "Network"];

/// Chart on/off toggles shown above a stack (Hone-style checkboxes). Labels stay in the text colour so they
/// read on any background; each chart's legend carries the line colours.
pub fn toggles(ui: &mut Ui, show: &mut [bool; 5]) {
    ui.horizontal_wrapped(|ui| {
        for i in 0..5 {
            ui.checkbox(&mut show[i], RichText::new(CHARTS[i]).size(13.0));
        }
    });
}

/// The standard stack used by both the live view and reports.
pub fn stack(ui: &mut Ui, key: &str, samples: &[Sample], t0: i64, show: &[bool; 5], o: &ChartOpts) {
    let bg = background_ranges(samples, t0);
    // The clock is rated against its own peak, worked out the same way as the report's (98th percentile).
    let mut mhz: Vec<f64> = samples.iter().filter_map(|s| s.cpu_mhz).filter(|v| v.is_finite()).collect();
    let peak_ghz = rigpulse_common::report::pct(&mut mhz, 0.98).map_or(0.0, |m| m / 1000.0);
    let clock_rate = move |v: Option<f64>| clock_color(v, peak_ghz);
    if show[0] {
        chart(ui, &format!("{key}-fps"), "Frame rate (grey = game not in front)", samples, t0, &[
            Series { name: "FPS", rate: &fps_color, get: |s| s.fps },
            Series { name: "1% low (60 s)", rate: &low_color, get: |s| s.low1 },
        ], &bg, &ChartOpts { y_max: Some(60.0), ..*o });
    }
    if show[1] {
        chart(ui, &format!("{key}-cpu"), "CPU load: the busiest game thread is what limits FPS", samples, t0, &[
            Series { name: "Busiest game thread", rate: &load_color, get: |s| s.game_thread },
            Series { name: "Busiest core", rate: &load_color, get: |s| s.core_max },
            Series { name: "CPU total", rate: &load_color, get: |s| s.cpu },
        ], &bg, &ChartOpts { y_max: Some(100.0), ..*o });
    }
    if show[2] {
        chart(ui, &format!("{key}-pwr"), "CPU speed (GHz) and power (W ÷ 10)", samples, t0, &[
            Series { name: "Clock GHz", rate: &clock_rate, get: |s| s.cpu_mhz.map(|m| m / 1000.0) },
            Series { name: "Power W÷10", rate: &unrated, get: |s| s.cpu_w.map(|w| w / 10.0) },
        ], &bg, o);
    }
    if show[3] {
        chart(ui, &format!("{key}-gpu"), "GPU", samples, t0, &[
            Series { name: "GPU %", rate: &load_color, get: |s| s.gpu },
            Series { name: "GPU °C", rate: &gpu_temp_color, get: |s| s.gpu_temp },
        ], &bg, &ChartOpts { y_max: Some(100.0), ..*o });
    }
    if show[4] {
        chart(ui, &format!("{key}-net"), "Ping (ms): router = local network, internet = 1.1.1.1", samples, t0, &[
            Series { name: "Router", rate: &router_ping_color, get: |s| s.ping_gw },
            Series { name: "Internet", rate: &net_ping_color, get: |s| s.ping_net },
        ], &bg, &ChartOpts { y_max: Some(30.0), ..*o });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_changes_colour_exactly_at_each_limit() {
        // CPU load rising from 40% to 95% in one step: green up to 60, orange up to 90, red above.
        let runs = colour_runs(&[[0.0, 40.0], [10.0, 95.0]], &load_color);
        assert_eq!(runs.iter().map(|r| r.0).collect::<Vec<_>>(), vec![GREEN, ORANGE, RED]);
        let (cut1, cut2) = (*runs[0].1.last().unwrap(), *runs[1].1.last().unwrap());
        assert!((cut1[1] - 60.0).abs() < 0.01, "first cut at {cut1:?}");
        assert!((cut2[1] - 90.0).abs() < 0.01, "second cut at {cut2:?}");
        // Runs join with no gap: each starts where the previous one ended.
        assert_eq!(runs[1].1[0], cut1);
        assert_eq!(runs[2].1[0], cut2);
        // A line that never crosses a limit stays one run.
        assert_eq!(colour_runs(&[[0.0, 10.0], [1.0, 20.0], [2.0, 15.0]], &load_color).len(), 1);
    }

    #[test]
    fn clock_turns_orange_below_three_quarters_of_its_peak() {
        assert_eq!(clock_color(Some(3.0), 4.0), GREEN, "exactly 75% is still fine");
        assert_eq!(clock_color(Some(2.9), 4.0), ORANGE);
        assert_eq!(clock_color(Some(2.0), 0.0), GREEN, "no peak known yet");
        // On a chart the clock line is cut where it crosses 75% of the peak (3.0 GHz of 4.0).
        let rate = |v: Option<f64>| clock_color(v, 4.0);
        let runs = colour_runs(&[[0.0, 3.8], [10.0, 2.2]], &rate);
        assert_eq!(runs.iter().map(|r| r.0).collect::<Vec<_>>(), vec![GREEN, ORANGE]);
        assert!((runs[0].1.last().unwrap()[1] - 3.0).abs() < 0.01);
    }
}
