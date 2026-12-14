//! Live system view for the Performance page: CPU (total, every core, clock, temperature), GPU (load, temperature,
//! VRAM), RAM (in use, cached), and every running program grouped into Apps and Background with its CPU and memory.
//! Runs on its own thread, once a second, only while the Performance page is open. Read-only Windows counters and
//! process times; no admin rights or drivers.

use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::System::Performance::*;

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
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub ram_cached_gb: Option<f64>,
    pub apps: Vec<Group>,
    pub background: Vec<Group>,
    /// Icons for exes not sent before: (exe path, width, RGBA pixels).
    pub icons: Vec<(String, usize, Vec<u8>)>,
}

/// Starts the sampler thread. Snapshots arrive about once a second while `active` is true.
pub fn start(active: Arc<AtomicBool>) -> Receiver<Snapshot> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // The shell needs COM on this thread to hand out exe icons.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let mut m: Option<Sampler> = None;
        loop {
            if active.load(Ordering::Relaxed) {
                let s = m.get_or_insert_with(Sampler::new);
                if tx.send(s.sample()).is_err() {
                    return; // window closed
                }
                std::thread::sleep(Duration::from_millis(1000));
            } else {
                // Page closed: drop counters and process handles, then idle.
                m = None;
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    });
    rx
}

struct Counter(PDH_HCOUNTER);

struct Sampler {
    query: PDH_HQUERY,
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
    nvml: Option<nvml_wrapper::Nvml>,
    kinds: HashMap<(u16, u32), &'static str>,
    procs: Procs,
    icons_sent: HashSet<String>,
}

fn add(q: PDH_HQUERY, path: &str) -> Option<Counter> {
    let w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut c = PDH_HCOUNTER::default();
    (unsafe { PdhAddEnglishCounterW(q, PCWSTR(w.as_ptr()), 0, &mut c) } == 0).then_some(Counter(c))
}

const FMT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000); // PDH_FMT_NOCAP100

fn one(c: &Option<Counter>) -> Option<f64> {
    let c = c.as_ref()?;
    let mut v = PDH_FMT_COUNTERVALUE::default();
    (unsafe { PdhGetFormattedCounterValue(c.0, FMT, None, &mut v) } == 0 && v.CStatus == 0).then_some(unsafe { v.Anonymous.doubleValue })
}

fn many(c: &Option<Counter>) -> Vec<(String, f64)> {
    let Some(c) = c else { return Vec::new() };
    let (mut size, mut count) = (0u32, 0u32);
    unsafe { PdhGetFormattedCounterArrayW(c.0, FMT, &mut size, &mut count, None) };
    if size == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    if unsafe { PdhGetFormattedCounterArrayW(c.0, FMT, &mut size, &mut count, Some(items)) } != 0 {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(items, count as usize) }
        .iter()
        .filter(|it| it.FmtValue.CStatus == 0)
        .map(|it| (unsafe { it.szName.to_string() }.unwrap_or_default(), unsafe { it.FmtValue.Anonymous.doubleValue }))
        .collect()
}

