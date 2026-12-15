//! NVIDIA GPU readings through NVML (`nvml.dll`, loaded at run time; missing on PCs without an NVIDIA driver).
//! Shared by the collector and the window's Performance page.

use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor, TemperatureThreshold};
use nvml_wrapper::Nvml;

pub struct Nvidia(Nvml);

/// One reading of the first NVIDIA GPU. `None` = not reported by this card or driver.
#[derive(Clone, Copy, Debug, Default)]
pub struct NvReading {
    /// GPU load, %.
    pub util: Option<f64>,
    /// Memory-controller load, %.
    pub mem_util: Option<f64>,
    pub temp: Option<f64>,
    /// Temperature at which the GPU starts slowing itself down.
    pub slowdown: Option<f64>,
    /// Graphics clock, MHz.
    pub mhz: Option<f64>,
    /// Board power, W.
    pub watts: Option<f64>,
    /// Throttle-reason bits (see `gpu_reason`).
    pub reasons: Option<i64>,
    pub vram_used_gb: Option<f64>,
    pub vram_total_gb: Option<f64>,
}

impl Nvidia {
    /// The first NVIDIA GPU, if NVML loads and finds one.
    pub fn open() -> Option<Self> {
        let nvml = Nvml::init().ok()?;
        nvml.device_by_index(0).ok()?;
        Some(Nvidia(nvml))
    }

    pub fn name(&self) -> String {
        self.0.device_by_index(0).and_then(|d| d.name()).unwrap_or_default()
    }

    pub fn read(&self) -> NvReading {
        let Ok(d) = self.0.device_by_index(0) else { return NvReading::default() };
        let gb = (1u64 << 30) as f64;
        let util = d.utilization_rates().ok();
        let mem = d.memory_info().ok();
        NvReading {
            util: util.as_ref().map(|u| u.gpu as f64),
            mem_util: util.as_ref().map(|u| u.memory as f64),
            temp: d.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f64),
            slowdown: d.temperature_threshold(TemperatureThreshold::Slowdown).ok().map(|t| t as f64),
            mhz: d.clock_info(Clock::Graphics).ok().map(|c| c as f64),
            watts: d.power_usage().ok().map(|mw| mw as f64 / 1000.0),
            reasons: d.current_throttle_reasons().ok().map(|r| r.bits() as i64),
            vram_used_gb: mem.as_ref().map(|m| m.used as f64 / gb),
            vram_total_gb: mem.as_ref().map(|m| m.total as f64 / gb),
        }
    }
}
