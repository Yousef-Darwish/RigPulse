//! Wi-Fi auto-reset add-on (Add-ons page, off by default).
//!
//! While it is on, the router is pinged about four times a second (1.1.1.1 too when the router doesn't answer).
//! When nothing comes back from either for 1.5 s, the Wi-Fi radio is switched off and on again, the same as the
//! Wi-Fi switch in Windows Settings. That clears the "connected but nothing arrives" state, which a plain
//! reconnect may not. If Windows refuses the radio switch, Wi-Fi is disconnected and reconnected instead.
//! Both need normal user rights only.
//! Safety: it acts only after the network has answered at least once, waits 30 s between resets, and stops
//! after 3 resets in a row that bring nothing back, until the network answers again.

use crate::ping::{gateway, ping_once, INTERNET};
use rigpulse_common::config::{Config, Watched};
use std::time::{Duration, Instant};
use windows::core::{GUID, PCWSTR};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::IcmpCreateFile;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

const SILENCE: Duration = Duration::from_millis(1500);
const COOLDOWN: Duration = Duration::from_secs(30);
const MAX_IN_A_ROW: u32 = 3;
const PROBE_TIMEOUT_MS: u32 = 400;

/// Starts the watchdog thread. `log` writes to agent.log.
pub fn start(log: fn(&str)) {
    let _ = std::thread::Builder::new().name("wifi-reset".into()).spawn(move || {
        let Ok(icmp) = (unsafe { IcmpCreateFile() }) else { return };
        let mut cfg = Watched::new(rigpulse_common::config_path(), Config::load);
        let (mut gw, mut gw_at): (Option<u32>, Option<Instant>) = (None, None);
        let probe = move || {
            if gw.is_none() || gw_at.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
                gw = gateway();
                gw_at = Some(Instant::now());
            }
            gw.and_then(|a| ping_once(icmp, a, PROBE_TIMEOUT_MS)).is_some() || ping_once(icmp, INTERNET, PROBE_TIMEOUT_MS).is_some()
        };
        let enabled = move || {
            cfg.refresh(Config::load);
            cfg.value.addons.wifi_reset
        };
        run(log, record_reset, enabled, probe)
    });
}

