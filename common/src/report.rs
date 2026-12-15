//! Turns a session's samples into a summary and plain-language findings.

use crate::db::Sample;
use crate::gpu_reason;
use crate::hist::FrameHist;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Good,
    Info,
    Warn,
    Bad,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub fix: Option<String>,
}

/// A stretch of time where something went wrong, e.g. "FPS drop 14:27:10 – 14:33:40".
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub kind: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub start_t: i64,
    pub end_t: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Summary {
    pub duration_s: f64,
    pub analysed_s: f64,
    pub fps_avg: Option<f64>,
    pub low1: Option<f64>,
    pub low01: Option<f64>,
    /// True when lows come from every frame; false when estimated from 1-second samples.
    pub lows_exact: bool,
    pub stutter_count: usize,
    pub stutter_times: Vec<i64>,
    pub cpu_avg: Option<f64>,
    pub core_max_avg: Option<f64>,
    pub game_thread_p90: Option<f64>,
    pub cpu_mhz_p50: Option<f64>,
    pub cpu_mhz_peak: Option<f64>,
    pub cpu_w_p50: Option<f64>,
    pub cpu_w_peak: Option<f64>,
    pub gpu_avg: Option<f64>,
    pub gpu_temp_max: Option<f64>,
    pub gpu_w_p50: Option<f64>,
    pub ram_max: Option<f64>,
    pub ping_gw_p50: Option<f64>,
    pub ping_gw_p99: Option<f64>,
    pub ping_net_p50: Option<f64>,
    pub ping_net_p99: Option<f64>,
    pub ping_loss_pct: Option<f64>,
    pub gpu_vram_peak: Option<f64>,
    pub limiter: String,
    pub findings: Vec<Finding>,
    /// Alert history: time ranges, newest last.
    pub events: Vec<Event>,
}

/// Joins seconds where `bad` holds into ranges (gaps up to `gap_ms` bridged), keeping ranges of at least `min_ms`.
/// `step_ms` is the sample interval, worked out once per analysis.
fn ranges(a: &[&Sample], step_ms: i64, bad: impl Fn(&Sample) -> bool, gap_ms: i64, min_ms: i64) -> Vec<(i64, i64, Vec<usize>)> {
    // Bridge at least 2.5 sample intervals, so 2- or 5-second sampling doesn't split one problem into many.
    let gap_ms = gap_ms.max(step_ms * 5 / 2);
    let mut out: Vec<(i64, i64, Vec<usize>)> = Vec::new();
    for (i, s) in a.iter().enumerate() {
        if !bad(s) {
            continue;
        }
        match out.last_mut() {
            Some(r) if s.t - r.1 <= gap_ms => {
                r.1 = s.t;
                r.2.push(i);
            }
            _ => out.push((s.t, s.t, vec![i])),
        }
    }
    out.retain(|r| r.1 - r.0 >= min_ms);
    out
}

/// A background app's (name, average CPU %, peak RAM GB), as `top_bg` lists them.
pub type BgApp = (String, f64, f64);

/// Router ping at or above this (ms) counts as a local network spike.
const LOCAL_SPIKE_MS: f64 = 30.0;

/// Below this share of its peak clock, while drawing its usual power, the CPU is held by its power limit. The
/// window's chart colours use it too.
pub const POWER_HELD_SHARE: f64 = 0.75;

/// A sample counts as a stutter when its longest frame took over 2.5× the typical frame time and over 25 ms.
pub fn stutter_ms(fps_avg: Option<f64>) -> f64 {
    (1000.0 / fps_avg.unwrap_or(60.0) * 2.5).max(25.0)
}

/// RAM in use (%) at which memory is busy and at which it is nearly full, on a PC with `total_gb` installed: less
/// than 20% (at least 2 GB) free, and less than 8% (at least 1 GB) free. The window rates RAM with the same limits.
/// Unknown size: 80% and 90%.
pub fn ram_limits_pct(total_gb: f64) -> (f64, f64) {
    if total_gb <= 0.0 {
        return (80.0, 90.0);
    }
    (100.0 - 100.0 * (total_gb * 0.2).max(2.0) / total_gb, 100.0 - 100.0 * (total_gb * 0.08).max(1.0) / total_gb)
}

/// Installed RAM worked out from the samples (GB in use ÷ share in use).
fn ram_total_gb(a: &[&Sample]) -> Option<f64> {
    let mut v: Vec<f64> = a.iter().filter_map(|s| Some(s.ram_used_gb? * 100.0 / s.ram?)).filter(|t| t.is_finite() && *t > 0.0).collect();
    pct(&mut v, 0.5)
}

/// Ranges where the router ping spiked or got no reply (only when the router answers pings at all).
fn local_spikes(a: &[&Sample], step_ms: i64) -> Vec<(i64, i64, Vec<usize>)> {
    let pinged = a.iter().any(|s| s.ping_gw.is_some());
    ranges(a, step_ms, |s| pinged && s.ping_gw.is_none_or(|p| p >= LOCAL_SPIKE_MS), 3_000, 2_000)
}

