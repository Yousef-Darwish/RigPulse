//! System sensors that need no kernel driver and adapt to the hardware present:
//! - CPU: Windows PDH counters (any Intel/AMD CPU, any Windows language via English counter names)
//! - CPU power: Windows Energy Meter, whichever package/CPU instance this PC exposes (if any)
//! - GPU: NVIDIA via NVML (usage, temp, clocks, power, throttling); any other GPU via the
//!   Windows "GPU Engine" counter (usage only)

use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::Nvml;
use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_query() -> Option<PDH_HQUERY> {
    let mut q = PDH_HQUERY::default();
    (unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) } == 0).then_some(q)
}

fn add(query: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
    let w = wide(path);
    let mut c = PDH_HCOUNTER::default();
    (unsafe { PdhAddEnglishCounterW(query, PCWSTR(w.as_ptr()), 0, &mut c) } == 0).then_some(c)
}

fn value(c: Option<PDH_HCOUNTER>) -> Option<f64> {
    let c = c?;
    let mut v = PDH_FMT_COUNTERVALUE::default();
    let st = unsafe { PdhGetFormattedCounterValue(c, PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000 /* NOCAP100 */), None, &mut v) };
    (st == 0 && v.CStatus == 0).then(|| unsafe { v.Anonymous.doubleValue })
}

/// All instances of a wildcard counter as (instance name, value).
fn array(c: Option<PDH_HCOUNTER>) -> Vec<(String, f64)> {
    let Some(c) = c else { return vec![] };
    let (mut size, mut count) = (0u32, 0u32);
    let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
    unsafe {
        PdhGetFormattedCounterArrayW(c, fmt, &mut size, &mut count, None);
    }
    if size == 0 {
        return vec![];
    }
    let mut buf = vec![0u64; (size as usize).div_ceil(8)]; // 8-byte aligned for the item structs
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    if unsafe { PdhGetFormattedCounterArrayW(c, fmt, &mut size, &mut count, Some(items)) } != 0 {
        return vec![];
    }
    unsafe { std::slice::from_raw_parts(items, count as usize) }
        .iter()
        .filter(|it| it.FmtValue.CStatus == 0)
        .map(|it| (unsafe { it.szName.to_string() }.unwrap_or_default(), unsafe { it.FmtValue.Anonymous.doubleValue }))
        .collect()
}

/// Picks the Energy Meter instance that measures the CPU package: Intel exposes `rapl_package0_pkg`;
/// other vendors may use different names. DRAM, GPU (pp1) and the total are excluded.
fn cpu_power_instance(items: &[(String, f64)]) -> Option<f64> {
    let lower: Vec<(String, f64)> = items.iter().map(|(n, v)| (n.to_ascii_lowercase(), *v)).collect();
    let ok = |n: &str| !(n.contains("dram") || n.contains("pp1") || n.contains("gpu") || n.contains("_total"));
    for key in ["pkg", "package", "cpu", "core", "pp0"] {
        if let Some((_, v)) = lower.iter().find(|(n, _)| n.contains(key) && ok(n)) {
            return Some(*v / 1000.0); // mW -> W
        }
    }
    None
}

pub struct Cpu {
    query: PDH_HQUERY,
    utility: Option<PDH_HCOUNTER>,
    freq: Option<PDH_HCOUNTER>,
    limit: Option<PDH_HCOUNTER>,
    power: Option<PDH_HCOUNTER>,
    cores: Option<PDH_HCOUNTER>,
}

#[derive(Default)]
pub struct CpuReading {
    pub utility: Option<f64>,
    pub core_max: Option<f64>,
    pub mhz: Option<f64>,
    pub limit: Option<f64>,
    pub watts: Option<f64>,
}

impl Cpu {
    pub fn new() -> Option<Self> {
        let query = open_query()?;
        let cpu = Cpu {
            utility: add(query, r"\Processor Information(_Total)\% Processor Utility"),
            freq: add(query, r"\Processor Information(_Total)\Actual Frequency"),
            limit: add(query, r"\Processor Information(_Total)\% Performance Limit"),
            power: add(query, r"\Energy Meter(*)\Power"),
            cores: add(query, r"\Processor Information(*)\% Processor Time"),
            query,
        };
        unsafe {
            PdhCollectQueryData(query);
        }
        Some(cpu)
    }

