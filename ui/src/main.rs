//! RigPulse window. Reads what the collector writes to `<data>\sessions`; repaints about once a second at most.
//! Layout: left sidebar (Home, Live, Performance, Sessions, Library, System, Add-ons, Settings) and one page at a time.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod charts;
mod covers;
mod monitor;
mod net;
mod pages;
mod system;
mod theme;
mod update;
mod widgets;

use eframe::egui::{self, RichText};
use rigpulse_common::library::{self, Library};
use rigpulse_common::{config::Config, db, now_ms, report, Caps};
use std::time::{Duration, Instant};
use theme::*;
use widgets::Icon;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Home,
    Live,
    Performance,
    Sessions,
    Library,
    System,
    Settings,
    AddOns,
}

struct Report {
    sid: i64,
    session: db::Session,
    samples: Vec<db::Sample>,
    summary: report::Summary,
    top: Vec<(String, f64, f64)>,
    /// Previous finished session of the same game, for the comparison strip.
    previous: Option<(db::Session, report::Summary)>,
    /// "Full breakdown" rows, worked out once when the report opens (they sort every column of the session).
    breakdown: Vec<(&'static str, Vec<(&'static str, String)>)>,
}

struct App {
    store: Option<db::Store>,
    tab: Tab,
    last_poll: Option<Instant>,
    agent: Option<(i64, String)>,
    sessions: Vec<db::Session>,
    /// Parsed `summary.json` per session id, filled when the list loads (not parsed every frame).
    summaries: std::collections::HashMap<i64, report::Summary>,
    /// Modified time of the sessions folder at the last full load: changes when a session is added or removed.
    sessions_stamp: Option<std::time::SystemTime>,
    /// Session id whose report asks "Delete permanently?".
    confirm_delete: Option<i64>,
    live_sid: Option<i64>,
    live: Vec<db::Sample>,
    live_offset: u64,
    list_at: Option<Instant>,
    live_summary: Option<report::Summary>,
    live_summary_at: Option<Instant>,
    /// The session so far being re-analysed on a background thread: (session id, result).
    live_rx: Option<std::sync::mpsc::Receiver<(i64, report::Summary)>>,
    report: Option<Report>,
    cfg: Config,
    new_game: String,
    new_close: String,
    new_ignore: String,
    lib: Library,
    scan_rx: Option<std::sync::mpsc::Receiver<(Library, usize)>>,
    /// Background cover download after a scan; sends how many covers were saved.
    covers_rx: Option<std::sync::mpsc::Receiver<usize>>,
    /// This PC's hardware (System page, rating limits); read once on a background thread at start.
    system: Option<system::SystemInfo>,
    system_rx: Option<std::sync::mpsc::Receiver<system::SystemInfo>>,
    /// Live sampler mode (`monitor::OFF`, `BASIC` for Home, `FULL` for Performance), set from the open page.
    perf_active: std::sync::Arc<std::sync::atomic::AtomicU8>,
    perf_rx: Option<std::sync::mpsc::Receiver<monitor::Snapshot>>,
    perf: Option<monitor::Snapshot>,
    proc_icons: std::collections::HashMap<String, egui::TextureHandle>,
    show_cores: bool,
    proc_by_mem: bool,
    proc_show_all: bool,
    storage: (u64, usize),
    storage_at: Option<Instant>,
    caps: Option<Caps>,
    perm_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    perm_done: bool,
    show_charts: [bool; 5],
    filter_game: String,
    search: String,
    lib_search: String,
    /// Background apps of the latest finished session (for Home's one-click actions), cached per session.
    home_bg: Option<(i64, Vec<report::BgApp>)>,
    /// Game artwork textures by file path (None = failed to load; don't retry).
    art: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    /// Covers being decoded on a background thread: (file path, pixels or None if unreadable).
    art_rx: Option<std::sync::mpsc::Receiver<(String, Option<egui::ColorImage>)>>,
    /// A collector command (install / uninstall) running on a background thread: (argument, succeeded).
    agent_rx: Option<std::sync::mpsc::Receiver<(String, bool)>>,
    /// A newer RigPulse, downloaded and checked, waiting for "Restart to update".
    update: Option<update::Ready>,
    update_rx: Option<std::sync::mpsc::Receiver<update::CheckResult>>,
    /// When the last update check started, and how it ended (shown in Settings).
    update_at: Option<Instant>,
    update_note: String,
    toast: Option<(String, Instant)>,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        // A downloaded update has been installed (or abandoned) by the time the window starts again.
        let _ = std::fs::remove_dir_all(update::dir());
        theme::apply(&cc.egui_ctx);
        theme::fonts(&cc.egui_ctx);
        let mut app = Self {
            store: db::open_rw().ok(),
            tab: Tab::Home,
            last_poll: None,
            agent: None,
            sessions: vec![],
            summaries: Default::default(),
            sessions_stamp: None,
            confirm_delete: None,
            live_sid: None,
            live: vec![],
            live_offset: 0,
            list_at: None,
            live_summary: None,
            live_summary_at: None,
            live_rx: None,
            report: None,
            cfg: Config::load(),
            new_game: String::new(),
            new_close: String::new(),
            new_ignore: String::new(),
            lib: Library::load(),
            scan_rx: None,
            covers_rx: None,
            system: None,
            system_rx: None,
            perf_active: Default::default(),
            perf_rx: None,
            perf: None,
            proc_icons: Default::default(),
            show_cores: false,
            proc_by_mem: false,
            proc_show_all: false,
            storage: (0, 0),
            storage_at: None,
            caps: Caps::load(),
            perm_rx: None,
            perm_done: false,
            show_charts: [true; 5],
            filter_game: String::new(),
            search: String::new(),
            lib_search: String::new(),
            home_bg: None,
            art: Default::default(),
            art_rx: None,
            agent_rx: None,
            update: None,
            update_rx: None,
            update_at: None,
            update_note: String::new(),
            toast: None,
        };
        // Check for newly installed games every time the window opens (in the background).
        app.start_scan();
        app.detect_system();
        // `--page home|live|performance|sessions|report|library|system|addons|settings` opens straight on a page.
        let args: Vec<String> = std::env::args().collect();
        if let Some(p) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)) {
            app.tab = match p.as_str() {
                "live" => Tab::Live,
                "sessions" | "report" => Tab::Sessions,
                "library" => Tab::Library,
                "settings" => Tab::Settings,
                "addons" => Tab::AddOns,
                "system" => Tab::System,
                "performance" => Tab::Performance,
                _ => Tab::Home,
            };
            if p == "report" {
                app.poll();
                if let Some(s) = app.sessions.iter().find(|s| s.end_ms.is_some()).cloned() {
                    app.open_report(&s);
                }
            }
        }
        app
    }

    fn agent_running(&self) -> bool {
        // The collector writes a heartbeat every 10 s while idle and every 5 s while recording.
        self.agent.as_ref().is_some_and(|(hb, _)| now_ms() - hb < 30_000)
    }

    fn poll(&mut self) {
        if self.last_poll.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return;
        }
        self.last_poll = Some(Instant::now());
        let Some(c) = &self.store else { return };
        self.agent = db::agent_status(c);
        // Reload every session only when one was added or removed (folder time changes), after a delete or
        // clean-up (list_at reset), or once a minute. Otherwise just refresh the newest session.
        let stamp = db::sessions_stamp(c);
        let full = self.sessions.is_empty() || stamp != self.sessions_stamp || self.list_at.is_none_or(|t| t.elapsed() > Duration::from_secs(60));
        if full {
            self.sessions = db::sessions(c, 500).unwrap_or_default();
            self.summaries = self.sessions.iter().filter_map(|s| Some((s.id, Self::parse_summary(s)?))).collect();
            self.sessions_stamp = stamp;
            self.list_at = Some(Instant::now());
            self.caps = Caps::load();
        } else if let Some(newest) = self
            // Only while something is recording or the newest session is still open: otherwise nothing new can
            // appear without the folder time changing (which triggers the full reload above).
            .newest_may_change()
            .then(|| db::sessions(c, 1).ok().and_then(|v| v.into_iter().next()))
            .flatten()
        {
            match Self::parse_summary(&newest) {
                Some(sm) => self.summaries.insert(newest.id, sm),
                None => self.summaries.remove(&newest.id),
            };
            match self.sessions.first() {
                Some(f) if f.id == newest.id => self.sessions[0] = newest,
                _ => self.sessions.insert(0, newest),
            }
        }
        let active = self.sessions.first().filter(|s| s.end_ms.is_none()).map(|s| s.id);
        if active != self.live_sid {
            self.live_sid = active;
            self.live.clear();
            self.live_offset = 0;
            self.live_summary = None;
            self.live_summary_at = None;
        }
        if let Some(sid) = active {
            // The whole session from the game's start, for as long as the game runs (one row per second is
            // about 3 MB in memory after 4 hours). Only new rows are read each time.
            let mut grew = false;
            if let Ok((mut new, off)) = db::read_samples(c, sid, self.live_offset) {
                grew = !new.is_empty();
                self.live.append(&mut new);
                self.live_offset = off;
            }
            // Re-analyse the session so far when rows arrived, at most every 5 seconds, on a background thread
            // (a long session takes a noticeable moment).
            if let Some(Ok((id, sm))) = self.live_rx.as_ref().map(|rx| rx.try_recv()) {
                self.live_rx = None;
                if id == sid {
                    self.live_summary = Some(sm);
                }
            }
            if grew && self.live_rx.is_none() && self.live_summary_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
                self.live_summary_at = Some(Instant::now());
                let samples = self.live.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send((sid, report::summarize(&samples, None, &[])));
                });
                self.live_rx = Some(rx);
            }
        } else {
            self.live_summary = None;
        }
    }

    /// True while the collector is recording or the newest session hasn't been closed yet.
    fn newest_may_change(&self) -> bool {
        self.agent.as_ref().is_some_and(|(_, st)| st.starts_with("recording")) || self.sessions.first().is_some_and(|s| s.end_ms.is_none())
    }

    fn parse_summary(s: &db::Session) -> Option<report::Summary> {
        s.summary.as_deref().and_then(|j| serde_json::from_str(j).ok())
    }

    fn open_report(&mut self, s: &db::Session) {
        let Some(r) = self.load_report(s) else { return };
        self.report = Some(r);
        self.confirm_delete = None;
        self.tab = Tab::Sessions;
    }

    /// A session's full report: samples, summary, background apps and the previous session of the same game.
    fn load_report(&self, s: &db::Session) -> Option<Report> {
        let c = self.store.as_ref()?;
        let samples = db::samples(c, s.id).unwrap_or_default();
        let top = db::top_procs(c, s.id, 8).unwrap_or_default();
        let summary = self.summaries.get(&s.id).cloned().unwrap_or_else(|| report::summarize(&samples, None, &top));
        let previous = self
            .sessions
            .iter()
            .filter(|o| o.game == s.game && o.start_ms < s.start_ms && o.end_ms.is_some())
            .max_by_key(|o| o.start_ms)
            .and_then(|o| self.summaries.get(&o.id).map(|sm| (o.clone(), sm.clone())));
        let breakdown = pages::breakdown_rows(&samples, &summary);
        Some(Report { sid: s.id, session: s.clone(), samples, summary, top, previous, breakdown })
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn agent_exe() -> Option<std::path::PathBuf> {
        std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("rigpulse-agent.exe"))).filter(|p| p.exists())
    }

    /// Runs `rigpulse-agent <arg>` on a background thread (installing stops the collector and copies files, which
    /// would freeze the window for about a second); `poll_agent_cmd` shows the result.
    fn run_agent(&mut self, arg: &str) {
        if self.agent_rx.is_some() {
            return self.toast("The collector command is still running");
        }
        let Some(p) = Self::agent_exe() else {
            return self.toast("rigpulse-agent.exe not found next to rigpulse.exe");
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let arg = arg.to_string();
        std::thread::spawn(move || {
            let ok = std::process::Command::new(p).arg(&arg).status().is_ok_and(|s| s.success());
            let _ = tx.send((arg, ok));
        });
        self.agent_rx = Some(rx);
    }

    /// Starts an update check at most once a day (and at start), when allowed; picks up its result.
    fn poll_update(&mut self) {
        if let Some(rx) = &self.update_rx {
            if let Ok(r) = rx.try_recv() {
                self.update_rx = None;
                match r {
                    Ok(Some(u)) => {
                        self.update_note = format!("RigPulse {} is ready to install.", u.version);
                        self.update = Some(u);
                    }
                    Ok(None) => self.update_note = "RigPulse is up to date.".into(),
                    Err(e) => self.update_note = format!("Update check failed: {e}"),
                }
            }
            return;
        }
        let due = self.update_at.is_none_or(|t| t.elapsed() > Duration::from_secs(24 * 3600));
        if self.cfg.check_updates && self.update.is_none() && due && update::applies() {
            self.update_at = Some(Instant::now());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(update::check());
            });
            self.update_rx = Some(rx);
        }
    }

    fn poll_agent_cmd(&mut self) {
        let Some(Ok((arg, ok))) = self.agent_rx.as_ref().map(|rx| rx.try_recv()) else { return };
        self.agent_rx = None;
        self.toast(match (ok, arg.as_str()) {
            (true, "--install") => "Collector installed and started",
            (true, _) => "Collector removed",
            (false, _) => "Collector command failed - see agent.log",
        });
        self.last_poll = None;
    }

    fn start_scan(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut lib = self.lib.clone();
        std::thread::spawn(move || {
            let new = lib.merge(library::scan());
            lib.save();
            let _ = tx.send((lib, new));
        });
        self.scan_rx = Some(rx);
    }

    fn poll_scan(&mut self) {
        if let Some(rx) = &self.scan_rx {
            if let Ok((lib, new)) = rx.try_recv() {
                self.lib = lib;
                self.scan_rx = None;
                if new > 0 {
                    self.toast(format!("{new} new game(s) added to your library"));
                }
                if self.cfg.download_covers && self.lib.games.iter().any(|g| g.art_kind != "cover") {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let games = self.lib.games.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(covers::fetch_missing(&games));
                    });
                    self.covers_rx = Some(rx);
                }
            }
        }
        if let Some(rx) = &self.covers_rx {
            if let Ok(saved) = rx.try_recv() {
                self.covers_rx = None;
                if saved > 0 {
                    library::apply_cached_covers(&mut self.lib.games, &library::art_dir());
                    self.lib.save();
                }
            }
        }
    }

    fn request_fps_permission(&mut self) {
        let Some(exe) = Self::agent_exe() else {
            return self.toast("rigpulse-agent.exe not found next to rigpulse.exe");
        };
        let account = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default())
            .replace('"', "");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(run_elevated(&exe, &format!("--allow-fps \"{account}\"")));
        });
        self.perm_rx = Some(rx);
    }

    fn poll_perm(&mut self) {
        if let Some(rx) = &self.perm_rx {
            if let Ok(r) = rx.try_recv() {
                self.perm_rx = None;
                match r {
                    Ok(()) => self.perm_done = true,
                    Err(e) => self.toast(e),
                }
            }
        }
    }

    /// Decodes artwork on a background thread, shrunk to card size (keeps GPU memory small), and uploads each one as
    /// it arrives. Returns true while some are still being decoded.
    fn load_art(&mut self, ctx: &egui::Context, paths: &[String]) -> bool {
        if self.art_rx.is_none() {
            let missing: Vec<String> = paths.iter().filter(|p| !p.is_empty() && !self.art.contains_key(*p)).cloned().collect();
            if !missing.is_empty() {
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    for p in missing {
                        let img = image::open(&p).ok().map(|img| {
                            let img = img.thumbnail(420, 630).to_rgba8();
                            egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
                        });
                        if tx.send((p, img)).is_err() {
                            return;
                        }
                    }
                });
                self.art_rx = Some(rx);
            }
        }
        let Some(rx) = &self.art_rx else { return false };
        loop {
            match rx.try_recv() {
                Ok((p, img)) => {
                    let tex = img.map(|i| ctx.load_texture(p.clone(), i, egui::TextureOptions::LINEAR));
                    self.art.insert(p, tex);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.art_rx = None;
                    return false;
                }
            }
        }
    }

    fn fps_missing(&self) -> bool {
        self.caps.as_ref().is_some_and(|c| !c.fps_ok)
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(RichText::new("Rig").size(22.0).family(semibold_family()).color(TEXT));
            ui.label(RichText::new("Pulse").size(22.0).family(semibold_family()).color(GOLD));
        });
        ui.add_space(18.0);
        let live_label = if self.live_sid.is_some() { "Live  •" } else { "Live" };
        for (t, icon, label) in [
            (Tab::Home, Icon::Home, "Home"),
            (Tab::Live, Icon::Live, live_label),
            (Tab::Performance, Icon::Performance, "Performance"),
            (Tab::Sessions, Icon::Sessions, "Sessions"),
            (Tab::Library, Icon::Library, "Library"),
            (Tab::System, Icon::System, "System"),
            (Tab::AddOns, Icon::AddOns, "Add-ons"),
        ] {
            if widgets::nav_item(ui, icon, label, self.tab == t) {
                self.tab = t;
                if t != Tab::Sessions {
                    self.report = None;
                }
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(8.0);
            let (txt, c) = match (&self.agent, self.agent_running()) {
                (Some((_, st)), true) if st.starts_with("recording") => ("• Recording".to_string(), CELADON),
                (_, true) => ("• Collector on".to_string(), GREEN),
                _ => ("• Collector off".to_string(), RED),
            };
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(txt).color(c).size(13.0));
            });
            if widgets::nav_item(ui, Icon::Settings, "Settings", self.tab == Tab::Settings) {
                self.tab = Tab::Settings;
                self.report = None;
            }
            if let Some(u) = self.update.clone() {
                ui.add_space(10.0);
                if !u.signed {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new("Not signed yet").color(MUTED).size(12.0));
                    });
                }
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if widgets::gold_button(ui, &format!("Update to {}", u.version)).on_hover_text("Restarts RigPulse to install the update").clicked() {
                        match update::run(&u) {
                            Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                            Err(e) => self.toast(format!("Couldn't start the update: {e}")),
                        }
                    }
                });
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        self.poll_scan();
        self.poll_perm();
        self.poll_agent_cmd();
        self.poll_update();
        self.poll_system();
        self.poll_perf(&ui.ctx().clone());
        let ctx = ui.ctx().clone();
        // Live data changes once a second; otherwise repaint rarely (input still repaints instantly).
        let busy = self.live_sid.is_some() || self.tab == Tab::Home || self.scan_rx.is_some() || self.covers_rx.is_some() || self.agent_rx.is_some() || self.update_rx.is_some() || self.system_rx.is_some() || self.tab == Tab::Performance || self.perm_rx.is_some();
        ctx.request_repaint_after(if busy { Duration::from_secs(1) } else { Duration::from_secs(3) });

        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(190.0)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(egui::Margin::symmetric(10, 14)))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(PANEL).inner_margin(egui::Margin::symmetric(24, 18)))
            .show(ui, |ui| {
                if let Some((msg, t)) = &self.toast {
                    if t.elapsed() < Duration::from_secs(5) {
                        let m = msg.clone();
                        egui::Frame::new().fill(CARD_HI).stroke(egui::Stroke::new(1.0, BORDER)).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                            ui.label(RichText::new(m).color(CELADON));
                        });
                    }
                }
                // Up/Down arrows scroll the page, unless a text box or other control has the keyboard.
                let arrows = if ui.ctx().memory(|m| m.focused().is_none()) {
                    ui.input(|i| {
                        let n = |k| i.num_presses(k) as f32;
                        (n(egui::Key::ArrowUp) - n(egui::Key::ArrowDown)) * 60.0
                    })
                } else {
                    0.0
                };
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if arrows != 0.0 {
                        ui.scroll_with_delta(egui::vec2(0.0, arrows));
                    }
                    match self.tab {
                        Tab::Home => self.home(ui),
                        Tab::Live => self.live_page(ui),
                        Tab::Sessions => self.sessions_page(ui),
                        Tab::Library => self.library_page(ui),
                        Tab::Settings => self.settings_page(ui),
                        Tab::System => self.system_page(ui),
                        Tab::Performance => self.performance_page(ui),
                        Tab::AddOns => self.addons_page(ui),
                    }
                });
            });
    }
}