/// A second where the CPU ran below 75% of its peak clock while drawing its usual power: a power cap set the speed.
fn power_held(s: &Sample, peak_mhz: f64, w50: f64) -> bool {
    s.cpu_mhz.is_some_and(|m| m < peak_mhz * POWER_HELD_SHARE) && s.cpu_w.is_some_and(|w| w >= w50 * 0.9)
}

fn dur(ms: i64) -> String {
    let s = (ms / 1000).max(1);
    if s >= 60 { format!("{}m {:02}s", s / 60, s % 60) } else { format!("{s}s") }
}

/// Builds the alert history from analysed seconds.
fn events(sm: &Summary, a: &[&Sample], ram_full: f64, step_ms: i64) -> Vec<Event> {
    let mut ev = Vec::new();
    let push = |ev: &mut Vec<Event>, kind: &str, sev: Severity, title: &str, detail: String, r: &(i64, i64, Vec<usize>)| {
        ev.push(Event { kind: kind.into(), severity: sev, title: title.into(), detail, start_t: r.0, end_t: r.1 })
    };
    let typical = pct(&mut a.iter().filter_map(|s| s.fps).collect::<Vec<_>>(), 0.5);
    if let Some(med) = typical.filter(|m| *m > 30.0) {
        for r in ranges(a, step_ms, |s| s.fps.is_some_and(|f| f < med * 0.7), 3_000, 10_000) {
            let low = r.2.iter().filter_map(|&i| a[i].fps).fold(f64::MAX, f64::min);
            let d = format!("FPS stayed below {:.0} (70% of your typical {med:.0}) for {} and fell to {low:.0}.", med * 0.7, dur(r.1 - r.0));
            push(&mut ev, "fps_drop", Severity::Warn, "FPS drop", d, &r);
        }
    }
    let stutter_ft = stutter_ms(sm.fps_avg);
    for r in ranges(a, step_ms, |s| s.ft_max.is_some_and(|m| m > stutter_ft), 20_000, 1).into_iter().filter(|r| r.2.len() >= 3) {
        let worst = r.2.iter().filter_map(|&i| a[i].ft_max).fold(0.0, f64::max);
        let d = format!("{} stutters within {}; the longest frame took {worst:.0} ms.", r.2.len(), dur(r.1 - r.0));
        push(&mut ev, "stutter", Severity::Warn, "Stutter burst", d, &r);
    }
    for r in ranges(a, step_ms, |s| s.ram.is_some_and(|v| v >= ram_full), 5_000, 30_000) {
        let peak = r.2.iter().filter_map(|&i| a[i].ram).fold(0.0, f64::max);
        push(&mut ev, "ram", Severity::Warn, "High RAM use", format!("Memory stayed at {ram_full:.0}%+ (nearly full for this PC) for {} (peak {peak:.0}%).", dur(r.1 - r.0)), &r);
    }
    let pinged = a.iter().any(|s| s.ping_gw.is_some());
    for r in local_spikes(a, step_ms) {
        // Seconds with no reply have no ping value, so the peak covers only pings that came back.
        let peak = r.2.iter().filter_map(|&i| a[i].ping_gw).filter(|p| *p >= LOCAL_SPIKE_MS).reduce(f64::max);
        let dropped = r.2.iter().any(|&i| a[i].ping_gw.is_none());
        let what = match (peak, dropped) {
            (Some(p), true) => format!("Ping to your router spiked to {p:.0} ms and some pings got no reply"),
            (Some(p), false) => format!("Ping to your router spiked to {p:.0} ms"),
            (None, _) => "Your router stopped answering pings".into(),
        };
        let d = format!("{what} for {}. Local network (Wi-Fi), not the ISP.", dur(r.1 - r.0));
        push(&mut ev, "ping_local", Severity::Bad, "Local network spike", d, &r);
    }
    if let Some(med) = sm.ping_net_p50 {
        let lim = (med * 3.0).max(60.0);
        // A router that never answers pings can't be checked, so it doesn't rule out internet spikes.
        let local_ok = |s: &Sample| !pinged || s.ping_gw.is_some_and(|g| g < LOCAL_SPIKE_MS);
        let tail = if pinged { "while your local network was fine." } else { "(your router doesn't answer pings, so the local network couldn't be checked)." };
        for r in ranges(a, step_ms, |s| local_ok(s) && s.ping_net.is_some_and(|p| p >= lim), 3_000, 2_000) {
            let peak = r.2.iter().filter_map(|&i| a[i].ping_net).fold(0.0, f64::max);
            push(&mut ev, "ping_net", Severity::Warn, "Internet ping spike", format!("Internet ping reached {peak:.0} ms for {} {tail}", dur(r.1 - r.0)), &r);
        }
    }
    if let (Some(peak), Some(w50)) = (sm.cpu_mhz_peak, sm.cpu_w_p50) {
        for r in ranges(a, step_ms, |s| power_held(s, peak, w50), 5_000, 60_000) {
            let d = format!("CPU held near {w50:.0} W and below {:.1} GHz for {} by its power limit.", peak * POWER_HELD_SHARE / 1000.0, dur(r.1 - r.0));
            push(&mut ev, "cpu_power", Severity::Warn, "CPU at its power limit", d, &r);
        }
    }
    for r in ranges(a, step_ms, |s| s.gpu_reasons.is_some_and(|g| (g as u64) & gpu_reason::THERMAL_ANY != 0), 5_000, 10_000) {
        push(&mut ev, "gpu_thermal", Severity::Bad, "GPU thermal throttling", format!("The GPU slowed itself for heat for {}.", dur(r.1 - r.0)), &r);
    }
    ev.sort_by_key(|e| e.start_t);
    merge_nearby(ev, 120_000)
}

