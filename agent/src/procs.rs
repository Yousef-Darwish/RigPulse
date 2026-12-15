//! Process and thread tracking, plus the game-time close/reopen actions.

pub use rigpulse_common::procs::{image_path, list, ProcInfo};
use rigpulse_common::procs::{filetime, ProcTable};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;

fn process_cpu_100ns(pid: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut c, mut e, mut k, mut u) = Default::default();
        let ok = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| filetime(k) + filetime(u))
    }
}

/// True while the process runs. If it can't be opened (some anti-cheats block even this), falls back to the
/// process list, matching the exe name too so a reused pid doesn't count.
pub fn is_alive(pid: u32, exe: &str) -> bool {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut code = 0u32;
            let ok = GetExitCodeProcess(h, &mut code).is_ok();
            let _ = CloseHandle(h);
            return ok && code == 259; // STILL_ACTIVE
        }
    }
    list().iter().any(|p| p.pid == pid && p.exe.eq_ignore_ascii_case(exe))
}

fn terminate(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 0);
            let _ = CloseHandle(h);
        }
    }
}

/// How often the game's thread list is refreshed. Listing threads means a snapshot of every thread on the PC
/// (about 50 ms in a debug build), so in between the open thread handles are read directly.
const THREAD_LIST_EVERY: Duration = Duration::from_secs(10);

/// Tracks the game's process CPU and its busiest thread.
pub struct GameCpu {
    pid: u32,
    ncpu: f64,
    last: Option<(Instant, u64)>,
    threads: HashMap<u32, u64>,
    threads_at: Option<Instant>,
    /// The game's threads, kept open between samples.
    open: HashMap<u32, HANDLE>,
    listed_at: Option<Instant>,
}

impl Drop for GameCpu {
    fn drop(&mut self) {
        for h in self.open.values() {
            unsafe {
                let _ = CloseHandle(*h);
            }
        }
    }
}

impl GameCpu {
    pub fn new(pid: u32) -> Self {
        Self {
            pid,
            ncpu: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64,
            last: None,
            threads: HashMap::new(),
            threads_at: None,
            open: HashMap::new(),
            listed_at: None,
        }
    }

    /// Opens handles to the game's new threads and closes those of threads that have ended.
    fn list_threads(&mut self) {
        let mut ids = std::collections::HashSet::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return };
            let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
            if Thread32First(snap, &mut e).is_ok() {
                loop {
                    if e.th32OwnerProcessID == self.pid {
                        ids.insert(e.th32ThreadID);
                    }
                    if Thread32Next(snap, &mut e).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            self.open.retain(|tid, h| {
                let keep = ids.contains(tid);
                if !keep {
                    let _ = CloseHandle(*h);
                }
                keep
            });
            for tid in ids {
                if let std::collections::hash_map::Entry::Vacant(slot) = self.open.entry(tid) {
                    if let Ok(h) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, tid) {
                        slot.insert(h);
                    }
                }
            }
        }
    }

    /// Whole process CPU, % of all cores.
    pub fn process_pct(&mut self) -> Option<f64> {
        let now = Instant::now();
        let cur = process_cpu_100ns(self.pid)?;
        let r = self.last.map(|(t, prev)| {
            let dt = now.duration_since(t).as_secs_f64() * 1e7;
            (cur.saturating_sub(prev)) as f64 / dt / self.ncpu * 100.0
        });
        self.last = Some((now, cur));
        r
    }

    /// Busiest thread, % of one core. None if threads can't be opened (e.g. protected by anti-cheat).
    pub fn busiest_thread_pct(&mut self) -> Option<f64> {
        let now = Instant::now();
        if self.listed_at.is_none_or(|t| now.duration_since(t) >= THREAD_LIST_EVERY) {
            self.list_threads();
            self.listed_at = Some(now);
        }
        let mut cur = HashMap::new();
        for (tid, h) in &self.open {
            let (mut c, mut x, mut k, mut u) = Default::default();
            if unsafe { GetThreadTimes(*h, &mut c, &mut x, &mut k, &mut u) }.is_ok() {
                cur.insert(*tid, filetime(k) + filetime(u));
            }
        }
        let result = self.threads_at.and_then(|t| {
            let dt = now.duration_since(t).as_secs_f64() * 1e7;
            cur.iter()
                .filter_map(|(tid, v)| self.threads.get(tid).map(|p| v.saturating_sub(*p) as f64 / dt * 100.0))
                .reduce(f64::max)
        });
        if cur.is_empty() {
            return None;
        }
        self.threads = cur;
        self.threads_at = Some(now);
        result.map(|v| v.min(100.0))
    }
}