/// Runs `exe args` through the Windows admin prompt and waits for it. Ok if it exits with 0.
fn run_elevated(exe: &std::path::Path, args: &str) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let (verb, file, params) = (HSTRING::from("runas"), HSTRING::from(exe.as_os_str()), HSTRING::from(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: windows::core::PCWSTR(verb.as_ptr()),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: windows::core::PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|_| "Permission was declined".to_string())?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = windows::Win32::Foundation::CloseHandle(info.hProcess);
        if code == 0 { Ok(()) } else { Err("Couldn't change the permission; see agent.log".into()) }
    }
}

pub fn fmt_date(ms: i64) -> String {
    let (d, m, y, h, mi) = local_parts(ms);
    format!("{d:02}/{m:02}/{y} {h:02}:{mi:02}")
}

pub fn fmt_time(ms: i64) -> String {
    let (_, _, _, h, mi) = local_parts(ms);
    let s = ((ms / 1000) % 60) as u16;
    format!("{h:02}:{mi:02}:{s:02}")
}

pub fn fmt_month(ms: i64) -> String {
    const M: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let (_, m, y, _, _) = local_parts(ms);
    format!("{} {y}", M[(m as usize).clamp(1, 12) - 1])
}

fn local_parts(ms: i64) -> (u16, u16, u16, u16, u16) {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ft100 = (ms as u64 + 11_644_473_600_000) * 10_000;
    let ft = FILETIME { dwLowDateTime: ft100 as u32, dwHighDateTime: (ft100 >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            return (0, 1, 1970, 0, 0);
        }
    }
    (local.wDay, local.wMonth, local.wYear, local.wHour, local.wMinute)
}

/// The RigPulse icon for the title bar and taskbar (`assets/rigpulse.png`, the same picture as `rigpulse.ico`).
fn window_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/rigpulse.png")).map(|i| i.to_rgba8()).unwrap_or_default();
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RigPulse")
            .with_icon(window_icon())
            // Fits 1366x768 laptops at 125% scaling; content scrolls and tiles wrap below that.
            .with_inner_size([1180.0, 740.0])
            .with_min_inner_size([760.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native("RigPulse", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