/// Joins alerts of the same kind less than `gap_ms` apart, so a value hovering around a threshold
/// reads as one alert ("on and off for 12m") instead of many.
fn merge_nearby(ev: Vec<Event>, gap_ms: i64) -> Vec<Event> {
    let mut out: Vec<(Event, usize)> = Vec::new();
    for e in ev {
        if let Some((last, n)) = out.iter_mut().rev().find(|(x, _)| x.kind == e.kind) {
            if e.start_t - last.end_t <= gap_ms {
                last.end_t = last.end_t.max(e.end_t);
                last.severity = last.severity.max(e.severity);
                *n += 1;
                continue;
            }
        }
        out.push((e, 1));
    }
    out.into_iter()
        .map(|(mut e, n)| {
            if n > 1 {
                e.detail = format!("On and off for {} ({n} episodes). First one: {}", dur(e.end_t - e.start_t), e.detail);
            }
            e
        })
        .collect()
}

/// Percentile `p` (0..1) of `v`; sorts `v`. To read several percentiles of one column, sort once and use `at`.
pub fn pct(v: &mut [f64], p: f64) -> Option<f64> {
    v.sort_by(|a, b| a.total_cmp(b));
    at(v, p)
}

/// Percentile `p` (0..1) of an already sorted slice.
fn at(sorted: &[f64], p: f64) -> Option<f64> {
    (!sorted.is_empty()).then(|| sorted[(((sorted.len() - 1) as f64) * p).round() as usize])
}

/// A column, sorted once, for reading several percentiles.
fn sorted(mut v: Vec<f64>) -> Vec<f64> {
    v.sort_by(|a, b| a.total_cmp(b));
    v
}

/// Typical time between samples in seconds (median gap), so sample counts can be turned into time.
/// The collector samples every 1, 2 or 5 s; imported data may use other intervals.
pub fn interval_s(all: &[Sample]) -> f64 {
    let mut gaps: Vec<f64> = all.windows(2).map(|w| (w[1].t - w[0].t) as f64 / 1000.0).filter(|g| *g > 0.0).collect();
    pct(&mut gaps, 0.5).unwrap_or(1.0).clamp(0.5, 10.0)
}