/// CPU of every process over the interval, grouped by exe name, for the background-apps list. The shared table keeps
/// process handles open between samples instead of opening every process each time.
#[derive(Default)]
pub struct ProcSampler {
    table: ProcTable,
}

impl ProcSampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Top `n` processes by CPU % of all cores, excluding `skip_pid` (the game).
    pub fn top(&mut self, skip_pid: u32, n: usize) -> Vec<(String, f64)> {
        let mut by_name: HashMap<String, f64> = HashMap::new();
        for p in self.table.sample(false).into_iter().filter(|p| p.pid != skip_pid) {
            *by_name.entry(p.exe.trim_end_matches(".exe").to_string()).or_default() += p.cpu;
        }
        let mut v: Vec<(String, f64)> = by_name.into_iter().filter(|(_, c)| *c >= 0.1).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.truncate(n);
        v
    }
}

/// An app closed for a game, with what's needed to reopen it.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Closed {
    pub exe: String,
    pub path: String,
}

/// A visible top-level window: (owning pid, handle, width, height).
type Win = (u32, HWND, i32, i32);

fn visible_windows() -> Vec<Win> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let out = &mut *(lp.0 as *mut Vec<Win>);
        if IsWindowVisible(h).as_bool() {
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_ok() {
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                out.push((pid, h, r.right - r.left, r.bottom - r.top));
            }
        }
        BOOL(1)
    }
    let mut out: Vec<Win> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// PIDs that own a visible top-level window of at least 640x480 (games have one; helpers usually don't).
pub fn windowed_pids() -> std::collections::HashSet<u32> {
    visible_windows().into_iter().filter(|w| w.2 >= 640 && w.3 >= 480).map(|w| w.0).collect()
}

