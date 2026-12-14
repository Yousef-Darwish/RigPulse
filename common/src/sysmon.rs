//! Tiny system sampler for the UI's Home bars (CPU, RAM, GPU usage) while no game is being recorded.
//! Uses the same Windows counters as the collector; runs only while the window is open.

use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub struct SysMon {
    query: PDH_HQUERY,
    cpu: Option<PDH_HCOUNTER>,
    gpu: Option<PDH_HCOUNTER>,
}

#[derive(Clone, Copy, Default)]
pub struct SysNow {
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub ram: Option<f64>,
    pub ram_used_gb: Option<f64>,
    pub ram_total_gb: Option<f64>,
}

fn add(q: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
    let w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut c = PDH_HCOUNTER::default();
    (unsafe { PdhAddEnglishCounterW(q, PCWSTR(w.as_ptr()), 0, &mut c) } == 0).then_some(c)
}

impl SysMon {
    pub fn new() -> Option<Self> {
        let mut q = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) } != 0 {
            return None;
        }
        let m = SysMon {
            cpu: add(q, r"\Processor Information(_Total)\% Processor Utility"),
            gpu: add(q, r"\GPU Engine(*engtype_3D)\Utilization Percentage"),
            query: q,
        };
        unsafe {
            PdhCollectQueryData(q);
        }
        Some(m)
    }

    pub fn read(&mut self) -> SysNow {
        let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
        unsafe {
            PdhCollectQueryData(self.query);
        }
        let cpu = self.cpu.and_then(|c| {
            let mut v = PDH_FMT_COUNTERVALUE::default();
            (unsafe { PdhGetFormattedCounterValue(c, fmt, None, &mut v) } == 0 && v.CStatus == 0)
                .then(|| unsafe { v.Anonymous.doubleValue }.min(100.0))
        });
        let gpu = self.gpu.and_then(|c| {
            let (mut size, mut count) = (0u32, 0u32);
            unsafe {
                PdhGetFormattedCounterArrayW(c, fmt, &mut size, &mut count, None);
            }
            if size == 0 {
                return None;
            }
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if unsafe { PdhGetFormattedCounterArrayW(c, fmt, &mut size, &mut count, Some(items)) } != 0 {
                return None;
            }
            let mut per: HashMap<String, f64> = HashMap::new();
            for it in unsafe { std::slice::from_raw_parts(items, count as usize) } {
                if it.FmtValue.CStatus == 0 {
                    let name = unsafe { it.szName.to_string() }.unwrap_or_default();
                    let key = name.split_once("luid_").map(|(_, k)| k.to_string()).unwrap_or(name);
                    *per.entry(key).or_default() += unsafe { it.FmtValue.Anonymous.doubleValue };
                }
            }
            per.into_values().reduce(f64::max).map(|v| v.min(100.0))
        });
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let (ram, used, total) = if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
            let gb = (1u64 << 30) as f64;
            (Some(m.dwMemoryLoad as f64), Some((m.ullTotalPhys - m.ullAvailPhys) as f64 / gb), Some(m.ullTotalPhys as f64 / gb))
        } else {
            (None, None, None)
        };
        SysNow { cpu, gpu, ram, ram_used_gb: used, ram_total_gb: total }
    }
}

impl Drop for SysMon {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
