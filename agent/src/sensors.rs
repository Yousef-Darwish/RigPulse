//! System sensors that need no kernel driver and adapt to the hardware present:
//! - CPU: Windows PDH counters (any Intel/AMD CPU, any Windows language via English counter names)
//! - CPU power: Windows Energy Meter, whichever package/CPU instance this PC exposes (if any)
//! - GPU: NVIDIA via NVML (usage, temp, clocks, power, throttling); any other GPU via the
//!   Windows "GPU Engine" counter (usage only)

use rigpulse_common::nvidia::Nvidia;
use rigpulse_common::pdh::{self, Counter, Query};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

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
    query: Query,
    utility: Option<Counter>,
    freq: Option<Counter>,
    limit: Option<Counter>,
    power: Option<Counter>,
    cores: Option<Counter>,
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
        let query = Query::open()?;
        let cpu = Cpu {
            utility: query.add(r"\Processor Information(_Total)\% Processor Utility"),
            freq: query.add(r"\Processor Information(_Total)\Actual Frequency"),
            limit: query.add(r"\Processor Information(_Total)\% Performance Limit"),
            power: query.add(r"\Energy Meter(*)\Power"),
            cores: query.add(r"\Processor Information(*)\% Processor Time"),
            query,
        };
        cpu.query.collect();
        Some(cpu)
    }

    pub fn read(&mut self) -> CpuReading {
        self.query.collect();
        CpuReading {
            utility: pdh::one(self.utility),
            core_max: pdh::many(self.cores)
                .into_iter()
                .filter(|(n, _)| !n.contains("_Total"))
                .map(|(_, v)| v.min(100.0))
                .reduce(f64::max),
            mhz: pdh::one(self.freq),
            limit: pdh::one(self.limit),
            watts: cpu_power_instance(&pdh::many(self.power)),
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
    Nvml(Box<Nvidia>),
    /// Any vendor: 3D-engine utilization from Windows, per adapter.
    Pdh { query: Query, counter: Option<Counter> },
}

impl Gpu {
    /// NVML when an NVIDIA GPU is present (set RIGPULSE_NO_NVML=1 to force the generic path for testing).
    pub fn new() -> Option<Self> {
        if std::env::var_os("RIGPULSE_NO_NVML").is_none() {
            if let Some(nv) = Nvidia::open() {
                return Some(Gpu::Nvml(Box::new(nv)));
            }
        }
        let query = Query::open()?;
        let counter = query.add(r"\GPU Engine(*engtype_3D)\Utilization Percentage");
        query.collect();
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
            Gpu::Nvml(n) => n.name(),
            Gpu::Pdh { .. } => rigpulse_common::gpu_name(),
        }
    }

    pub fn read(&self) -> GpuReading {
        match self {
            Gpu::Nvml(nv) => {
                let r = nv.read();
                GpuReading { util: r.util, temp: r.temp, mhz: r.mhz, watts: r.watts, reasons: r.reasons, vram_gb: r.vram_used_gb }
            }
            Gpu::Pdh { query, counter } => {
                query.collect();
                GpuReading { util: pdh::gpu_busiest(pdh::many(*counter)), ..Default::default() }
            }
        }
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