    pub fn read(&mut self) -> CpuReading {
        unsafe {
            PdhCollectQueryData(self.query);
        }
        CpuReading {
            utility: value(self.utility),
            core_max: array(self.cores)
                .into_iter()
                .filter(|(n, _)| !n.contains("_Total"))
                .map(|(_, v)| v.min(100.0))
                .reduce(f64::max),
            mhz: value(self.freq),
            limit: value(self.limit),
            watts: cpu_power_instance(&array(self.power)),
        }
    }
}

impl Drop for Cpu {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

#[derive(Default)]
pub struct GpuReading {
    pub util: Option<f64>,
    pub temp: Option<f64>,
    pub mhz: Option<f64>,
    pub watts: Option<f64>,
    pub reasons: Option<i64>,
    pub vram_gb: Option<f64>,
}

pub enum Gpu {
    Nvml(Nvml),
    /// Any vendor: 3D-engine utilization from Windows, per adapter.
    Pdh { query: PDH_HQUERY, counter: Option<PDH_HCOUNTER> },
}

impl Gpu {
    /// NVML when an NVIDIA GPU is present (set RIGPULSE_NO_NVML=1 to force the generic path for testing).
    pub fn new() -> Option<Self> {
        if std::env::var_os("RIGPULSE_NO_NVML").is_none() {
            if let Ok(nvml) = Nvml::init() {
                if nvml.device_by_index(0).is_ok() {
                    return Some(Gpu::Nvml(nvml));
                }
            }
        }
        let query = open_query()?;
        let counter = add(query, r"\GPU Engine(*engtype_3D)\Utilization Percentage");
        unsafe {
            PdhCollectQueryData(query);
        }
        counter.map(|_| Gpu::Pdh { query, counter })
    }

    pub fn source(&self) -> &'static str {
        match self {
            Gpu::Nvml(_) => "nvml",
            Gpu::Pdh { .. } => "pdh",
        }
    }

    pub fn name(&self) -> String {
        match self {
            Gpu::Nvml(n) => n.device_by_index(0).and_then(|d| d.name()).unwrap_or_default(),
            Gpu::Pdh { .. } => rigpulse_common::gpu_name(),
        }
    }

    pub fn read(&self) -> GpuReading {
        match self {
            Gpu::Nvml(nvml) => {
                let Ok(d) = nvml.device_by_index(0) else { return GpuReading::default() };
                GpuReading {
                    util: d.utilization_rates().ok().map(|u| u.gpu as f64),
                    temp: d.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f64),
                    mhz: d.clock_info(Clock::Graphics).ok().map(|c| c as f64),
                    watts: d.power_usage().ok().map(|mw| mw as f64 / 1000.0),
                    reasons: d.current_throttle_reasons().ok().map(|r| r.bits() as i64),
                    vram_gb: d.memory_info().ok().map(|m| m.used as f64 / (1u64 << 30) as f64),
                }
            }
            Gpu::Pdh { query, counter } => {
                unsafe {
                    PdhCollectQueryData(*query);
                }
                // Instances are per process and engine: "pid_<n>_luid_<adapter>_phys_0_eng_<e>_engtype_3D".
                // Sum processes per adapter+engine, then take the busiest adapter (the one running the game).
                let mut per: HashMap<String, f64> = HashMap::new();
                for (name, v) in array(*counter) {
                    let key = name.split_once("luid_").map(|(_, k)| k.to_string()).unwrap_or(name);
                    *per.entry(key).or_default() += v;
                }
                GpuReading { util: per.into_values().reduce(f64::max).map(|v| v.min(100.0)), ..Default::default() }
            }
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Gpu::Pdh { query, .. } = self {
            unsafe {
                PdhCloseQuery(*query);
            }
        }
    }
}

pub fn total_ram_gb() -> f64 {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
        m.ullTotalPhys as f64 / (1u64 << 30) as f64
    } else {
        0.0
    }
}

/// (memory load %, used GB)
pub fn memory() -> (Option<f64>, Option<f64>) {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
        let used = (m.ullTotalPhys - m.ullAvailPhys) as f64 / (1u64 << 30) as f64;
        (Some(m.dwMemoryLoad as f64), Some(used))
    } else {
        (None, None)
    }
}

pub fn foreground_pid() -> u32 {
    let mut pid = 0u32;
    unsafe {
        let h = GetForegroundWindow();
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    pid
}