/// Closes the listed apps without losing anyone's work. Each app (all processes of one exe) is handled as a whole:
/// - no visible window (OneDrive, sync services): its processes are ended straight away;
/// - a visible window: it gets WM_CLOSE and up to 5 s. If its windows are gone by then (closed, or hidden to the
///   tray like Discord), leftover processes are ended. If a window still shows (a "save changes?" prompt, a
///   browser's "leave site?"), the app is left running.
///
/// Returns the apps to reopen later (one per exe) and the names of apps left running.
pub fn close_apps(names: &[String]) -> (Vec<Closed>, Vec<String>) {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    let mut apps: Vec<(String, Vec<ProcInfo>)> = Vec::new();
    for p in list().into_iter().filter(|p| names.iter().any(|n| n.eq_ignore_ascii_case(&p.exe))) {
        match apps.iter_mut().find(|(exe, _)| exe.eq_ignore_ascii_case(&p.exe)) {
            Some((_, procs)) => procs.push(p),
            None => apps.push((p.exe.clone(), vec![p])),
        }
    }
    let path_of = |procs: &[ProcInfo]| procs.iter().find_map(|p| image_path(p.pid));
    let has_window = |procs: &[ProcInfo], wins: &[Win]| wins.iter().any(|w| procs.iter().any(|p| p.pid == w.0));

    let mut closed = Vec::new();
    let mut asked = Vec::new();
    let wins = visible_windows();
    for (exe, procs) in apps {
        let path = path_of(&procs);
        if has_window(&procs, &wins) {
            for w in wins.iter().filter(|w| procs.iter().any(|p| p.pid == w.0)) {
                unsafe {
                    let _ = PostMessageW(Some(w.1), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            asked.push((exe, procs, path));
        } else {
            procs.iter().for_each(|p| terminate(p.pid));
            if let Some(path) = path {
                closed.push(Closed { exe, path });
            }
        }
    }

    // Give the asked apps time to close on their own.
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while Instant::now() < deadline && asked.iter().any(|(_, procs, _)| procs.iter().any(|p| is_alive(p.pid, &p.exe))) {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let mut left = Vec::new();
    let wins = visible_windows();
    for (exe, procs, path) in asked {
        if has_window(&procs, &wins) {
            left.push(exe);
            continue;
        }
        procs.iter().filter(|p| is_alive(p.pid, &p.exe)).for_each(|p| terminate(p.pid));
        if let Some(path) = path {
            closed.push(Closed { exe, path });
        }
    }
    (closed, left)
}

fn closed_file() -> std::path::PathBuf {
    rigpulse_common::data_dir().join("closed.json")
}

/// Remembers closed apps on disk, so they're reopened even if the collector stops before the game ends.
pub fn save_closed(apps: &[Closed]) {
    if !apps.is_empty() {
        let _ = std::fs::write(closed_file(), serde_json::to_string_pretty(apps).unwrap_or_default());
    }
}

/// Apps a previous run closed but never reopened (collector stopped mid-game). Clears the record.
pub fn take_closed() -> Vec<Closed> {
    let path = closed_file();
    let apps = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()).unwrap_or_default();
    let _ = std::fs::remove_file(path);
    apps
}

/// Reopens closed apps that aren't running again yet. The collector runs with normal user rights, so they
/// start as the user.
pub fn reopen(apps: &[Closed]) {
    use std::os::windows::process::CommandExt;
    const DETACHED: u32 = 0x0000_0008;
    let running: std::collections::HashSet<String> = list().into_iter().map(|p| p.exe.to_ascii_lowercase()).collect();
    for app in apps.iter().filter(|a| !running.contains(&a.exe.to_ascii_lowercase())) {
        // Services started by their parent app (e.g. OneDrive.Sync.Service) come back with it.
        if app.exe.to_ascii_lowercase().contains("service") {
            continue;
        }
        let mut cmd = std::process::Command::new(&app.path);
        if app.exe.eq_ignore_ascii_case("OneDrive.exe") {
            cmd.arg("/background");
        }
        let _ = cmd.creation_flags(DETACHED).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unopenable_process_counts_as_alive_while_listed() {
        // OpenProcess(0) always fails; the snapshot lists pid 0 as "[System Process]".
        assert!(is_alive(0, "[System Process]"));
        assert!(!is_alive(0, "game.exe"), "a different exe name must not match");
    }

    #[test]
    fn running_and_finished_processes() {
        let me = std::env::current_exe().unwrap();
        let exe = me.file_name().unwrap().to_string_lossy().to_string();
        assert!(is_alive(std::process::id(), &exe));
        let mut child = std::process::Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(!is_alive(pid, "cmd.exe"));
    }
}

#[cfg(test)]
mod thread_tests {
    use super::*;

    #[test]
    fn busiest_thread_is_measured_from_open_handles() {
        // A thread that keeps one core busy for a moment shows up as this process's busiest thread.
        let mut g = GameCpu::new(std::process::id());
        assert_eq!(g.busiest_thread_pct(), None, "the first reading has nothing to compare with");
        let busy = std::thread::spawn(|| {
            let t = Instant::now();
            let mut x = 0u64;
            while t.elapsed() < Duration::from_millis(400) {
                x = x.wrapping_add(1);
            }
            x
        });
        // The new thread appears at the next thread listing; force one.
        std::thread::sleep(Duration::from_millis(50));
        g.listed_at = None;
        let _ = g.busiest_thread_pct();
        std::thread::sleep(Duration::from_millis(300));
        let pct = g.busiest_thread_pct().unwrap_or(0.0);
        let _ = busy.join();
        assert!(pct > 40.0, "busy thread measured at {pct:.0}%");
        assert!(!g.open.is_empty());
    }
}