/// The watchdog loop. `enabled` (the add-on setting) and `probe` (did anything answer?) are asked every round;
/// tests pass their own. `on_reset` gets the network name after each reset.
fn run(log: fn(&str), on_reset: fn(&str), mut enabled: impl FnMut() -> bool, mut probe: impl FnMut() -> bool) {
    // The radio switch is a WinRT API.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut last_reply: Option<Instant> = None;
    let mut last_reset: Option<Instant> = None;
    let mut in_a_row = 0u32;
    // The Wi-Fi network in use, remembered while it works, so it can be rejoined if the link dropped.
    let mut known: Option<(GUID, Vec<u16>)> = None;
    let mut known_at: Option<Instant> = None;
    loop {
        if !enabled() {
            last_reply = None;
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        let ok = probe();
        let now = Instant::now();
        if ok {
            last_reply = Some(now);
            in_a_row = 0;
            if known_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
                known = connected_wifi().or(known);
                known_at = Some(now);
            }
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        let silent = last_reply.is_some_and(|t| now - t > SILENCE);
        let cooled = last_reset.is_none_or(|t| now - t > COOLDOWN);
        if silent && cooled && in_a_row < MAX_IN_A_ROW {
            last_reset = Some(now);
            // Only when Wi-Fi is (or was) the connection in use: on a cable there is nothing to reset.
            match connected_wifi().or_else(|| known.clone()) {
                Some((guid, profile)) => {
                    in_a_row += 1;
                    let name = String::from_utf16_lossy(&profile[..profile.len().saturating_sub(1)]);
                    let quiet = (now - last_reply.unwrap()).as_secs_f64();
                    match toggle_radio() {
                        Ok(()) => log(&format!("wifi reset: no reply for {quiet:.1}s, turned Wi-Fi off and on")),
                        Err(e) => {
                            log(&format!("wifi reset: radio switch unavailable ({e}), reconnecting to \"{name}\" instead"));
                            if let Err(e) = reconnect(&guid, &profile) {
                                log(&format!("wifi reset failed: {e}"));
                            }
                        }
                    }
                    // Windows rejoins its usual network after the radio comes back; make sure it rejoins this one.
                    let t = Instant::now();
                    while connected_wifi().is_none() && t.elapsed() < Duration::from_secs(10) {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    if connected_wifi().is_none() {
                        let _ = reconnect(&guid, &profile);
                    }
                    on_reset(&name);
                }
                None => log("wifi reset skipped: no Wi-Fi connection in use"),
            }
        }
        // A dead link can fail pings instantly; don't spin.
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Switches the Wi-Fi radio off and on, like the Wi-Fi switch in Windows Settings.
fn toggle_radio() -> Result<(), String> {
    let e = |e: windows::core::Error| e.message();
    if Radio::RequestAccessAsync().and_then(|a| a.join()).map_err(e)? != RadioAccessStatus::Allowed {
        return Err("access denied".into());
    }
    let radios = Radio::GetRadiosAsync().and_then(|a| a.join()).map_err(e)?;
    let wifi = (0..radios.Size().map_err(e)?)
        .filter_map(|i| radios.GetAt(i).ok())
        .find(|r| r.Kind().is_ok_and(|k| k == RadioKind::WiFi))
        .ok_or("no Wi-Fi radio")?;
    let set = |state| -> Result<(), String> {
        match wifi.SetStateAsync(state).and_then(|a| a.join()).map_err(e)? {
            RadioAccessStatus::Allowed => Ok(()),
            s => Err(format!("switch refused ({})", s.0)),
        }
    };
    set(RadioState::Off)?;
    std::thread::sleep(Duration::from_secs(1));
    set(RadioState::On)
}

/// Appends "<ms> <network>" to wifi-resets.log in the data folder, for the Add-ons page.
fn record_reset(network: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(rigpulse_common::data_dir().join("wifi-resets.log")) {
        let _ = writeln!(f, "{} {network}", rigpulse_common::now_ms());
    }
}

struct Wlan(HANDLE);

impl Wlan {
    fn open() -> Option<Self> {
        let (mut ver, mut h) = (0u32, HANDLE::default());
        (unsafe { WlanOpenHandle(2, None, &mut ver, &mut h) } == 0).then_some(Wlan(h))
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.0, None);
        }
    }
}

/// The connected Wi-Fi interface and its profile name (null-terminated UTF-16), if any.
fn connected_wifi() -> Option<(GUID, Vec<u16>)> {
    let w = Wlan::open()?;
    unsafe {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(w.0, None, &mut list) != 0 || list.is_null() {
            return None;
        }
        let l = &*list;
        let ifaces = std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize);
        let mut out = None;
        for i in ifaces.iter().filter(|i| i.isState == wlan_interface_state_connected) {
            let (mut size, mut data) = (0u32, std::ptr::null_mut());
            if WlanQueryInterface(w.0, &i.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) != 0 {
                continue;
            }
            let conn = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
            let len = conn.strProfileName.iter().position(|&c| c == 0).unwrap_or(conn.strProfileName.len());
            let mut profile = conn.strProfileName[..len].to_vec();
            profile.push(0);
            WlanFreeMemory(data as *const _);
            if len > 0 {
                out = Some((i.InterfaceGuid, profile));
                break;
            }
        }
        WlanFreeMemory(list as *const _);
        out
    }
}

/// Disconnects the interface and connects it again with the saved profile.
fn reconnect(guid: &GUID, profile: &[u16]) -> Result<(), String> {
    let w = Wlan::open().ok_or("WLAN service unavailable")?;
    unsafe {
        let _ = WlanDisconnect(w.0, guid, None);
        std::thread::sleep(Duration::from_millis(300));
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(profile.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_any,
            dwFlags: 0,
        };
        match WlanConnect(w.0, guid, &params, None) {
            0 => Ok(()),
            e => Err(format!("WlanConnect error {e}")),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::ping::{gateway, ping_once, INTERNET};

    fn online() -> bool {
        let Ok(icmp) = (unsafe { IcmpCreateFile() }) else { return false };
        gateway().and_then(|a| ping_once(icmp, a, 400)).is_some() || ping_once(icmp, INTERNET, 400).is_some()
    }

    /// Live test: drops this PC's Wi-Fi on purpose and checks the watchdog reconnects it.
    /// Run by hand only: `cargo test -p rigpulse-agent wifi_drop -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn wifi_drop_is_detected_and_reconnected() {
        let (guid, profile) = connected_wifi().expect("needs a connected Wi-Fi network");
        assert!(online(), "needs a working connection to start");
        static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        std::thread::spawn(|| run(|m| println!("[watchdog at {:?}] {m}", T0.get().map(|t| t.elapsed())), |_| {}, || true, online));
        std::thread::sleep(Duration::from_secs(3)); // let it see replies first

        let w = Wlan::open().unwrap();
        let t0 = *T0.get_or_init(Instant::now);
        unsafe { WlanDisconnect(w.0, &guid, None) };
        drop(w);
        println!("Wi-Fi disconnected by the test");

        let mut gone_at = None;
        let mut back_at = None;
        let mut wifi_down_at = None;
        let mut wifi_up_at = None;
        while t0.elapsed() < Duration::from_secs(45) {
            let joined = connected_wifi().is_some();
            if !joined && wifi_down_at.is_none() {
                wifi_down_at = Some(t0.elapsed());
            }
            if joined && wifi_down_at.is_some() && wifi_up_at.is_none() {
                wifi_up_at = Some(t0.elapsed());
            }
            let up = joined && online();
            if !up && gone_at.is_none() {
                gone_at = Some(t0.elapsed());
            }
            if up && gone_at.is_some() {
                back_at = Some(t0.elapsed());
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if back_at.is_none() {
            // Safety net: never leave the PC offline.
            let _ = reconnect(&guid, &profile);
        }
        println!("Wi-Fi not joined from {wifi_down_at:?}, joined again at {wifi_up_at:?}");
        println!("offline seen after {gone_at:?}, back online after {back_at:?}");
        assert!(back_at.is_some(), "the watchdog did not bring Wi-Fi back within 45 s");
    }

    /// Live test of the usual failure: Wi-Fi still shows connected but nothing arrives. The watchdog's probe is
    /// told "no reply" (Wi-Fi itself stays up), so it must switch the radio off and on, after which the real
    /// connection must work again. Run by hand: `cargo test -p rigpulse-agent silent -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn silent_but_connected_wifi_is_toggled() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        static SILENT: AtomicBool = AtomicBool::new(false);
        static RESET: AtomicBool = AtomicBool::new(false);
        static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let (guid, profile) = connected_wifi().expect("needs a connected Wi-Fi network");
        assert!(online(), "needs a working connection to start");
        std::thread::spawn(|| {
            run(
                |m| println!("[watchdog at {:?}] {m}", T0.get().map(|t| t.elapsed())),
                |_| RESET.store(true, SeqCst),
                || true,
                || !SILENT.load(SeqCst) && online(),
            )
        });
        std::thread::sleep(Duration::from_secs(3));
        let t0 = *T0.get_or_init(Instant::now);
        SILENT.store(true, SeqCst);
        println!("probe now reports no replies; Wi-Fi still joined: {}", connected_wifi().is_some());

        let (mut radio_off_at, mut back_at) = (None, None);
        while t0.elapsed() < Duration::from_secs(45) {
            if connected_wifi().is_none() && radio_off_at.is_none() {
                radio_off_at = Some(t0.elapsed());
                SILENT.store(false, SeqCst); // the "stuck" state is gone once the radio is off
            }
            if radio_off_at.is_some() && RESET.load(SeqCst) && connected_wifi().is_some() && online() {
                back_at = Some(t0.elapsed());
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        SILENT.store(false, SeqCst);
        if back_at.is_none() && connected_wifi().is_none() {
            let _ = reconnect(&guid, &profile); // never leave the PC offline
        }
        println!("Wi-Fi dropped by the watchdog at {radio_off_at:?}, working again at {back_at:?}");
        assert!(back_at.is_some(), "Wi-Fi was not switched off and back on within 45 s");
    }
}
