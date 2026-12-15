//! Running processes, shared by the collector (background apps, game detection) and the window (Performance page):
//! the process list, exe paths, and each process's CPU and memory between two samples.

use std::collections::{HashMap, HashSet};
use std::time::Instant;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::*;

pub struct ProcInfo {
    pub pid: u32,
    pub exe: String,
}

/// Every running process (pid and exe name), from one Toolhelp snapshot.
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

/// A FILETIME span in 100 ns units.
pub fn filetime(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

fn path_of(h: HANDLE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

/// Full exe path of a process, if Windows lets this user see it.
pub fn image_path(pid: u32) -> Option<String> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let path = path_of(h);
    unsafe {
        let _ = CloseHandle(h);
    }
    path
}

fn still_running(h: HANDLE) -> bool {
    let mut code = 0u32;
    unsafe { GetExitCodeProcess(h, &mut code) }.is_ok() && code == 259 // STILL_ACTIVE
}

/// One process in a [`ProcTable`] sample.
pub struct ProcSample {
    pub pid: u32,
    pub exe: String,
    /// Empty when Windows doesn't let this user open the process.
    pub path: String,
    /// CPU since the previous sample, % of the whole CPU (all cores), like Task Manager. 0 on the first sample.
    pub cpu: f64,
    /// Working set in GB (only when asked for).
    pub mem_gb: f64,
}

struct Open {
    h: HANDLE,
    cpu_100ns: Option<u64>,
    path: String,
}

/// Keeps a handle open to every process between samples: opening each of ~450 processes every time is most of the
/// cost. Handles are closed when a process ends or the table is dropped.
#[derive(Default)]
pub struct ProcTable {
    open: HashMap<u32, Open>,
    last: Option<Instant>,
}

// The handles are only used by whichever thread owns the table.
unsafe impl Send for ProcTable {}

impl ProcTable {
    /// Every process except the idle process (pid 0).
    pub fn sample(&mut self, with_memory: bool) -> Vec<ProcSample> {
        let now = Instant::now();
        let elapsed = self.last.map_or(0.0, |t| now.duration_since(t).as_secs_f64());
        self.last = Some(now);
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for p in list().into_iter().filter(|p| p.pid != 0) {
            seen.insert(p.pid);
            // A process ID can be reused. If the process behind a kept handle has ended, the ID now belongs to a new
            // process: close the old handle and open the new one, or the new process would never be measured.
            if self.open.get(&p.pid).is_some_and(|o| !still_running(o.h)) {
                if let Some(o) = self.open.remove(&p.pid) {
                    unsafe {
                        let _ = CloseHandle(o.h);
                    }
                }
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = self.open.entry(p.pid) {
                if let Ok(h) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) } {
                    slot.insert(Open { h, cpu_100ns: None, path: path_of(h).unwrap_or_default() });
                }
            }
            let mut s = ProcSample { pid: p.pid, exe: p.exe, path: String::new(), cpu: 0.0, mem_gb: 0.0 };
            if let Some(o) = self.open.get_mut(&p.pid) {
                let (mut c, mut x, mut k, mut u) = Default::default();
                if unsafe { GetProcessTimes(o.h, &mut c, &mut x, &mut k, &mut u) }.is_ok() {
                    let t = filetime(k) + filetime(u);
                    if let Some(prev) = o.cpu_100ns.filter(|prev| elapsed > 0.0 && t >= *prev) {
                        s.cpu = (t - prev) as f64 / 1e7 / elapsed / cpus * 100.0;
                    }
                    o.cpu_100ns = Some(t);
                }
                if with_memory {
                    let mut pm = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
                    if unsafe { GetProcessMemoryInfo(o.h, &mut pm, pm.cb) }.is_ok() {
                        s.mem_gb = pm.WorkingSetSize as f64 / (1u64 << 30) as f64;
                    }
                }
                s.path = o.path.clone();
            }
            out.push(s);
        }
        // Forget processes that have ended.
        self.open.retain(|pid, o| {
            let keep = seen.contains(pid);
            if !keep {
                unsafe {
                    let _ = CloseHandle(o.h);
                }
            }
            keep
        });
        out
    }
}

impl Drop for ProcTable {
    fn drop(&mut self) {
        for o in self.open.values() {
            unsafe {
                let _ = CloseHandle(o.h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_listed_and_measured() {
        let me = std::process::id();
        assert!(list().iter().any(|p| p.pid == me));
        assert!(image_path(me).is_some_and(|p| p.to_lowercase().ends_with(".exe")));
        let mut t = ProcTable::default();
        let first = t.sample(true);
        let mine = first.iter().find(|p| p.pid == me).expect("own process in the sample");
        assert_eq!(mine.cpu, 0.0, "no CPU figure before a second sample");
        assert!(mine.mem_gb > 0.0);
        // Burn a little CPU, then the second sample has a figure.
        let t0 = Instant::now();
        while t0.elapsed().as_millis() < 50 {
            std::hint::black_box((0..1000).sum::<u64>());
        }
        let second = t.sample(false);
        assert!(second.iter().find(|p| p.pid == me).is_some_and(|p| p.cpu > 0.0));
    }
}