impl Sampler {
    fn new() -> Self {
        let mut q = PDH_HQUERY::default();
        unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) };
        let s = Sampler {
            cpu: add(q, r"\Processor Information(_Total)\% Processor Utility"),
            cpu_perf: add(q, r"\Processor Information(_Total)\% Processor Performance"),
            cpu_freq: add(q, r"\Processor Information(_Total)\Processor Frequency"),
            core_load: add(q, r"\Processor Information(*)\% Processor Utility"),
            core_perf: add(q, r"\Processor Information(*)\% Processor Performance"),
            core_freq: add(q, r"\Processor Information(*)\Processor Frequency"),
            gpu3d: add(q, r"\GPU Engine(*engtype_3D)\Utilization Percentage"),
            gpu_mem: add(q, r"\GPU Adapter Memory(*)\Dedicated Usage"),
            thermal: add(q, r"\Thermal Zone Information(*)\High Precision Temperature"),
            cached: [
                r"\Memory\Standby Cache Reserve Bytes",
                r"\Memory\Standby Cache Normal Priority Bytes",
                r"\Memory\Standby Cache Core Bytes",
                r"\Memory\Modified Page List Bytes",
            ]
            .iter()
            .filter_map(|p| add(q, p))
            .collect(),
            query: q,
            nvml: nvml_wrapper::Nvml::init().ok().filter(|n| n.device_by_index(0).is_ok()),
            kinds: core_kinds(),
            procs: Procs::default(),
            icons_sent: HashSet::new(),
        };
        unsafe { PdhCollectQueryData(q) };
        s
    }

    fn sample(&mut self) -> Snapshot {
        unsafe { PdhCollectQueryData(self.query) };
        let gb = (1u64 << 30) as f64;
        let mut s = Snapshot { cpu: one(&self.cpu).map(|v| v.min(100.0)), ..Default::default() };
        if let (Some(perf), Some(mhz)) = (one(&self.cpu_perf), one(&self.cpu_freq)) {
            s.cpu_ghz = Some(perf / 100.0 * mhz / 1000.0);
        }
        // Thermal zones report tenths of a kelvin; the hottest zone is the CPU on most laptops and desktops.
        s.cpu_temp = many(&self.thermal).into_iter().map(|(_, v)| v / 10.0 - 273.15).filter(|t| (1.0..130.0).contains(t)).reduce(f64::max);

        // Every logical processor: "0,5" = group 0, number 5.
        let perf: HashMap<String, f64> = many(&self.core_perf).into_iter().collect();
        let freq: HashMap<String, f64> = many(&self.core_freq).into_iter().collect();
        let mut cores: Vec<((u16, u32), Core)> = many(&self.core_load)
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
        if let Some(d) = self.nvml.as_ref().and_then(|n| n.device_by_index(0).ok()) {
            use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor, TemperatureThreshold};
            if let Ok(u) = d.utilization_rates() {
                s.gpu = Some(u.gpu as f64);
                s.gpu_mem_load = Some(u.memory as f64);
            }
            s.gpu_temp = d.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f64);
            s.gpu_slowdown = d.temperature_threshold(TemperatureThreshold::Slowdown).ok().map(|t| t as f64);
            s.gpu_ghz = d.clock_info(Clock::Graphics).ok().map(|m| m as f64 / 1000.0);
            if let Ok(m) = d.memory_info() {
                s.vram_used_gb = Some(m.used as f64 / gb);
                s.vram_total_gb = Some(m.total as f64 / gb);
            }
        } else {
            let mut per: HashMap<String, f64> = HashMap::new();
            for (n, v) in many(&self.gpu3d) {
                let key = n.split_once("luid_").map(|(_, k)| k.chars().take(21).collect()).unwrap_or(n);
                *per.entry(key).or_default() += v;
            }
            s.gpu = per.into_values().reduce(f64::max).map(|v| v.min(100.0));
            s.vram_used_gb = many(&self.gpu_mem).into_iter().map(|(_, v)| v / gb).reduce(f64::max);
        }

        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
            s.ram_total_gb = m.ullTotalPhys as f64 / gb;
            s.ram_used_gb = (m.ullTotalPhys - m.ullAvailPhys) as f64 / gb;
        }
        let cached: Vec<f64> = self.cached.iter().filter_map(|c| one(&Some(Counter(c.0)))).collect();
        if !cached.is_empty() {
            s.ram_cached_gb = Some(cached.iter().sum::<f64>() / gb);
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

impl Drop for Sampler {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// (group, number) of each logical processor -> "P" or "E" on hybrid CPUs.
fn core_kinds() -> HashMap<(u16, u32), &'static str> {
    use windows::Win32::System::SystemInformation::*;
    let mut out = HashMap::new();
    unsafe {
        let mut len = 0u32;
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len);
        let mut buf = vec![0u8; len as usize];
        if len == 0 || GetLogicalProcessorInformationEx(RelationProcessorCore, Some(buf.as_mut_ptr() as *mut _), &mut len).is_err() {
            return out;
        }
        let mut cores = Vec::new();
        let mut off = 0usize;
        while off < len as usize {
            let info = &*(buf.as_ptr().add(off) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX);
            let p = &info.Anonymous.Processor;
            let gm = p.GroupMask[0];
            cores.push((p.EfficiencyClass, gm.Group, gm.Mask));
            off += info.Size as usize;
        }
        let top = cores.iter().map(|c| c.0).max().unwrap_or(0);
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
    }
    out
}

