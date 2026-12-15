//! Frame times from ETW: DXGI Present events (the same source PresentMon uses). Needs admin or membership of the
//! built-in "Performance Log Users" group (the window's Allow FPS capture button adds it).

use ferrisetw::provider::Provider;
use ferrisetw::trace::UserTrace;
use ferrisetw::{EventRecord, SchemaLocator};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const DXGI: &str = "CA11C036-0102-4A2D-A6AD-F03CFED5D3C9";
const PRESENT_START: u16 = 42;
const PRESENT_MPO_START: u16 = 55;

pub struct FrameTrace {
    trace: Option<UserTrace>,
    stamps: Arc<Mutex<Vec<i64>>>,
    /// QPC ticks per second. ferrisetw asks ETW for QPC timestamps, whose rate differs between PCs.
    ticks_per_s: f64,
}

/// Milliseconds for a span of `ticks` at `ticks_per_s`.
pub fn ticks_to_ms(ticks: i64, ticks_per_s: f64) -> f64 {
    ticks as f64 * 1000.0 / ticks_per_s
}

fn qpc_frequency() -> f64 {
    let mut f = 0i64;
    let ok = unsafe { windows::Win32::System::Performance::QueryPerformanceFrequency(&mut f) }.is_ok();
    if ok && f > 0 {
        f as f64
    } else {
        10_000_000.0
    }
}

impl FrameTrace {
    /// Starts a trace that records present timestamps (QPC ticks) for `pid` only.
    pub fn start(pid: u32) -> Result<Self, String> {
        stop_stale();
        let stamps = Arc::new(Mutex::new(Vec::with_capacity(1024)));
        let target = Arc::new(AtomicU32::new(pid));
        let sink = stamps.clone();
        let provider = Provider::by_guid(DXGI)
            .add_callback(move |r: &EventRecord, _: &SchemaLocator| {
                let id = r.event_id();
                if (id == PRESENT_START || id == PRESENT_MPO_START) && r.process_id() == target.load(Ordering::Relaxed) {
                    if let Ok(mut v) = sink.lock() {
                        v.push(r.raw_timestamp());
                    }
                }
            })
            .build();
        let name = TRACE_NAME.to_string();
        let trace = UserTrace::new()
            .named(name)
            .enable(provider)
            .start_and_process()
            .map_err(|e| format!("{e:?}"))?;
        Ok(Self { trace: Some(trace), stamps, ticks_per_s: qpc_frequency() })
    }

    /// Milliseconds between two timestamps from `drain`.
    pub fn ms_between(&self, earlier: i64, later: i64) -> f64 {
        ticks_to_ms(later - earlier, self.ticks_per_s)
    }

    /// Takes all timestamps recorded since the last call.
    pub fn drain(&self) -> Vec<i64> {
        self.stamps.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
    }
}

impl Drop for FrameTrace {
    fn drop(&mut self) {
        if let Some(t) = self.trace.take() {
            let _ = t.stop();
        }
    }
}

/// One trace at a time, always under this name.
const TRACE_NAME: &str = "RigPulse-Frames";

/// Stops a trace left behind by a crashed collector (ETW sessions outlive their process).
fn stop_stale() {
    use windows::core::HSTRING;
    use windows::Win32::System::Diagnostics::Etw::{ControlTraceW, CONTROLTRACE_HANDLE, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_PROPERTIES};
    // Properties struct followed by room for the logger and log-file names.
    let size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() + 2 * 1024 * 2;
    let mut buf = vec![0u64; size.div_ceil(8)];
    let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
    unsafe {
        (*props).Wnode.BufferSize = size as u32;
        (*props).LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        (*props).LogFileNameOffset = (std::mem::size_of::<EVENT_TRACE_PROPERTIES>() + 1024 * 2) as u32;
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), &HSTRING::from(TRACE_NAME), props, EVENT_TRACE_CONTROL_STOP);
    }
}

#[cfg(test)]
mod tests {
    use super::ticks_to_ms;

    #[test]
    fn frame_time_follows_the_clock_rate() {
        // 6.944 ms (144 FPS) as 10 MHz ticks and as 3.579545 MHz (ACPI PM timer) ticks.
        assert!((ticks_to_ms(69_444, 10_000_000.0) - 6.9444).abs() < 1e-3);
        assert!((ticks_to_ms(24_858, 3_579_545.0) - 6.9444).abs() < 1e-3);
    }
}
