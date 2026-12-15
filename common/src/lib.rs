//! Shared code for the RigPulse collector and UI: paths, config, database and analysis.

pub mod config;
pub mod db;
pub mod hist;
pub mod library;
pub mod nvidia;
pub mod pdh;
pub mod procs;
pub mod report;

use std::path::PathBuf;

/// `%USERPROFILE%\RigPulse`. Not under AppData on purpose: packaged (MSIX) apps get AppData writes
/// redirected into their private storage, which would split the collector and UI onto different folders.
/// Created on first use; worked out once per run.
pub fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let dir = base.join("RigPulse");
        let _ = std::fs::create_dir_all(&dir);
        dir
    })
    .clone()
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// What works on this PC, written by the collector at start (`caps.json`) so the UI can explain gaps.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Caps {
    pub checked_ms: i64,
    /// Frame-time capture (ETW) works. Needs membership of "Performance Log Users" or admin.
    pub fps_ok: bool,
    pub fps_error: String,
    /// "nvml" (NVIDIA: usage, temp, clocks, power, throttling), "pdh" (any GPU: usage only) or "none".
    pub gpu_source: String,
    pub gpu_name: String,
    /// CPU package power counter found (Intel RAPL / AMD via Windows Energy Meter).
    pub cpu_power: bool,
}

impl Caps {
    pub fn path() -> PathBuf {
        data_dir().join("caps.json")
    }
    pub fn load() -> Option<Caps> {
        serde_json::from_str(std::fs::read_to_string(Self::path()).ok()?.trim_start_matches('\u{feff}')).ok()
    }
    pub fn save(&self) {
        let _ = std::fs::write(Self::path(), serde_json::to_string_pretty(self).unwrap_or_default());
    }
}

/// SID of the built-in "Performance Log Users" group (same on every Windows language).
pub const PERF_LOG_USERS_SID: &str = "S-1-5-32-559";

/// A display adapter from the registry.
pub struct GpuAdapter {
    pub name: String,
    pub vram_bytes: u64,
    pub driver: String,
}

/// The PC's display adapters, leaving out virtual, remote and basic (fallback) ones.
pub fn gpu_adapters() -> Vec<GpuAdapter> {
    let Ok(class) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey("SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}")
    else {
        return Vec::new();
    };
    let mut out: Vec<GpuAdapter> = Vec::new();
    for k in class.enum_keys().flatten() {
        let Ok(sub) = class.open_subkey(&k) else { continue };
        let Ok(name) = sub.get_value::<String, _>("DriverDesc") else { continue };
        if ["Virtual", "Basic Display", "Basic Render", "Remote", "Hyper-V", "Parsec", "Meta"].iter().any(|x| name.contains(x)) || out.iter().any(|g| g.name == name) {
            continue;
        }
        let vram_bytes = sub
            .get_raw_value("HardwareInformation.qwMemorySize")
            .ok()
            .map(|v| v.bytes.iter().take(8).enumerate().fold(0u64, |a, (i, b)| a | (*b as u64) << (8 * i)))
            .or_else(|| sub.get_value::<u32, _>("HardwareInformation.MemorySize").ok().map(u64::from))
            .unwrap_or(0);
        out.push(GpuAdapter { name, vram_bytes, driver: sub.get_value("DriverVersion").unwrap_or_default() });
    }
    out
}

/// Best display name for the main GPU: prefers a discrete card over integrated/virtual adapters.
pub fn gpu_name() -> String {
    pick_gpu(&gpu_adapters().into_iter().map(|g| g.name).collect::<Vec<_>>())
}

/// The discrete card from a list of adapter names. Ranked by name because integrated GPUs also carry "Radeon" or
/// "Arc" in their names, and report large shared memory, so neither "contains AMD" nor memory size tells them apart.
pub fn pick_gpu(names: &[String]) -> String {
    let rank = |n: &String| {
        let n = n.to_ascii_lowercase();
        if n.contains("nvidia") {
            0
        } else if ["radeon rx", "radeon pro", "arc(tm) a", "arc(tm) b", "arc a", "arc b"].iter().any(|x| n.contains(x)) {
            1
        } else {
            2
        }
    };
    names.iter().min_by_key(|n| rank(n)).cloned().unwrap_or_default()
}

/// CPU model name from the registry, e.g. "Intel(R) Core(TM) Ultra 9 275HX".
pub fn cpu_name() -> String {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0")
        .and_then(|k| k.get_value::<String, _>("ProcessorNameString"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Physical memory right now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Memory {
    /// Memory in use, % (as Task Manager shows it).
    pub load_pct: f64,
    pub used_gb: f64,
    pub total_gb: f64,
}

pub fn memory() -> Option<Memory> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    let gb = (1u64 << 30) as f64;
    Some(Memory { load_pct: m.dwMemoryLoad as f64, used_gb: (m.ullTotalPhys - m.ullAvailPhys) as f64 / gb, total_gb: m.ullTotalPhys as f64 / gb })
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// NVML throttle-reason bits the report reads (the data guide lists all of them).
pub mod gpu_reason {
    pub const SW_POWER_CAP: u64 = 0x4;
    pub const HW_SLOWDOWN: u64 = 0x8;
    pub const SW_THERMAL: u64 = 0x20;
    pub const HW_THERMAL: u64 = 0x40;
    pub const THERMAL_ANY: u64 = HW_SLOWDOWN | SW_THERMAL | HW_THERMAL;
}

#[cfg(test)]
mod tests {
    use super::pick_gpu;

    fn pick(names: &[&str]) -> String {
        pick_gpu(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn discrete_gpu_wins_over_integrated() {
        // This PC (registry order): Intel iGPU first, NVIDIA second.
        assert_eq!(pick(&["Intel(R) Graphics", "NVIDIA GeForce RTX 5070 Ti Laptop GPU"]), "NVIDIA GeForce RTX 5070 Ti Laptop GPU");
        // Intel Arc iGPU (Core Ultra H) vs NVIDIA; AMD iGPU vs Radeon RX; AMD iGPU vs NVIDIA.
        assert_eq!(pick(&["Intel(R) Arc(TM) Graphics", "NVIDIA GeForce RTX 4060 Laptop GPU"]), "NVIDIA GeForce RTX 4060 Laptop GPU");
        assert_eq!(pick(&["AMD Radeon(TM) Graphics", "AMD Radeon RX 7600M XT"]), "AMD Radeon RX 7600M XT");
        assert_eq!(pick(&["AMD Radeon 780M Graphics", "NVIDIA GeForce RTX 4070"]), "NVIDIA GeForce RTX 4070");
        assert_eq!(pick(&["Intel(R) UHD Graphics", "Intel(R) Arc(TM) A770 Graphics"]), "Intel(R) Arc(TM) A770 Graphics");
        // Only an integrated GPU: still named.
        assert_eq!(pick(&["Intel(R) Arc(TM) Graphics"]), "Intel(R) Arc(TM) Graphics");
        assert_eq!(pick(&[]), "");
    }
}