fn avg(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn col(samples: &[&Sample], f: impl Fn(&Sample) -> Option<f64>) -> Vec<f64> {
    samples.iter().filter_map(|s| f(s)).filter(|v| v.is_finite()).collect()
}

/// Seconds that count for analysis: game in front and actually rendering (excludes alt-tab and loading).
pub fn analysed(s: &Sample) -> bool {
    s.fg && s.fps.is_some_and(|f| f >= 20.0)
}

pub fn summarize(all: &[Sample], hist: Option<&FrameHist>, top_bg: &[(String, f64, f64)]) -> Summary {
    let mut sm = Summary::default();
    if all.is_empty() {
        sm.limiter = "No data yet".into();
        return sm;
    }
    sm.duration_s = (all.last().unwrap().t - all.first().unwrap().t) as f64 / 1000.0;
    let a = analysed_samples(all);
    let interval = interval_s(all);
    sm.analysed_s = a.len() as f64 * interval;

    // Frame rate and lows.
    match hist.filter(|h| h.count() > 100) {
        Some(h) => {
            sm.fps_avg = h.avg_fps();
            sm.low1 = h.low_fps(1.0);
            sm.low01 = h.low_fps(0.1);
            sm.lows_exact = true;
        }
        None => {
            sm.fps_avg = avg(&col(&a, |s| s.fps));
            sm.low1 = pct(&mut col(&a, |s| s.low1), 0.5);
            sm.low01 = pct(&mut col(&a, |s| s.low01), 0.5);
        }
    }

    // Stutters: a frame taking 2.5x the typical frame time and over 25 ms.
    let stutter_ft = stutter_ms(sm.fps_avg);
    for s in &a {
        if let Some(m) = s.ft_max {
            if m > stutter_ft {
                sm.stutter_count += 1;
                if sm.stutter_times.len() < 50 {
                    sm.stutter_times.push(s.t);
                }
            }
        }
    }

    sm.cpu_avg = avg(&col(&a, |s| s.cpu));
    sm.core_max_avg = avg(&col(&a, |s| s.core_max));
    sm.game_thread_p90 = pct(&mut col(&a, |s| s.game_thread), 0.9);
    sm.cpu_mhz_p50 = pct(&mut col(&a, |s| s.cpu_mhz), 0.5);
    // Peak over the whole session (menus included) shows what the CPU *can* reach.
    sm.cpu_mhz_peak = pct(&mut col(&all.iter().collect::<Vec<_>>(), |s| s.cpu_mhz), 0.98);
    sm.cpu_w_p50 = pct(&mut col(&a, |s| s.cpu_w), 0.5);
    sm.cpu_w_peak = pct(&mut col(&all.iter().collect::<Vec<_>>(), |s| s.cpu_w), 0.98);
    sm.gpu_avg = avg(&col(&a, |s| s.gpu));
    sm.gpu_temp_max = col(&a, |s| s.gpu_temp).into_iter().reduce(f64::max);
    sm.gpu_w_p50 = pct(&mut col(&a, |s| s.gpu_w), 0.5);
    sm.ram_max = col(&a, |s| s.ram).into_iter().reduce(f64::max);
    let gw = sorted(col(&a, |s| s.ping_gw));
    let net = sorted(col(&a, |s| s.ping_net));
    sm.ping_gw_p50 = at(&gw, 0.5);
    sm.ping_gw_p99 = at(&gw, 0.99);
    sm.ping_net_p50 = at(&net, 0.5);
    sm.ping_net_p99 = at(&net, 0.99);
    // Loss only counts targets that answered at least once: the feature can be off, and many routers
    // never answer pings at all, which is not packet loss.
    let gw_seen = a.iter().any(|s| s.ping_gw.is_some());
    let net_seen = a.iter().any(|s| s.ping_net.is_some());
    let targets = gw_seen as usize + net_seen as usize;
    if targets > 0 {
        let lost: usize = a.iter().map(|s| (gw_seen && s.ping_gw.is_none()) as usize + (net_seen && s.ping_net.is_none()) as usize).sum();
        sm.ping_loss_pct = Some(lost as f64 * 100.0 / (a.len() * targets) as f64);
    }

    sm.gpu_vram_peak = col(&a, |s| s.gpu_vram_gb).into_iter().reduce(f64::max);
    let ram_total = ram_total_gb(&a);
    let ram_full = ram_limits_pct(ram_total.unwrap_or(0.0)).1;
    diagnose(&mut sm, &a, top_bg, interval, ram_full);
    sm.events = events(&sm, &a, ram_full, (interval * 1000.0) as i64);
    sm
}

/// Analysed samples as the report uses them (also for the breakdown tables in the window). Games that don't present
/// through DXGI (OpenGL, some Vulkan) have no FPS; then all in-focus time is analysed.
pub fn analysed_samples(all: &[Sample]) -> Vec<&Sample> {
    let has_fps = all.iter().any(|s| s.fps.is_some_and(|f| f > 0.0));
    all.iter().filter(|s| if has_fps { analysed(s) } else { s.fg }).collect()
}

/// Mean, 1st and 99th percentile of one column over analysed samples.
pub fn stat(a: &[&Sample], f: impl Fn(&Sample) -> Option<f64>) -> (Option<f64>, Option<f64>, Option<f64>) {
    let v = sorted(col(a, f));
    (avg(&v), at(&v, 0.01), at(&v, 0.99))
}

fn share(a: &[&Sample], f: impl Fn(&Sample) -> bool) -> f64 {
    if a.is_empty() {
        return 0.0;
    }
    a.iter().filter(|s| f(s)).count() as f64 / a.len() as f64
}

const POWER_FIX: &str = "Plug in and use the highest power mode: Windows Settings > Power > Best performance, plus Turbo/Performance in \
     the laptop maker's app (e.g. PredatorSense, Armoury Crate, Legion Space, MSI Center, Alienware Command Center). \
     On a desktop, check the CPU power limits in the BIOS.";

fn diagnose(sm: &mut Summary, a: &[&Sample], top_bg: &[(String, f64, f64)], interval: f64, ram_full: f64) {
    let mut f = Vec::new();
    if a.len() < 10 {
        sm.limiter = "Not enough gameplay recorded yet".into();
        f.push(Finding {
            severity: Severity::Info,
            title: "Needs more gameplay".into(),
            detail: "Analysis needs at least 10 samples with the game in front (and rendering at 20+ FPS when FPS is available). Alt-tab and loading time are left out.".into(),
            fix: None,
        });
        sm.findings = f;
        return;
    }

    // None = not measured (tracking off, no counter, or imported data without it). Never treat it as 0%.
    let gpu = sm.gpu_avg;
    let thread = sm.game_thread_p90;
    let core = sm.core_max_avg;
    let fps_vals: Vec<f64> = a.iter().filter_map(|s| s.fps).collect();
    let capped = {
        let v = sorted(fps_vals);
        match (at(&v, 0.5), at(&v, 0.9)) {
            (Some(p50), Some(p90)) => p50 > 30.0 && (p90 - p50) / p50 < 0.03,
            _ => false,
        }
    };

    // 1. What is the main limiter?
    let cpu_busy = thread.is_some_and(|t| t >= 80.0) || core.is_some_and(|c| c >= 85.0);
    let cpu_bound = gpu.is_some_and(|g| g < 85.0) && cpu_busy;
    // Whether the CPU side is what sets FPS (as far as the data can tell).
    let cpu_limits = match gpu {
        Some(g) => g < 85.0,
        None => cpu_busy,
    };
    sm.limiter = if capped {
        "FPS cap (frame-rate limit reached)".into()
    } else if let Some(g) = gpu {
        if g >= 90.0 {
            "GPU (graphics card fully used)".into()
        } else if cpu_bound {
            "CPU (game's main thread)".into()
        } else if g < 85.0 {
            "CPU / game engine (GPU has headroom)".into()
        } else {
            "Balanced".into()
        }
    } else if cpu_busy {
        "Likely CPU (GPU not measured)".into()
    } else {
        "Not enough data (GPU not measured)".into()
    };
    if capped {
        f.push(Finding {
            severity: Severity::Good,
            title: "Frame rate is capped".into(),
            detail: format!("FPS stays flat around {:.0}, so a limit is holding it, not your hardware.", sm.fps_avg.unwrap_or(0.0)),
            fix: None,
        });
    } else if let Some(g) = gpu.filter(|g| *g >= 90.0) {
        f.push(Finding {
            severity: Severity::Info,
            title: "GPU-bound".into(),
            detail: format!("The graphics card averaged {g:.0}% busy. Lower graphics settings or resolution raise FPS."),
            fix: None,
        });
    } else if let Some(g) = gpu.filter(|g| *g < 85.0) {
        let thread_part = thread.map(|t| format!(" while the game's busiest thread reached {t:.0}% of a core (90th percentile)")).unwrap_or_default();
        f.push(Finding {
            severity: Severity::Info,
            title: "CPU-bound".into(),
            detail: format!("The GPU averaged only {g:.0}% busy{thread_part}. The CPU decides your FPS here, so CPU speed matters most."),
            fix: None,
        });
    }
    if gpu.is_none() {
        f.push(Finding {
            severity: Severity::Info,
            title: "GPU not measured".into(),
            detail: "GPU tracking was off in Settings, or Windows reported no GPU usage, so RigPulse can't tell whether the graphics card was the limit.".into(),
            fix: None,
        });
    }

    // 2. Is the CPU being held back by its power limit?
    if let (Some(mhz), Some(peak), Some(w)) = (sm.cpu_mhz_p50, sm.cpu_mhz_peak, sm.cpu_w_p50) {
        let ws = sorted(a.iter().filter_map(|s| s.cpu_w).collect());
        let flat = match (at(&ws, 0.1), at(&ws, 0.9)) {
            (Some(lo), Some(hi)) => w > 0.0 && (hi - lo) / w < 0.25,
            _ => false,
        };
        let held = share(a, |s| power_held(s, peak, w));
        if peak > 0.0 && mhz < peak * POWER_HELD_SHARE && flat {
            f.push(Finding {
                severity: if cpu_limits { Severity::Bad } else { Severity::Warn },
                title: "CPU held back by its power limit".into(),
                detail: format!(
                    "In game the CPU sat at about {w:.0} W and {:.1} GHz, but it reached {:.1} GHz at other times. \
                     Its power draw is flat, so a power cap (not the game) is setting the speed.",
                    mhz / 1000.0,
                    peak / 1000.0
                ),
                fix: Some(POWER_FIX.into()),
            });
        } else if peak > 0.0 && held >= 0.2 {
            // On and off: the median clock looks fine, but long stretches were capped.
            f.push(Finding {
                severity: if cpu_limits { Severity::Bad } else { Severity::Warn },
                title: "CPU held back by its power limit".into(),
                detail: format!(
                    "For {:.0}% of play (about {}) the CPU sat near {w:.0} W and below {:.1} GHz, but it reached {:.1} GHz at other times. \
                     A power cap, not the game, set its speed then.",
                    held * 100.0,
                    dur((held * sm.analysed_s * 1000.0) as i64),
                    peak * POWER_HELD_SHARE / 1000.0,
                    peak / 1000.0
                ),
                fix: Some(POWER_FIX.into()),
            });
        }
    }
    let limited = share(a, |s| s.cpu_limit.is_some_and(|l| l < 99.0));
    if limited > 0.2 {
        f.push(Finding {
            severity: Severity::Warn,
            title: "CPU performance limit active".into(),
            detail: format!("Windows reported a CPU performance limit in {:.0}% of gameplay.", limited * 100.0),
            fix: Some("Check temperatures and the laptop power mode.".into()),
        });
    }

    // 3. GPU throttling.
    let busy: Vec<&Sample> = a.iter().copied().filter(|s| s.gpu.is_some_and(|g| g >= 80.0)).collect();
    let thermal = share(&busy, |s| s.gpu_reasons.is_some_and(|r| (r as u64) & gpu_reason::THERMAL_ANY != 0));
    let power = share(&busy, |s| s.gpu_reasons.is_some_and(|r| (r as u64) & gpu_reason::SW_POWER_CAP != 0));
    if busy.len() > 10 && thermal > 0.1 {
        f.push(Finding {
            severity: Severity::Bad,
            title: "GPU thermal throttling".into(),
            detail: format!("The GPU slowed itself for heat in {:.0}% of busy seconds.", thermal * 100.0),
            fix: Some("Improve airflow: clean dust from vents and fans; on a laptop use a stand or cooling pad, on a desktop check case fans.".into()),
        });
    } else if busy.len() as f64 * interval >= 60.0 && power > 0.3 {
        // At least a minute of heavy GPU use, so a few busy seconds in a long session don't make a finding.
        f.push(Finding {
            severity: Severity::Info,
            title: "GPU at its power limit".into(),
            detail: format!(
                "In the {} the GPU was 80%+ busy, it was at its power cap {:.0}% of the time. Normal on laptops; a higher power mode raises the cap.",
                dur((busy.len() as f64 * interval * 1000.0) as i64),
                power * 100.0
            ),
            fix: None,
        });
    }
    if let Some(t) = sm.gpu_temp_max.filter(|t| *t >= 87.0) {
        f.push(Finding {
            severity: Severity::Warn,
            title: "GPU running hot".into(),
            detail: format!("GPU reached {t:.0} °C."),
            fix: Some("Check fan mode and airflow.".into()),
        });
    }

    // 4. Stutter.
    let per10 = sm.stutter_count as f64 / (sm.analysed_s / 600.0).max(0.1);
    if sm.stutter_count > 0 && per10 >= 2.0 {
        let n = sm.stutter_count;
        let which = if interval < 1.5 {
            format!("{n} second{}", if n == 1 { "" } else { "s" })
        } else {
            format!("{n} of the {interval:.0}-second samples")
        };
        f.push(Finding {
            severity: if per10 >= 6.0 { Severity::Bad } else { Severity::Warn },
            title: "Stutters".into(),
            detail: format!("{which} contained a long frame (about {per10:.1} per 10 minutes). They are marked on the charts."),
            fix: None,
        });
    }

    // 5. Network. Spike episodes count too: dropped pings have no value, so the 99th percentile can miss them.
    let spikes = local_spikes(a, (interval * 1000.0) as i64).len();
    let p99_high = sm.ping_gw_p99.is_some_and(|p| p > LOCAL_SPIKE_MS);
    if p99_high || spikes >= 3 {
        let worst = a.iter().filter_map(|s| s.ping_gw).reduce(f64::max).unwrap_or(0.0);
        f.push(Finding {
            severity: if p99_high || spikes >= 6 { Severity::Bad } else { Severity::Warn },
            title: "Local network spikes (PC to router)".into(),
            detail: if spikes > 0 {
                format!(
                    "Ping to your own router went over {LOCAL_SPIKE_MS:.0} ms or got no reply {spikes} time{} (typical {:.0} ms, worst reply {worst:.0} ms). \
                     This is between the PC and the router, not your ISP.",
                    if spikes == 1 { "" } else { "s" },
                    sm.ping_gw_p50.unwrap_or(0.0)
                )
            } else {
                format!(
                    "Ping to your own router spiked to {:.0} ms (99th percentile, typical {:.0} ms). This is between the PC and the router, not your ISP.",
                    sm.ping_gw_p99.unwrap_or(0.0),
                    sm.ping_gw_p50.unwrap_or(0.0)
                )
            },
            fix: Some("On Wi-Fi: use a cable or powerline adapter, move closer to the router, or use the 5/6 GHz band. On a cable: try another cable or router port.".into()),
        });
    } else if let (Some(n99), Some(n50)) = (sm.ping_net_p99, sm.ping_net_p50) {
        if n99 > n50 * 3.0 && n99 > 60.0 {
            let local = if sm.ping_gw_p50.is_some() {
                " while the local link was fine."
            } else {
                ". Your router doesn't answer pings, so the local link couldn't be checked."
            };
            f.push(Finding {
                severity: Severity::Warn,
                title: "Internet ping spikes".into(),
                detail: format!("Ping beyond your router spiked to {n99:.0} ms (typical {n50:.0} ms){local}"),
                fix: Some("Pause downloads and streams on the network; if it persists, it is the ISP.".into()),
            });
        }
    }
    if let Some(l) = sm.ping_loss_pct.filter(|l| *l > 1.0) {
        f.push(Finding {
            severity: Severity::Warn,
            title: "Packet loss".into(),
            detail: format!("{l:.1}% of pings got no reply."),
            fix: None,
        });
    }

    // 6. Memory and background apps.
    if let Some(r) = sm.ram_max.filter(|r| *r >= ram_full) {
        f.push(Finding {
            severity: Severity::Warn,
            title: "RAM nearly full".into(),
            detail: format!("Memory use peaked at {r:.0}%, at or above the {ram_full:.0}% where this PC has almost no memory left free."),
            fix: Some("Close browsers, launchers and recorders while playing.".into()),
        });
    }
    let heavy: Vec<String> = top_bg
        .iter()
        .filter(|(_, avg, _)| *avg >= 2.0)
        .take(3)
        .map(|(n, avg, _)| format!("{n} ({avg:.1}%)"))
        .collect();
    if !heavy.is_empty() {
        f.push(Finding {
            severity: Severity::Info,
            title: "Busy background apps".into(),
            detail: format!("Using CPU while you played: {}.", heavy.join(", ")),
            fix: Some("Add them to 'Close during games' in Settings if you don't need them.".into()),
        });
    }

    if f.iter().all(|x| x.severity <= Severity::Info) {
        f.push(Finding { severity: Severity::Good, title: "No problems found".into(), detail: "Nothing held this session back beyond the normal limiter.".into(), fix: None });
    }
    f.sort_by_key(|x| std::cmp::Reverse(x.severity));
    sm.findings = f;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A normal in-game sample: game in front, varying FPS (not capped), GPU-bound, all sensors present.
    fn base(i: i64, step_ms: i64) -> Sample {
        Sample {
            t: 1_700_000_000_000 + i * step_ms,
            fps: Some(140.0 + (i % 7) as f64 * 5.0),
            low1: Some(100.0),
            low01: Some(80.0),
            ft_max: Some(9.0),
            cpu: Some(40.0),
            core_max: Some(60.0),
            game_thread: Some(55.0),
            gpu: Some(95.0),
            ping_gw: Some(3.0),
            ping_net: Some(20.0),
            ram: Some(50.0),
            fg: true,
            ..Default::default()
        }
    }

    fn session(n: i64, step_ms: i64, edit: impl Fn(i64, &mut Sample)) -> Vec<Sample> {
        (0..n)
            .map(|i| {
                let mut s = base(i, step_ms);
                edit(i, &mut s);
                s
            })
            .collect()
    }

    fn has(sm: &Summary, title: &str) -> bool {
        sm.findings.iter().any(|f| f.title == title)
    }

    #[test]
    fn normal_one_second_session() {
        let sm = summarize(&session(600, 1000, |_, _| {}), None, &[]);
        assert_eq!(sm.analysed_s, 600.0);
        assert!(sm.limiter.starts_with("GPU"), "{}", sm.limiter);
        assert_eq!(sm.ping_loss_pct, Some(0.0));
    }

    #[test]
    fn capped_fps_is_detected() {
        let sm = summarize(&session(300, 1000, |_, s| s.fps = Some(144.0)), None, &[]);
        assert!(sm.limiter.starts_with("FPS cap"), "{}", sm.limiter);
    }

    #[test]
    fn router_that_ignores_ping_is_not_packet_loss() {
        let sm = summarize(&session(300, 1000, |_, s| s.ping_gw = None), None, &[]);
        assert_eq!(sm.ping_loss_pct, Some(0.0));
        assert!(!has(&sm, "Packet loss"));
    }

    #[test]
    fn real_packet_loss_is_still_reported() {
        // Internet ping lost in 1 of every 10 samples: 10% of one target = 5% of all pings.
        let sm = summarize(&session(300, 1000, |i, s| if i % 10 == 0 { s.ping_net = None }), None, &[]);
        assert!((sm.ping_loss_pct.unwrap() - 5.0).abs() < 0.01, "{:?}", sm.ping_loss_pct);
        assert!(has(&sm, "Packet loss"));
    }

    #[test]
    fn internet_spikes_are_found_when_router_ignores_ping() {
        let sm = summarize(
            &session(300, 1000, |i, s| {
                s.ping_gw = None;
                if (100..110).contains(&i) {
                    s.ping_net = Some(200.0);
                }
            }),
            None,
            &[],
        );
        assert!(sm.events.iter().any(|e| e.kind == "ping_net"), "{:?}", sm.events);
    }

    #[test]
    fn gpu_not_measured_is_not_zero_percent() {
        let sm = summarize(&session(300, 1000, |_, s| s.gpu = None), None, &[]);
        assert_eq!(sm.limiter, "Not enough data (GPU not measured)");
        assert!(has(&sm, "GPU not measured"));
        assert!(sm.findings.iter().all(|f| !f.detail.contains("0% busy")));
    }

    #[test]
    fn gpu_not_measured_with_busy_thread_is_likely_cpu() {
        let sm = summarize(
            &session(300, 1000, |_, s| {
                s.gpu = None;
                s.game_thread = Some(95.0);
            }),
            None,
            &[],
        );
        assert_eq!(sm.limiter, "Likely CPU (GPU not measured)");
    }

    #[test]
    fn missing_thread_data_is_not_zero_percent_of_a_core() {
        let sm = summarize(
            &session(300, 1000, |_, s| {
                s.gpu = Some(40.0);
                s.game_thread = None;
            }),
            None,
            &[],
        );
        let cpu = sm.findings.iter().find(|f| f.title == "CPU-bound").expect("CPU-bound finding");
        assert!(!cpu.detail.contains("of a core"), "{}", cpu.detail);
    }

    #[test]
    fn five_second_sampling_counts_real_time() {
        // 10 minutes at 5 s = 120 samples; 4 of them contain a 60 ms frame.
        let sm = summarize(&session(120, 5000, |i, s| if i % 30 == 0 { s.ft_max = Some(60.0) }), None, &[]);
        assert_eq!(sm.analysed_s, 600.0);
        assert_eq!(sm.stutter_count, 4);
        let st = sm.findings.iter().find(|f| f.title == "Stutters").expect("stutter finding");
        assert_eq!(st.severity, Severity::Warn);
        assert!(st.detail.contains("about 4.0 per 10 minutes") && st.detail.contains("5-second samples"), "{}", st.detail);
    }

    #[test]
    fn interval_defaults_to_one_second() {
        assert_eq!(interval_s(&[]), 1.0);
        assert_eq!(interval_s(&session(1, 1000, |_, _| {})), 1.0);
        assert_eq!(interval_s(&session(50, 3000, |_, _| {})), 3.0);
    }

    #[test]
    fn router_dropout_is_not_called_0_ms() {
        // Four 3-second dropouts: no reply, so no ping value. The 99th percentile stays low.
        let s = session(600, 1000, |i, s| {
            if i % 150 < 3 {
                s.ping_gw = None;
            }
        });
        let sm = summarize(&s, None, &[]);
        let local: Vec<_> = sm.events.iter().filter(|e| e.kind == "ping_local").collect();
        assert!(!local.is_empty());
        assert!(local.iter().all(|e| !e.detail.contains("0 ms") && e.detail.contains("stopped answering")), "{local:?}");
        assert!(sm.ping_gw_p99.is_some_and(|p| p <= 30.0));
        assert!(has(&sm, "Local network spikes (PC to router)"), "{:?}", sm.findings);
    }

    #[test]
    fn ram_is_rated_by_how_much_this_pc_has_free() {
        // 32 GB: "nearly full" from 92% (2.6 GB free); 91% is still fine.
        let ram = |pct: f64, total: f64| move |_: i64, s: &mut Sample| {
            s.ram = Some(pct);
            s.ram_used_gb = Some(total * pct / 100.0);
        };
        assert!(!has(&summarize(&session(300, 1000, ram(91.0, 32.0)), None, &[]), "RAM nearly full"));
        assert!(has(&summarize(&session(300, 1000, ram(93.0, 32.0)), None, &[]), "RAM nearly full"));
        // 8 GB: from 87.5% (1 GB free), so 89% already counts.
        assert!(has(&summarize(&session(300, 1000, ram(89.0, 8.0)), None, &[]), "RAM nearly full"));
        let (busy, full) = ram_limits_pct(32.0);
        assert_eq!((busy.round(), full.round()), (80.0, 92.0));
    }

    #[test]
    fn cpu_capped_part_of_the_time_is_a_finding() {
        // 30% of play held at 3.0 GHz by a 35 W cap, the rest at 5.0 GHz: the median clock looks fine.
        let s = session(600, 1000, |i, s| {
            s.cpu_w = Some(35.0);
            s.cpu_mhz = Some(if i < 180 { 3000.0 } else { 5000.0 });
        });
        let sm = summarize(&s, None, &[]);
        let f = sm.findings.iter().find(|f| f.title == "CPU held back by its power limit").expect("finding");
        assert!(f.detail.starts_with("For 30% of play"), "{}", f.detail);
    }
}

