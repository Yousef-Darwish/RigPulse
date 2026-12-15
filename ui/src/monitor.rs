//! Live system view for the Performance page: CPU (total, every core, clock, temperature), GPU (load, temperature,
//! VRAM), RAM (in use, cached), and every running program grouped into Apps and Background with its CPU and memory.
//! Runs on its own thread, once a second, only while the Performance page (everything) or Home (CPU, GPU and RAM
//! only) is open. Read-only Windows counters and
//! process times; no admin rights or drivers.

use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM};
use rigpulse_common::pdh::{self, Counter, Query};

#[derive(Clone, Default)]
pub struct Core {
    pub label: String,
    pub load: f64,
    pub ghz: f64,
    /// "P" performance, "E" efficient, empty when the CPU has one kind.
    pub kind: &'static str,
}

#[derive(Clone, Default)]
pub struct Group {
    /// Exe name, e.g. "chrome.exe".
    pub name: String,
    pub path: String,
    pub count: usize,
    /// Share of the whole CPU (all cores), like Task Manager.
    pub cpu: f64,
    pub mem_gb: f64,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub cpu: Option<f64>,
    pub cpu_ghz: Option<f64>,
    pub cpu_temp: Option<f64>,
    pub cores: Vec<Core>,
    pub gpu: Option<f64>,
    pub gpu_temp: Option<f64>,
    /// Temperature at which the GPU starts slowing itself down (NVIDIA only).
    pub gpu_slowdown: Option<f64>,
    pub gpu_mem_load: Option<f64>,
    pub gpu_ghz: Option<f64>,
    pub vram_used_gb: Option<f64>,
    pub vram_total_gb: Option<f64>,
    /// Memory in use, % (as Task Manager shows it).
    pub ram_pct: Option<f64>,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub ram_cached_gb: Option<f64>,
    pub apps: Vec<Group>,
    pub background: Vec<Group>,
    /// Icons for exes not sent before: (exe path, width, RGBA pixels).
    pub icons: Vec<(String, usize, Vec<u8>)>,
}

/// What the sampler reads: nothing, the basics for Home's bars (CPU, GPU, RAM), or everything for Performance
/// (programs and their icons too).
pub const OFF: u8 = 0;
pub const BASIC: u8 = 1;
pub const FULL: u8 = 2;

/// Starts the sampler thread. Snapshots arrive about once a second while `mode` isn't `OFF`.
pub fn start(mode: Arc<AtomicU8>) -> Receiver<Snapshot> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // The shell needs COM on this thread to hand out exe icons.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let mut m: Option<Sampler> = None;
        loop {
            let mode = mode.load(Ordering::Relaxed);
            if mode == OFF {
                // Page closed: drop counters and process handles, then idle.
                m = None;
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            if m.is_none() {
                m = Sampler::new();
            }
            if let Some(s) = m.as_mut() {
                if tx.send(s.sample(mode == FULL)).is_err() {
                    return; // window closed
                }
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
    });
    rx
}

struct Sampler {
    query: Query,
    cpu: Option<Counter>,
    cpu_perf: Option<Counter>,
    cpu_freq: Option<Counter>,
    core_load: Option<Counter>,
    core_perf: Option<Counter>,
    core_freq: Option<Counter>,
    gpu3d: Option<Counter>,
    gpu_mem: Option<Counter>,
    thermal: Option<Counter>,
    cached: Vec<Counter>,
    nvml: Option<rigpulse_common::nvidia::Nvidia>,
    kinds: HashMap<(u16, u32), &'static str>,
    procs: Procs,
    icons_sent: HashSet<String>,
}

impl Sampler {
    fn new() -> Option<Self> {
        let q = Query::open()?;
        let s = Sampler {
            cpu: q.add(r"\Processor Information(_Total)\% Processor Utility"),
            cpu_perf: q.add(r"\Processor Information(_Total)\% Processor Performance"),
            cpu_freq: q.add(r"\Processor Information(_Total)\Processor Frequency"),
            core_load: q.add(r"\Processor Information(*)\% Processor Utility"),
            core_perf: q.add(r"\Processor Information(*)\% Processor Performance"),
            core_freq: q.add(r"\Processor Information(*)\Processor Frequency"),
            gpu3d: q.add(r"\GPU Engine(*engtype_3D)\Utilization Percentage"),
            gpu_mem: q.add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            thermal: q.add(r"\Thermal Zone Information(*)\High Precision Temperature"),
            cached: [
                r"\Memory\Standby Cache Reserve Bytes",
                r"\Memory\Standby Cache Normal Priority Bytes",
                r"\Memory\Standby Cache Core Bytes",
                r"\Memory\Modified Page List Bytes",
            ]
            .iter()
            .filter_map(|p| q.add(p))
            .collect(),
            query: q,
            nvml: rigpulse_common::nvidia::Nvidia::open(),
            kinds: core_kinds(),
            procs: Procs::default(),
            icons_sent: HashSet::new(),
        };
        s.query.collect();
        Some(s)
    }

