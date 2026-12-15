//! Once-a-second ICMP pings to the router (local link) and 1.1.1.1 (internet), on their own thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::*;

#[derive(Clone, Copy, Default)]
pub struct PingState {
    pub gw: Option<f64>,
    pub net: Option<f64>,
}

pub struct Pinger {
    pub latest: Arc<Mutex<PingState>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

pub(crate) const INTERNET: u32 = u32::from_ne_bytes([1, 1, 1, 1]);

pub(crate) fn gateway() -> Option<u32> {
    let mut row = MIB_IPFORWARDROW::default();
    let st = unsafe { GetBestRoute(INTERNET, Some(0), &mut row) };
    (st == 0 && row.dwForwardNextHop != 0).then_some(row.dwForwardNextHop)
}

pub(crate) fn ping_once(icmp: windows::Win32::Foundation::HANDLE, addr: u32, timeout_ms: u32) -> Option<f64> {
    let data = [0u8; 32];
    let mut reply = vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + data.len() + 8];
    let n = unsafe {
        IcmpSendEcho(
            icmp,
            addr,
            data.as_ptr() as *const _,
            data.len() as u16,
            None,
            reply.as_mut_ptr() as *mut _,
            reply.len() as u32,
            timeout_ms,
        )
    };
    if n == 0 {
        return None;
    }
    let r = unsafe { &*(reply.as_ptr() as *const ICMP_ECHO_REPLY) };
    (r.Status == 0).then(|| r.RoundTripTime.max(1) as f64)
}

impl Pinger {
    pub fn start() -> Self {
        let latest = Arc::new(Mutex::new(PingState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (l, s) = (latest.clone(), stop.clone());
        let handle = std::thread::Builder::new()
            .name("ping".into())
            .spawn(move || {
                let Ok(icmp) = (unsafe { IcmpCreateFile() }) else { return };
                let mut gw = gateway();
                let mut last_gw_lookup = Instant::now();
                while !s.load(Ordering::Relaxed) {
                    let t0 = Instant::now();
                    if gw.is_none() || last_gw_lookup.elapsed() > Duration::from_secs(30) {
                        gw = gateway();
                        last_gw_lookup = Instant::now();
                    }
                    let g = gw.and_then(|a| ping_once(icmp, a, 800));
                    let n = ping_once(icmp, INTERNET, 800);
                    if let Ok(mut st) = l.lock() {
                        *st = PingState { gw: g, net: n };
                    }
                    let spent = t0.elapsed();
                    if spent < Duration::from_secs(1) {
                        std::thread::sleep(Duration::from_secs(1) - spent);
                    }
                }
                unsafe {
                    let _ = IcmpCloseHandle(icmp);
                }
            })
            .ok();
        Self { latest, stop, handle }
    }

    pub fn read(&self) -> PingState {
        self.latest.lock().map(|s| *s).unwrap_or_default()
    }
}

impl Drop for Pinger {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
