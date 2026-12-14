//! Process and thread tracking, plus the game-time close/reopen actions.

use std::collections::HashMap;
use std::time::Instant;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;

pub struct ProcInfo {
    pub pid: u32,
    pub exe: String,
}

pub fn list() -> Vec<ProcInfo> {
    let mut out = Vec::with_capacity(400);
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                out.push(ProcInfo { pid: e.th32ProcessID, exe: String::from_utf16_lossy(&e.szExeFile[..len]) });
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

fn process_cpu_100ns(pid: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut c, mut e, mut k, mut u) = Default::default();
        let ok = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| ft(k) + ft(u))
    }
}

pub fn is_alive(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code).is_ok();
        let _ = CloseHandle(h);
        ok && code == 259 // STILL_ACTIVE
    }
}

/// Tracks the game's process CPU and its busiest thread.
pub struct GameCpu {
    pid: u32,
    ncpu: f64,
    last: Option<(Instant, u64)>,
    threads: HashMap<u32, u64>,
    threads_at: Option<Instant>,
}

impl GameCpu {
    pub fn new(pid: u32) -> Self {
        Self { pid, ncpu: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64, last: None, threads: HashMap::new(), threads_at: None }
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
        let mut cur = HashMap::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).ok()?;
            let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
            if Thread32First(snap, &mut e).is_ok() {
                loop {
                    if e.th32OwnerProcessID == self.pid {
                        if let Ok(h) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID) {
                            let (mut c, mut x, mut k, mut u) = Default::default();
                            if GetThreadTimes(h, &mut c, &mut x, &mut k, &mut u).is_ok() {
                                cur.insert(e.th32ThreadID, ft(k) + ft(u));
                            }
                            let _ = CloseHandle(h);
                        }
                    }
                    if Thread32Next(snap, &mut e).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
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

/// Per-process CPU over an interval, grouped by exe name. Used for the background-apps list.
pub struct ProcSampler {
    ncpu: f64,
    last: HashMap<u32, (String, u64)>,
    at: Option<Instant>,
}

impl ProcSampler {
    pub fn new() -> Self {
        Self { ncpu: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64, last: HashMap::new(), at: None }
    }

    /// Top `n` processes by CPU % of all cores, excluding `skip_pid` and idle.
    pub fn top(&mut self, skip_pid: u32, n: usize) -> Vec<(String, f64)> {
        let now = Instant::now();
        let mut cur = HashMap::new();
        for p in list() {
            if p.pid == 0 || p.pid == skip_pid {
                continue;
            }
            if let Some(t) = process_cpu_100ns(p.pid) {
                cur.insert(p.pid, (p.exe, t));
            }
        }
        let mut by_name: HashMap<String, f64> = HashMap::new();
        if let Some(at) = self.at {
            let dt = now.duration_since(at).as_secs_f64() * 1e7;
            for (pid, (name, t)) in &cur {
                if let Some((_, prev)) = self.last.get(pid) {
                    let pct = t.saturating_sub(*prev) as f64 / dt / self.ncpu * 100.0;
                    *by_name.entry(name.trim_end_matches(".exe").to_string()).or_default() += pct;
                }
            }
        }
        self.last = cur;
        self.at = Some(now);
        let mut v: Vec<(String, f64)> = by_name.into_iter().filter(|(_, c)| *c >= 0.1).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.truncate(n);
        v
    }
}

/// An app closed for a game, with what's needed to reopen it.
pub struct Closed {
    pub exe: String,
    pub path: String,
}

/// PIDs that own a visible top-level window of at least 640x480 (games have one; helpers usually don't).
pub fn windowed_pids() -> std::collections::HashSet<u32> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let set = &mut *(lp.0 as *mut std::collections::HashSet<u32>);
        if IsWindowVisible(h).as_bool() {
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_ok() && r.right - r.left >= 640 && r.bottom - r.top >= 480 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                set.insert(pid);
            }
        }
        BOOL(1)
    }
    let mut set = std::collections::HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut set as *mut _ as isize));
    }
    set
}

pub fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Closes every running process whose exe is in the list. Returns one entry per distinct app to reopen.
pub fn close_apps(names: &[String]) -> Vec<Closed> {
    let mut closed: Vec<Closed> = Vec::new();
    for p in list() {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&p.exe)) {
            continue;
        }
        let path = image_path(p.pid);
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p.pid) {
                let _ = TerminateProcess(h, 0);
                let _ = CloseHandle(h);
            }
        }
        if let Some(path) = path {
            if !closed.iter().any(|c| c.exe.eq_ignore_ascii_case(&p.exe)) {
                closed.push(Closed { exe: p.exe, path });
            }
        }
    }
    closed
}

/// Reopens closed apps. The collector runs with normal user rights, so they start as the user.
pub fn reopen(apps: &[Closed]) {
    use std::os::windows::process::CommandExt;
    const DETACHED: u32 = 0x0000_0008;
    for app in apps {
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