    fn sample(&mut self, with_programs: bool) -> Snapshot {
        self.query.collect();
        let gb = (1u64 << 30) as f64;
        let mut s = Snapshot { cpu: pdh::one(self.cpu).map(|v| v.min(100.0)), ..Default::default() };
        if let (Some(perf), Some(mhz)) = (pdh::one(self.cpu_perf), pdh::one(self.cpu_freq)) {
            s.cpu_ghz = Some(perf / 100.0 * mhz / 1000.0);
        }
        // Thermal zones report tenths of a kelvin; the hottest zone is the CPU on most laptops and desktops.
        s.cpu_temp = pdh::many(self.thermal).into_iter().map(|(_, v)| v / 10.0 - 273.15).filter(|t| (1.0..130.0).contains(t)).reduce(f64::max);

        // Every logical processor: "0,5" = group 0, number 5.
        let perf: HashMap<String, f64> = pdh::many(self.core_perf).into_iter().collect();
        let freq: HashMap<String, f64> = pdh::many(self.core_freq).into_iter().collect();
        let mut cores: Vec<((u16, u32), Core)> = pdh::many(self.core_load)
            .into_iter()
            .filter(|(n, _)| !n.contains("_Total"))
            .filter_map(|(n, load)| {
                let (g, i) = n.split_once(',')?;
                let key = (g.parse().ok()?, i.parse().ok()?);
                let ghz = perf.get(&n).zip(freq.get(&n)).map(|(p, f)| p / 100.0 * f / 1000.0).unwrap_or(0.0);
                Some((key, Core { label: String::new(), load: load.min(100.0), ghz, kind: self.kinds.get(&key).copied().unwrap_or("") }))
            })
            .collect();
        cores.sort_by_key(|(k, _)| *k);
        s.cores = cores
            .into_iter()
            .enumerate()
            .map(|(i, (_, mut c))| {
                c.label = format!("Core {i}");
                c
            })
            .collect();

        // GPU: NVIDIA's own readings when present, else Windows' vendor-neutral counters.
        if let Some(r) = self.nvml.as_ref().map(|n| n.read()) {
            s.gpu = r.util;
            s.gpu_mem_load = r.mem_util;
            s.gpu_temp = r.temp;
            s.gpu_slowdown = r.slowdown;
            s.gpu_ghz = r.mhz.map(|m| m / 1000.0);
            s.vram_used_gb = r.vram_used_gb;
            s.vram_total_gb = r.vram_total_gb;
        } else {
            s.gpu = pdh::gpu_busiest(pdh::many(self.gpu3d));
            s.vram_used_gb = pdh::many(self.gpu_mem).into_iter().map(|(_, v)| v / gb).reduce(f64::max);
        }

        if let Some(m) = rigpulse_common::memory() {
            s.ram_pct = Some(m.load_pct);
            s.ram_total_gb = m.total_gb;
            s.ram_used_gb = m.used_gb;
        }
        let cached: Vec<f64> = self.cached.iter().filter_map(|c| pdh::one(Some(*c))).collect();
        if !cached.is_empty() {
            s.ram_cached_gb = Some(cached.iter().sum::<f64>() / gb);
        }

        if !with_programs {
            self.procs = Procs::default(); // close the process handles while only Home's bars are needed
            return s;
        }
        let (apps, background) = self.procs.sample();
        for g in apps.iter().chain(background.iter()) {
            if !g.path.is_empty() && self.icons_sent.insert(g.path.clone()) {
                if let Some((w, px)) = exe_icon(&g.path) {
                    s.icons.push((g.path.clone(), w, px));
                }
            }
        }
        s.apps = apps;
        s.background = background;
        s
    }
}

/// (group, number) of each logical processor -> "P" or "E" on hybrid CPUs.
fn core_kinds() -> HashMap<(u16, u32), &'static str> {
    let cores = crate::system::core_list();
    let top = cores.iter().map(|c| c.0).max().unwrap_or(0);
    let mut out = HashMap::new();
    if cores.iter().all(|c| c.0 == top) {
        return out; // one kind of core
    }
    for (class, group, mask) in cores {
        for bit in 0..usize::BITS {
            if mask & (1 << bit) != 0 {
                out.insert((group, bit), if class == top { "P" } else { "E" });
            }
        }
    }
    out
}