// ---------- Processes ----------

#[derive(Default)]
struct Procs {
    /// pid -> (handle, last CPU time in 100 ns, exe path)
    open: HashMap<u32, (HANDLE, u64, String)>,
    last: Option<Instant>,
}

unsafe impl Send for Procs {}

impl Drop for Procs {
    fn drop(&mut self) {
        for (h, _, _) in self.open.values() {
            unsafe {
                let _ = CloseHandle(*h);
            }
        }
    }
}

impl Procs {
    /// Groups every process by exe name. A group is an App when any of its processes owns a visible window.
    fn sample(&mut self) -> (Vec<Group>, Vec<Group>) {
        use windows::Win32::System::Diagnostics::ToolHelp::*;
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows::Win32::System::Threading::*;
        let now = Instant::now();
        let elapsed = self.last.map(|t| now.duration_since(t).as_secs_f64()).unwrap_or(0.0);
        self.last = Some(now);
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
        let windowed = windowed_pids();

        let mut seen = HashSet::new();
        let mut groups: HashMap<String, (Group, bool)> = HashMap::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return (Vec::new(), Vec::new()) };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut ok = Process32FirstW(snap, &mut e).is_ok();
            while ok {
                let pid = e.th32ProcessID;
                let name = String::from_utf16_lossy(&e.szExeFile[..e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)]);
                ok = Process32NextW(snap, &mut e).is_ok();
                if pid == 0 {
                    continue; // System Idle Process
                }
                seen.insert(pid);
                if let std::collections::hash_map::Entry::Vacant(slot) = self.open.entry(pid) {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        let mut buf = [0u16; 520];
                        let mut n = buf.len() as u32;
                        let path = if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
                            String::from_utf16_lossy(&buf[..n as usize])
                        } else {
                            String::new()
                        };
                        slot.insert((h, u64::MAX, path));
                    }
                }
                let (mut cpu, mut mem, mut path) = (0.0, 0.0, String::new());
                if let Some((h, last_t, p)) = self.open.get_mut(&pid) {
                    let (mut c, mut x, mut k, mut u) = Default::default();
                    if GetProcessTimes(*h, &mut c, &mut x, &mut k, &mut u).is_ok() {
                        let t = ft(k) + ft(u);
                        if *last_t != u64::MAX && elapsed > 0.0 && t >= *last_t {
                            cpu = (t - *last_t) as f64 / 1e7 / elapsed / cpus * 100.0;
                        }
                        *last_t = t;
                    }
                    let mut pm = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
                    if GetProcessMemoryInfo(*h, &mut pm, pm.cb).is_ok() {
                        mem = pm.WorkingSetSize as f64 / (1u64 << 30) as f64;
                    }
                    path = p.clone();
                }
                let key = name.to_lowercase();
                let entry = groups.entry(key).or_insert_with(|| (Group { name: name.clone(), ..Default::default() }, false));
                entry.0.count += 1;
                entry.0.cpu += cpu;
                entry.0.mem_gb += mem;
                if entry.0.path.is_empty() {
                    entry.0.path = path;
                }
                entry.1 |= windowed.contains(&pid);
            }
            let _ = CloseHandle(snap);
        }
        // Forget processes that have ended.
        self.open.retain(|pid, (h, _, _)| {
            let keep = seen.contains(pid);
            if !keep {
                unsafe {
                    let _ = CloseHandle(*h);
                }
            }
            keep
        });
        let (mut apps, mut bg): (Vec<_>, Vec<_>) = groups.into_values().partition(|(_, app)| *app);
        let sort = |v: &mut Vec<(Group, bool)>| v.sort_by(|a, b| b.0.cpu.total_cmp(&a.0.cpu).then(b.0.mem_gb.total_cmp(&a.0.mem_gb)));
        sort(&mut apps);
        sort(&mut bg);
        (apps.into_iter().map(|g| g.0).collect(), bg.into_iter().map(|g| g.0).collect())
    }
}

fn ft(f: windows::Win32::Foundation::FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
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

