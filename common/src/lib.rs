//! Shared code for the RigPulse collector and UI: paths, config, database and analysis.

pub mod config;
pub mod db;
pub mod hist;
pub mod library;
pub mod report;
pub mod sysmon;

use std::path::PathBuf;

/// `%USERPROFILE%\RigPulse`. Not under AppData on purpose: packaged (MSIX) apps get AppData writes
/// redirected into their private storage, which would split the collector and UI onto different folders.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("RigPulse");
    let _ = std::fs::create_dir_all(&dir);
    dir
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

/// Best display name for the main GPU: prefers a discrete card over integrated/virtual adapters.
pub fn gpu_name() -> String {
    let Ok(class) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey("SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}")
    else {
        return String::new();
    };
    let names: Vec<String> = class
        .enum_keys()
        .flatten()
        .filter_map(|k| class.open_subkey(k).ok()?.get_value::<String, _>("DriverDesc").ok())
        .filter(|n| !["Virtual", "Basic Display", "Basic Render", "Remote", "Hyper-V", "Parsec", "Meta"].iter().any(|x| n.contains(x)))
        .collect();
    pick_gpu(&names)
}

/// The discrete card from a list of adapter names. Ranked by name because integrated GPUs also carry "Radeon" or
/// "Arc" in their names, and report large shared memory, so neither "contains AMD" nor memory size tells them apart.
fn pick_gpu(names: &[String]) -> String {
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

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// NVML throttle-reason bits we explain to the user.
pub mod gpu_reason {
    pub const IDLE: u64 = 0x1;
    pub const SW_POWER_CAP: u64 = 0x4;
    pub const HW_SLOWDOWN: u64 = 0x8;
    pub const SW_THERMAL: u64 = 0x20;
    pub const HW_THERMAL: u64 = 0x40;
    pub const HW_POWER_BRAKE: u64 = 0x80;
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
