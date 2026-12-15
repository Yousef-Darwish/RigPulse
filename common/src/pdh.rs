//! Windows performance counters (PDH), added by their English names so any Windows language works.
//! Shared by the collector and the window, so both measure CPU and GPU load the same way.

use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::System::Performance::*;

/// One PDH query and the counters added to it; closed when dropped.
pub struct Query(PDH_HQUERY);

#[derive(Clone, Copy)]
pub struct Counter(PDH_HCOUNTER);

/// Raw values above 100 are kept (PDH_FMT_NOCAP100): a busy core can briefly read 101%.
const FMT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);

impl Query {
    pub fn open() -> Option<Self> {
        let mut q = PDH_HQUERY::default();
        (unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) } == 0).then_some(Query(q))
    }

    /// Adds a counter such as `\Processor Information(_Total)\% Processor Utility`. None if this PC lacks it.
    pub fn add(&self, path: &str) -> Option<Counter> {
        let w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut c = PDH_HCOUNTER::default();
        (unsafe { PdhAddEnglishCounterW(self.0, PCWSTR(w.as_ptr()), 0, &mut c) } == 0).then_some(Counter(c))
    }

    /// Takes a new reading of every counter. Rates (%, per second) compare two readings, so collect once right
    /// after adding counters and then once per sample.
    pub fn collect(&self) {
        unsafe {
            PdhCollectQueryData(self.0);
        }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.0);
        }
    }
}

/// The value of a single-instance counter at the last collection.
pub fn one(c: Option<Counter>) -> Option<f64> {
    let c = c?;
    let mut v = PDH_FMT_COUNTERVALUE::default();
    (unsafe { PdhGetFormattedCounterValue(c.0, FMT, None, &mut v) } == 0 && v.CStatus == 0).then_some(unsafe { v.Anonymous.doubleValue })
}

/// Every instance of a wildcard counter (`(*)`) as (instance name, value).
pub fn many(c: Option<Counter>) -> Vec<(String, f64)> {
    let Some(c) = c else { return Vec::new() };
    let (mut size, mut count) = (0u32, 0u32);
    unsafe {
        PdhGetFormattedCounterArrayW(c.0, FMT, &mut size, &mut count, None);
    }
    if size == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u64; (size as usize).div_ceil(8)]; // 8-byte aligned for the item structs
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

/// GPU load the way Task Manager shows it, from `\GPU Engine(*engtype_3D)\Utilization Percentage`. Instances are
/// per process and engine ("pid_<n>_luid_<adapter>_phys_0_eng_<e>_engtype_3D"): add up the processes on each
/// adapter's engine, then take the busiest one (the adapter running the game).
pub fn gpu_busiest(items: Vec<(String, f64)>) -> Option<f64> {
    let mut per: HashMap<String, f64> = HashMap::new();
    for (name, v) in items {
        let key = name.split_once("luid_").map(|(_, k)| k.to_string()).unwrap_or(name);
        *per.entry(key).or_default() += v;
    }
    per.into_values().reduce(f64::max).map(|v| v.min(100.0))
}

#[cfg(test)]
mod tests {
    use super::gpu_busiest;

    #[test]
    fn gpu_load_adds_processes_per_engine_and_takes_the_busiest() {
        let items = vec![
            ("pid_10_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_string(), 30.0), // game on the NVIDIA card
            ("pid_11_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_string(), 25.0), // browser on the same engine
            ("pid_12_luid_0x0_0x2_phys_0_eng_0_engtype_3D".to_string(), 40.0), // something on the iGPU
        ];
        assert_eq!(gpu_busiest(items), Some(55.0));
        assert_eq!(gpu_busiest(vec![("x_luid_a".into(), 80.0), ("y_luid_a".into(), 70.0)]), Some(100.0), "capped at 100");
        assert_eq!(gpu_busiest(Vec::new()), None);
    }
}