// ---------- Processes ----------

/// Programs for the Performance page: the shared process table (handles kept open between samples), grouped by exe.
#[derive(Default)]
struct Procs {
    table: rigpulse_common::procs::ProcTable,
}

impl Procs {
    /// Groups every process by exe name. A group is an App when any of its processes owns a visible window.
    fn sample(&mut self) -> (Vec<Group>, Vec<Group>) {
        let windowed = windowed_pids();
        let mut groups: HashMap<String, (Group, bool)> = HashMap::new();
        for p in self.table.sample(true) {
            let entry = groups.entry(p.exe.to_lowercase()).or_insert_with(|| (Group { name: p.exe.clone(), ..Default::default() }, false));
            entry.0.count += 1;
            entry.0.cpu += p.cpu;
            entry.0.mem_gb += p.mem_gb;
            if entry.0.path.is_empty() {
                entry.0.path = p.path;
            }
            entry.1 |= windowed.contains(&p.pid);
        }
        let (mut apps, mut bg): (Vec<_>, Vec<_>) = groups.into_values().partition(|(_, app)| *app);
        let sort = |v: &mut Vec<(Group, bool)>| v.sort_by(|a, b| b.0.cpu.total_cmp(&a.0.cpu).then(b.0.mem_gb.total_cmp(&a.0.mem_gb)));
        sort(&mut apps);
        sort(&mut bg);
        (apps.into_iter().map(|g| g.0).collect(), bg.into_iter().map(|g| g.0).collect())
    }
}

/// Processes that own a window you can see on the taskbar (visible, titled, not owned, not cloaked).
fn windowed_pids() -> HashSet<u32> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> windows::core::BOOL {
        let set = &mut *(l.0 as *mut HashSet<u32>);
        if IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).map_or(true, |o| o.is_invalid()) && GetWindowTextLengthW(h) > 0 {
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
            if cloaked == 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                set.insert(pid);
            }
        }
        true.into()
    }
    let mut set = HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut set as *mut _ as isize));
    }
    set
}

/// The exe's own icon as RGBA pixels (32 × 32).
fn exe_icon(path: &str) -> Option<(usize, Vec<u8>)> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
    unsafe {
        let mut fi = SHFILEINFOW::default();
        let wide = windows::core::HSTRING::from(path);
        if SHGetFileInfoW(&wide, Default::default(), Some(&mut fi), size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON) == 0 || fi.hIcon.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        let ok = GetIconInfo(fi.hIcon, &mut ii).is_ok();
        let mut result = None;
        if ok && !ii.hbmColor.is_invalid() {
            let mut bm = BITMAP::default();
            GetObjectW(ii.hbmColor.into(), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
            let (w, h) = (bm.bmWidth.max(0) as usize, bm.bmHeight.max(0) as usize);
            if w > 0 && h == w {
                let mut bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w as i32,
                        biHeight: -(h as i32), // top-down rows
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut px = vec![0u8; w * h * 4];
                let dc = GetDC(None);
                let lines = GetDIBits(dc, ii.hbmColor, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
                ReleaseDC(None, dc);
                if lines > 0 {
                    let has_alpha = px.chunks(4).any(|c| c[3] != 0);
                    for c in px.chunks_mut(4) {
                        c.swap(0, 2); // BGRA -> RGBA
                        if !has_alpha {
                            c[3] = 255;
                        }
                    }
                    result = Some((w, px));
                }
            }
        }
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor.into());
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask.into());
        }
        let _ = DestroyIcon(fi.hIcon);
        result
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_mode_reads_cpu_and_ram_without_programs() {
        let mode = Arc::new(AtomicU8::new(BASIC));
        let rx = start(mode.clone());
        let s = rx.recv_timeout(Duration::from_secs(10)).expect("a snapshot in Home mode");
        assert!(s.ram_total_gb > 0.0 && s.ram_pct.is_some(), "RAM read");
        assert!(s.apps.is_empty() && s.background.is_empty(), "no programs in Home mode");
        // Performance mode adds the programs.
        mode.store(FULL, Ordering::Relaxed);
        let with_programs = (0..5).find_map(|_| rx.recv_timeout(Duration::from_secs(5)).ok().filter(|s| !s.background.is_empty()));
        assert!(with_programs.is_some(), "programs in Performance mode");
    }
}
