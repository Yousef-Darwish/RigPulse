//! RigPulse collector. Idles (one process scan every 2 s) until a game runs, then records one sample per
//! interval to `<data>\sessions\<id>\` until the game exits. A game is either in the library (found by the
//! launcher scan, matched by install folder + a visible window) or listed by exe name in config.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod frames;
mod install;
mod ping;
mod procs;
mod sensors;
mod wifi_reset;

use rigpulse_common::config::{Config, Watched};
use rigpulse_common::library::{self, Library};
use rigpulse_common::{db, hist, now_ms, report};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS};

fn log(msg: &str) {
    let path = rigpulse_common::data_dir().join("agent.log");
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {msg}", now_ms());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--install") => return report_result(install::install()),
        Some("--uninstall") => return report_result(install::uninstall()),
        Some("--stop") => return report_result(install::stop()),
        Some("--probe") => return probe(args.get(2).and_then(|p| p.parse().ok()).unwrap_or(0)),
        Some("--reanalyze") => return reanalyze(),
        Some("--allow-fps") => {
            let r = install::allow_fps(args.get(2).map(String::as_str).unwrap_or_default());
            if let Err(e) = &r {
                log(&format!("allow-fps failed: {e}"));
            }
            std::process::exit(if r.is_ok() { 0 } else { 1 });
        }
        _ => {}
    }

    // One collector at a time.
    let name: Vec<u16> = "Local\\RigPulseAgent\0".encode_utf16().collect();
    let _mutex = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }
    // Never compete with the game for CPU time.
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
    }

    let store = match db::open_rw() {
        Ok(s) => s,
        Err(e) => return log(&format!("storage open failed: {e}")),
    };
    let _ = db::close_orphans(&store);
    // Apps closed for a game the last run never got to reopen (stopped mid-game).
    let pending = procs::take_closed();
    if !pending.is_empty() {
        log(&format!("reopening apps left closed by the last run: {}", pending.iter().map(|c| c.exe.as_str()).collect::<Vec<_>>().join(", ")));
        procs::reopen(&pending);
    }

    // Pick up games installed since last time.
    let mut lib = Library::load();
    let new = lib.merge(library::scan());
    lib.save();
    let mut cfg = Watched::new(rigpulse_common::config_path(), Config::load);
    let pruned = db::prune(&store, cfg.value.keep_days, cfg.value.max_storage_mb);
    log(&format!("collector started: {} games in library ({new} new), {pruned} old sessions pruned", lib.games.len()));
    let caps = check_caps();
    log(&format!(
        "capabilities: fps={} gpu={} ({}) cpu_power={}{}",
        caps.fps_ok,
        caps.gpu_source,
        caps.gpu_name,
        caps.cpu_power,
        if caps.fps_ok { String::new() } else { format!(" fps_error={}", caps.fps_error) }
    ));
    caps.save();

    // Add-on, off by default: it checks the setting itself and idles while it is off.
    wifi_reset::start(log);

    let mut libw = Watched::new(rigpulse_common::data_dir().join("library.json"), Library::load);
    let mut det = Detector::default();
    let mut idle_ticks = 0u32;
    loop {
        // Settings changed in the UI: drop cached decisions.
        if cfg.refresh(Config::load) | libw.refresh(Library::load) {
            det.cache.clear();
        }
        // Every 10 s while idle (the loop runs every 2 s); the UI treats 30 s without one as "off".
        if idle_ticks.is_multiple_of(5) {
            let _ = db::heartbeat(&store, "idle");
        }
        idle_ticks = idle_ticks.wrapping_add(1);
        if let Some(found) = det.find(&cfg.value, &libw.value) {
            log(&format!("game detected: {} ({}) pid {} via {}", found.name, found.exe, found.pid, found.detected_by));
            record(&store, &cfg.value, &found);
            let _ = db::prune(&store, cfg.value.keep_days, cfg.value.max_storage_mb);
            det.cache.clear();
            det.done.insert(found.pid);
            idle_ticks = 0;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Tests what this PC supports: frame capture permission, GPU source, CPU power counter.
fn check_caps() -> rigpulse_common::Caps {
    let fps = frames::FrameTrace::start(0);
    let gpu = sensors::Gpu::new();
    let mut cpu = sensors::Cpu::new();
    std::thread::sleep(Duration::from_millis(1100));
    let watts = cpu.as_mut().and_then(|c| c.read().watts);
    rigpulse_common::Caps {
        checked_ms: now_ms(),
        fps_ok: fps.is_ok(),
        fps_error: fps.err().unwrap_or_default(),
        gpu_source: gpu.as_ref().map_or("none", |g| g.source()).to_string(),
        gpu_name: gpu.as_ref().map(|g| g.name()).filter(|n| !n.is_empty()).unwrap_or_else(rigpulse_common::gpu_name),
        cpu_power: watts.is_some(),
    }
}

struct Found {
    pid: u32,
    exe: String,
    name: String,
    path: String,
    detected_by: String,
}

/// Caches the per-process decision so each new process costs one path lookup, once.
#[derive(Default)]
struct Detector {
    cache: HashMap<u32, Option<(String, String, String)>>, // pid -> (game name, source, exe path)
    /// Processes already recorded: one process never starts a second session.
    done: HashSet<u32>,
}

impl Detector {
    fn find(&mut self, cfg: &Config, lib: &Library) -> Option<Found> {
        let mut list = procs::list();
        let alive: HashSet<u32> = list.iter().map(|p| p.pid).collect();
        self.cache.retain(|pid, _| alive.contains(pid));
        self.done.retain(|pid| alive.contains(pid));
        list.retain(|p| !self.done.contains(&p.pid));

        for p in &list {
            if cfg.is_listed_game(&p.exe) && !cfg.is_ignored(&p.exe) {
                let name = p.exe.trim_end_matches(".exe").trim_end_matches("-Win64-Shipping").to_string();
                let path = procs::image_path(p.pid).unwrap_or_default();
                let name = lib.find(&path).map(|g| g.name.clone()).unwrap_or(name);
                return Some(Found { pid: p.pid, exe: p.exe.clone(), name, path, detected_by: "list".into() });
            }
        }
        if !cfg.auto_detect {
            return None;
        }
        let mut candidates = Vec::new();
        for p in &list {
            if cfg.is_ignored(&p.exe) {
                continue;
            }
            let entry = self.cache.entry(p.pid).or_insert_with(|| {
                if library::is_helper(&p.exe) {
                    return None;
                }
                let path = procs::image_path(p.pid)?;
                lib.find(&path).map(|g| (g.name.clone(), g.source.clone(), path))
            });
            if let Some((name, source, path)) = entry {
                candidates.push(Found { pid: p.pid, exe: p.exe.clone(), name: name.clone(), path: path.clone(), detected_by: format!("library:{source}") });
            }
        }
        if candidates.is_empty() {
            return None;
        }
        // Only the process that actually shows the game window (skips background helpers).
        let windowed = procs::windowed_pids();
        candidates.into_iter().find(|c| windowed.contains(&c.pid))
    }
}

/// Diagnostic: prints 5 seconds of sensor readings for `pid` (0 = no game) to stdout.
fn probe(pid: u32) {
    println!("caps: {:?}", check_caps());
    let trace = frames::FrameTrace::start(pid).map_err(|e| println!("frames: unavailable ({e})")).ok();
    let pinger = ping::Pinger::start();
    let mut cpu = sensors::Cpu::new();
    let gpu = sensors::Gpu::new();
    println!("pdh: {} | nvml: {}", cpu.is_some(), gpu.is_some());
    let mut gc = procs::GameCpu::new(pid);
    for _ in 0..5 {
        std::thread::sleep(Duration::from_secs(1));
        let c = cpu.as_mut().map(|c| c.read()).unwrap_or_default();
        let g = gpu.as_ref().map(|g| g.read()).unwrap_or_default();
        let p = pinger.read();
        let presents = trace.as_ref().map(|t| t.drain().len());
        println!(
            "cpu {:?}% core_max {:?} mhz {:?} W {:?} | gpu {:?}% {:?}C | ping {:?}/{:?} | thread {:?} | presents/s {:?}",
            c.utility, c.core_max, c.mhz, c.watts, g.util, g.temp, p.gw, p.net, gc.busiest_thread_pct(), presents
        );
    }
    let mut lib = Library::default();
    lib.merge(library::scan());
    for g in &lib.games {
        println!("library: [{}] {} -> {}", g.source, g.name, g.path);
    }
}

/// Rebuilds `summary.json` for every finished session with the current analysis rules.
/// Lows come from the stored per-second data (the full frame histogram only exists while recording).
fn reanalyze() {
    let Ok(store) = db::open_rw() else { return };
    let mut n = 0;
    for s in db::sessions(&store, i64::MAX).unwrap_or_default().into_iter().filter(|s| s.end_ms.is_some()) {
        let samples = db::samples(&store, s.id).unwrap_or_default();
        let top = db::top_procs(&store, s.id, 8).unwrap_or_default();
        let mut sm = report::summarize(&samples, None, &top);
        // Keep exact lows recorded live, if the old summary had them.
        if let Some(old) = s.summary.as_deref().and_then(|j| serde_json::from_str::<report::Summary>(j).ok()).filter(|o| o.lows_exact) {
            sm.fps_avg = old.fps_avg;
            sm.low1 = old.low1;
            sm.low01 = old.low01;
            sm.lows_exact = true;
        }
        if db::end_session(&store, s.id, s.end_ms.unwrap(), &serde_json::to_string_pretty(&sm).unwrap_or_default()).is_ok() {
            n += 1;
        }
    }
    log(&format!("reanalyzed {n} sessions"));
}

fn report_result(r: Result<(), String>) {
    match r {
        Ok(()) => log("install/uninstall ok"),
        Err(e) => log(&format!("install/uninstall failed: {e}")),
    }
}

/// When the next sample is due. Normally one interval after the last one; if the loop fell more than an interval
/// behind (a long stall, or a sleep the timer counted), the schedule restarts from now, so missed samples are
/// skipped instead of written back-to-back with nearly the same time.
fn next_tick(due: Instant, now: Instant, interval: Duration) -> Instant {
    let next = due + interval;
    if next <= now {
        now + interval
    } else {
        next
    }
}

fn record(store: &db::Store, cfg: &Config, found: &Found) {
    let f = &cfg.features;
    let gpu = if f.gpu { sensors::Gpu::new() } else { None };
    let meta = db::Session {
        game: found.name.clone(),
        exe: found.exe.clone(),
        exe_path: found.path.clone(),
        detected_by: found.detected_by.clone(),
        start_ms: now_ms(),
        sample_secs: cfg.sample_interval().as_secs(),
        features: f.clone(),
        pc: db::PcInfo {
            cpu: rigpulse_common::cpu_name(),
            cpu_threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
            gpu: gpu.as_ref().map(|g| g.name()).filter(|n| !n.is_empty()).unwrap_or_else(rigpulse_common::gpu_name),
            ram_gb: rigpulse_common::memory().map_or(0.0, |m| (m.total_gb * 10.0).round() / 10.0),
        },
        ..Default::default()
    };
    let (sid, mut out) = match db::start_session(store, meta) {
        Ok(x) => x,
        Err(e) => return log(&format!("session start failed: {e}")),
    };
    let pid = found.pid;

    // Closing politely can take a few seconds, so it runs beside the recording.
    let names = cfg.close_during_game.clone();
    let remember = cfg.reopen_after_game;
    let closer = (!names.is_empty()).then(|| {
        std::thread::spawn(move || {
            let (closed, left) = procs::close_apps(&names);
            if remember {
                procs::save_closed(&closed);
            }
            if !closed.is_empty() {
                log(&format!("closed for game: {}", closed.iter().map(|c| c.exe.as_str()).collect::<Vec<_>>().join(", ")));
            }
            if !left.is_empty() {
                log(&format!("left running (a window stayed open, maybe unsaved work): {}", left.join(", ")));
            }
            closed
        })
    });

    let trace = if f.fps {
        frames::FrameTrace::start(pid).map_err(|e| log(&format!("frame trace unavailable: {e}"))).ok()
    } else {
        None
    };
    let pinger = f.ping.then(ping::Pinger::start);
    let mut cpu = sensors::Cpu::new();
    let mut game_cpu = procs::GameCpu::new(pid);
    let mut bg = f.background_apps.then(procs::ProcSampler::new);
    let mut hist = hist::FrameHist::default();
    let mut window: VecDeque<(i64, f64)> = VecDeque::new(); // (sample time ms, frame time ms), last 60 s
    let mut last_stamp: Option<i64> = None;
    let interval = cfg.sample_interval();
    let procs_every = (5 / interval.as_secs().max(1)).max(1);
    let mut tick = 0u64;
    let mut next = Instant::now() + interval;
    let mut last_tick = Instant::now();

    while procs::is_alive(pid, &found.exe) {
        let now_i = Instant::now();
        if next > now_i {
            std::thread::sleep(next - now_i);
        }
        next = next_tick(next, Instant::now(), interval);
        let dt = last_tick.elapsed().as_secs_f64();
        last_tick = Instant::now();
        let t = now_ms();
        let fg = sensors::foreground_pid() == pid;

        // Frames.
        let (mut fps, mut ft_max, mut low1, mut low01) = (None, None, None, None);
        if let Some(tr) = &trace {
            let mut stamps = tr.drain();
            stamps.sort_unstable();
            let mut fts = Vec::with_capacity(stamps.len());
            for s in &stamps {
                if let Some(prev) = last_stamp {
                    let ms = tr.ms_between(prev, *s);
                    if ms > 0.0 && ms < 5_000.0 {
                        fts.push(ms);
                    }
                }
                last_stamp = Some(*s);
            }
            fps = Some(stamps.len() as f64 / dt.max(0.001));
            ft_max = fts.iter().copied().reduce(f64::max);
            window.extend(fts.iter().map(|ms| (t, *ms)));
            while window.front().is_some_and(|(wt, _)| t - wt > 60_000) {
                window.pop_front();
            }
            if fg && fps.unwrap_or(0.0) >= 20.0 {
                fts.iter().for_each(|ms| hist.add(*ms));
            }
            if window.len() > 30 {
                let mut v: Vec<f64> = window.iter().map(|(_, ms)| *ms).collect();
                low1 = hist::slice_low_fps(&mut v, 1.0);
                low01 = hist::slice_low_fps(&mut v, 0.1);
            }
        }

        let c = cpu.as_mut().map(|c| c.read()).unwrap_or_default();
        let g = gpu.as_ref().map(|g| g.read()).unwrap_or_default();
        let (ram, ram_gb) = rigpulse_common::memory().map_or((None, None), |m| (Some(m.load_pct), Some(m.used_gb)));
        let p = pinger.as_ref().map(|p| p.read()).unwrap_or_default();

        let s = db::Sample {
            t,
            fps,
            low1,
            low01,
            ft_max,
            cpu: c.utility,
            core_max: c.core_max,
            game_thread: if f.game_threads { game_cpu.busiest_thread_pct() } else { None },
            game_cpu: game_cpu.process_pct(),
            cpu_mhz: c.mhz,
            cpu_w: c.watts,
            cpu_limit: c.limit,
            gpu: g.util,
            gpu_temp: g.temp,
            gpu_mhz: g.mhz,
            gpu_w: g.watts,
            gpu_reasons: g.reasons,
            ram,
            ram_used_gb: ram_gb,
            ping_gw: p.gw,
            ping_net: p.net,
            fg,
            gpu_vram_gb: g.vram_gb,
        };
        let _ = out.write_sample(&s);
        if tick.is_multiple_of(procs_every) {
            if let Some(bg) = bg.as_mut() {
                let _ = out.write_procs(t, &bg.top(pid, 6));
            }
            let _ = db::heartbeat(store, &format!("recording {}", found.name));
        }
        tick += 1;
    }

    drop(trace);
    drop(out);
    let samples = db::samples(store, sid).unwrap_or_default();
    let top = db::top_procs(store, sid, 8).unwrap_or_default();
    let summary = report::summarize(&samples, Some(&hist), &top);
    let json = serde_json::to_string_pretty(&summary).unwrap_or_default();
    let _ = db::end_session(store, sid, now_ms(), &json);
    log(&format!("session {sid} ended: {} samples", samples.len()));

    let closed = closer.and_then(|h| h.join().ok()).unwrap_or_default();
    if cfg.reopen_after_game && !closed.is_empty() {
        std::thread::sleep(Duration::from_secs(3));
        procs::reopen(&closed);
    }
    let _ = procs::take_closed(); // reopened (or not wanted): clear the record
}

#[cfg(test)]
mod tests {
    use super::next_tick;
    use std::time::{Duration, Instant};

    #[test]
    fn falling_behind_skips_missed_samples() {
        let s = Duration::from_secs(1);
        let t0 = Instant::now();
        // On time: the next sample is one interval after the last one was due.
        assert_eq!(next_tick(t0, t0 + Duration::from_millis(5), s), t0 + s);
        // Ten minutes behind (a stall or a sleep): one interval from now, not 600 back-to-back samples.
        let late = t0 + Duration::from_secs(600);
        assert_eq!(next_tick(t0, late, s), late + s);
    }
}
