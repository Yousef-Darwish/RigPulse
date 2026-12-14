//! What this PC is: CPU, memory sticks, GPUs, screens, mice, keyboards, controllers, drives, network and power.
//! Read once (on a background thread) from Windows APIs, the registry and the SMBIOS table. No admin rights,
//! drivers or network access. Anything Windows doesn't report is left out rather than guessed.

use std::mem::size_of;
use windows::core::{HSTRING, PCWSTR};

#[derive(Clone, Default)]
pub struct SystemInfo {
    pub pc_model: String,
    pub os: String,
    pub cpu: String,
    pub cores: u32,
    pub p_cores: u32,
    pub e_cores: u32,
    pub threads: u32,
    pub cpu_base_mhz: u32,
    pub ram_gb: f64,
    pub ram_sticks: Vec<RamStick>,
    pub ram_slots: u32,
    pub gpus: Vec<Gpu>,
    pub displays: Vec<Display>,
    pub mice: Vec<InputDevice>,
    pub keyboards: Vec<InputDevice>,
    pub controllers: Vec<InputDevice>,
    pub drives: Vec<Drive>,
    pub network: Vec<NetAdapter>,
    pub wifi: Option<Wifi>,
    pub power: Option<Power>,
}

#[derive(Clone, Default)]
pub struct RamStick {
    pub size_gb: f64,
    pub speed_mts: u32,
    pub maker: String,
    pub part: String,
    pub slot: String,
}

#[derive(Clone, Default)]
pub struct Gpu {
    pub name: String,
    pub vram_gb: f64,
    pub driver: String,
}

#[derive(Clone, Default)]
pub struct Display {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub hz: f64,
    /// Highest refresh rate Windows offers at the current resolution.
    pub max_hz: u32,
    pub bits: u32,
    pub primary: bool,
    pub internal: bool,
}

#[derive(Clone, Default)]
pub struct InputDevice {
    pub name: String,
    /// "VID:PID" in hex, empty for built-in (non-USB) devices.
    pub id: String,
}

#[derive(Clone, Default)]
pub struct Drive {
    pub letter: String,
    pub total_gb: f64,
    pub free_gb: f64,
}

#[derive(Clone, Default)]
pub struct NetAdapter {
    pub name: String,
    pub kind: &'static str,
    pub link_mbps: u64,
}

#[derive(Clone, Default)]
pub struct Wifi {
    pub ssid: String,
    pub signal_pct: u32,
    pub channel: u32,
    pub band: &'static str,
    pub standard: &'static str,
}

#[derive(Clone, Default)]
pub struct Power {
    pub on_ac: bool,
    pub battery_pct: Option<u8>,
}

impl SystemInfo {
    pub fn detect() -> Self {
        let mut s = SystemInfo { os: os_name(), cpu: rigpulse_common::cpu_name(), cpu_base_mhz: cpu_base_mhz(), ..Default::default() };
        cpu_cores(&mut s);
        s.ram_gb = total_ram_gb();
        smbios(&mut s);
        s.gpus = gpus();
        s.displays = displays();
        input_devices(&mut s);
        s.drives = drives();
        s.network = network();
        s.wifi = wifi();
        s.power = power();
        s
    }

    /// Refresh rate of the main screen, the FPS a game should reach to look fully smooth.
    pub fn main_hz(&self) -> Option<f64> {
        self.displays.iter().find(|d| d.primary).or(self.displays.first()).map(|d| d.hz).filter(|h| *h > 0.0)
    }
}

/// Drops trademark marks and model codes in brackets: "Killer(R) Wi-Fi 6E AX1675i ... (211NGW)" reads cleaner.
pub fn tidy_name(s: &str) -> String {
    let mut out = s.replace("(R)", "").replace("(r)", "").replace("(TM)", "").replace("(tm)", "").replace("®", "").replace("™", "");
    if out.trim_end().ends_with(')') {
        if let Some(i) = out.rfind(" (") {
            let inner = &out[i + 2..out.trim_end().len() - 1];
            if !inner.contains(' ') && inner.chars().any(|c| c.is_ascii_digit()) {
                out.truncate(i);
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn wide_str(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]).trim().to_string()
}

fn hklm(path: &str) -> Option<winreg::RegKey> {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(path).ok()
}

// ---------- Windows and CPU ----------

fn os_name() -> String {
    let Some(k) = hklm("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion") else { return String::new() };
    let name: String = k.get_value("ProductName").unwrap_or_default();
    let version: String = k.get_value("DisplayVersion").unwrap_or_default();
    let build: String = k.get_value("CurrentBuild").unwrap_or_default();
    let ubr: u32 = k.get_value("UBR").unwrap_or_default();
    // Windows 11 still writes "Windows 10" in ProductName; the build number tells them apart.
    let name = if build.parse::<u32>().unwrap_or(0) >= 22000 { name.replace("Windows 10", "Windows 11") } else { name };
    format!("{name} {version} (build {build}.{ubr})").trim().to_string()
}

fn cpu_base_mhz() -> u32 {
    hklm("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0").and_then(|k| k.get_value::<u32, _>("~MHz").ok()).unwrap_or(0)
}

/// Cores, threads, and performance vs efficient cores (hybrid Intel CPUs report two efficiency classes).
fn cpu_cores(s: &mut SystemInfo) {
    use windows::Win32::System::SystemInformation::*;
    unsafe {
        let mut len = 0u32;
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len);
        if len == 0 {
            return;
        }
        let mut buf = vec![0u8; len as usize];
        if GetLogicalProcessorInformationEx(RelationProcessorCore, Some(buf.as_mut_ptr() as *mut _), &mut len).is_err() {
            return;
        }
        let mut classes = Vec::new();
        let mut off = 0usize;
        while off < len as usize {
            let info = &*(buf.as_ptr().add(off) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX);
            let p = &info.Anonymous.Processor;
            classes.push(p.EfficiencyClass);
            s.threads += p.GroupMask[0].Mask.count_ones();
            off += info.Size as usize;
        }
        s.cores = classes.len() as u32;
        let top = classes.iter().copied().max().unwrap_or(0);
        if classes.iter().any(|c| *c != top) {
            s.p_cores = classes.iter().filter(|c| **c == top).count() as u32;
            s.e_cores = s.cores - s.p_cores;
        }
    }
}

fn total_ram_gb() -> f64 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.map(|_| m.ullTotalPhys as f64 / 1_073_741_824.0).unwrap_or(0.0)
}

// ---------- SMBIOS: PC model and memory sticks ----------

fn smbios(s: &mut SystemInfo) {
    use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
    let data = unsafe {
        let len = GetSystemFirmwareTable(RSMB, 0, None);
        if len == 0 {
            return;
        }
        let mut buf = vec![0u8; len as usize];
        GetSystemFirmwareTable(RSMB, 0, Some(&mut buf));
        buf
    };
    // RawSMBIOSData: 8-byte header, then the structure table.
    apply_smbios(&data[8.min(data.len())..], s);
}

fn apply_smbios(table: &[u8], s: &mut SystemInfo) {
    for (kind, fmt, strings) in smbios_structs(table) {
        let get = |i: usize| fmt.get(i).copied().unwrap_or(0);
        let word = |i: usize| u16::from_le_bytes([get(i), get(i + 1)]);
        let text = |i: usize| {
            let n = get(i) as usize;
            if n == 0 { String::new() } else { strings.get(n - 1).cloned().unwrap_or_default() }
        };
        match kind {
            1 => {
                let (maker, model) = (text(4), text(5));
                if !is_placeholder(&model) {
                    s.pc_model = format!("{} {}", if is_placeholder(&maker) { "" } else { &maker }, model).trim().to_string();
                }
            }
            17 => {
                s.ram_slots += 1;
                let size = word(0x0C);
                let mb = match size {
                    0 | 0xFFFF => continue,
                    0x7FFF => u32::from_le_bytes([get(0x1C), get(0x1D), get(0x1E), get(0x1F)]) as f64,
                    v if v & 0x8000 != 0 => (v & 0x7FFF) as f64 / 1024.0,
                    v => v as f64,
                };
                let configured = if fmt.len() > 0x21 { word(0x20) } else { 0 };
                s.ram_sticks.push(RamStick {
                    size_gb: mb / 1024.0,
                    speed_mts: if configured != 0 { configured } else { word(0x15) } as u32,
                    maker: clean(text(0x17)),
                    part: clean(text(0x1A)),
                    slot: text(0x10),
                });
            }
            _ => {}
        }
    }
}

/// Splits the SMBIOS table into (type, formatted area, strings).
fn smbios_structs(t: &[u8]) -> Vec<(u8, &[u8], Vec<String>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= t.len() {
        let (kind, len) = (t[i], t[i + 1] as usize);
        if len < 4 || i + len > t.len() {
            break;
        }
        let fmt = &t[i..i + len];
        let mut j = i + len;
        let mut strings = Vec::new();
        // Strings, each null-terminated, ending with an extra null.
        while j < t.len() && t[j] != 0 {
            let end = t[j..].iter().position(|&b| b == 0).map_or(t.len(), |p| j + p);
            strings.push(String::from_utf8_lossy(&t[j..end]).trim().to_string());
            j = end + 1;
        }
        j = if strings.is_empty() { j + 2 } else { j + 1 };
        out.push((kind, fmt, strings));
        if kind == 127 {
            break;
        }
        i = j;
    }
    out
}

fn is_placeholder(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    l.is_empty() || l.contains("to be filled") || l.contains("system product") || l.contains("default string") || l == "none"
}

fn clean(s: String) -> String {
    if is_placeholder(&s) || s.chars().all(|c| c == '0' || c == ' ') { String::new() } else { s }
}

// ---------- GPUs ----------

fn gpus() -> Vec<Gpu> {
    let Some(class) = hklm("SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}") else { return Vec::new() };
    let mut out: Vec<Gpu> = Vec::new();
    for k in class.enum_keys().flatten() {
        let Ok(sub) = class.open_subkey(&k) else { continue };
        let Ok(name) = sub.get_value::<String, _>("DriverDesc") else { continue };
        if ["Virtual", "Basic Display", "Basic Render", "Remote", "Hyper-V", "Parsec", "Meta"].iter().any(|x| name.contains(x)) {
            continue;
        }
        let vram = sub
            .get_raw_value("HardwareInformation.qwMemorySize")
            .ok()
            .map(|v| v.bytes.iter().take(8).enumerate().fold(0u64, |a, (i, b)| a | (*b as u64) << (8 * i)))
            .or_else(|| sub.get_value::<u32, _>("HardwareInformation.MemorySize").ok().map(u64::from))
            .unwrap_or(0);
        if out.iter().any(|g| g.name == name) {
            continue;
        }
        out.push(Gpu { name: tidy_name(&name), vram_gb: vram as f64 / 1_073_741_824.0, driver: sub.get_value("DriverVersion").unwrap_or_default() });
    }
    // The card RigPulse records first (the discrete one).
    let main = rigpulse_common::gpu_name();
    out.sort_by_key(|g| g.name != tidy_name(&main));
    out
}

// ---------- Screens ----------

fn displays() -> Vec<Display> {
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Graphics::Gdi::*;
    let mut out = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() {
            return out;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).is_err() {
            return out;
        }
        for p in &paths[..np as usize] {
            let mut tn = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            tn.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            tn.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            tn.header.adapterId = p.targetInfo.adapterId;
            tn.header.id = p.targetInfo.id;
            DisplayConfigGetDeviceInfo(&mut tn.header);
            let mut sn = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            sn.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            sn.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            sn.header.adapterId = p.sourceInfo.adapterId;
            sn.header.id = p.sourceInfo.id;
            DisplayConfigGetDeviceInfo(&mut sn.header);

            let tech = tn.outputTechnology;
            let internal = tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED;
            let name = wide_str(&tn.monitorFriendlyDeviceName);
            let rr = p.targetInfo.refreshRate;
            let gdi = sn.viewGdiDeviceName;
            let gdi_name = wide_str(&gdi);
            let mut d = Display {
                name: if name.is_empty() { if internal { "Built-in display".into() } else { "Display".into() } } else { name },
                hz: if rr.Denominator > 0 { rr.Numerator as f64 / rr.Denominator as f64 } else { 0.0 },
                internal,
                ..Default::default()
            };
            let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if EnumDisplaySettingsW(PCWSTR(gdi.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
                (d.width, d.height, d.bits) = (dm.dmPelsWidth, dm.dmPelsHeight, dm.dmBitsPerPel);
                if d.hz == 0.0 {
                    d.hz = dm.dmDisplayFrequency as f64;
                }
                let mut i = 0;
                let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                while EnumDisplaySettingsW(PCWSTR(gdi.as_ptr()), ENUM_DISPLAY_SETTINGS_MODE(i), &mut m).as_bool() {
                    if m.dmPelsWidth == d.width && m.dmPelsHeight == d.height {
                        d.max_hz = d.max_hz.max(m.dmDisplayFrequency);
                    }
                    i += 1;
                }
            }
            d.primary = is_primary(&gdi_name);
            out.push(d);
        }
    }
    out.sort_by_key(|d| !d.primary);
    out
}

fn is_primary(gdi_name: &str) -> bool {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let mut i = 0;
        loop {
            let mut dd = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(PCWSTR::null(), i, &mut dd, 0).as_bool() {
                return false;
            }
            if wide_str(&dd.DeviceName) == gdi_name {
                return dd.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE);
            }
            i += 1;
        }
    }
}

// ---------- Mice, keyboards, controllers ----------

fn input_devices(s: &mut SystemInfo) {
    use windows::Win32::UI::Input::*;
    unsafe {
        let mut n = 0u32;
        let item = size_of::<RAWINPUTDEVICELIST>() as u32;
        GetRawInputDeviceList(None, &mut n, item);
        let mut list = vec![RAWINPUTDEVICELIST::default(); n as usize];
        let got = GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut n, item);
        if got == u32::MAX {
            return;
        }
        for d in &list[..got as usize] {
            let mut len = 0u32;
            GetRawInputDeviceInfoW(Some(d.hDevice), RIDI_DEVICENAME, None, &mut len);
            let mut buf = vec![0u16; len as usize + 1];
            GetRawInputDeviceInfoW(Some(d.hDevice), RIDI_DEVICENAME, Some(buf.as_mut_ptr() as *mut _), &mut len);
            let path = wide_str(&buf);
            let up = path.to_ascii_uppercase();
            if up.contains("ROOT#") || up.contains("RDP_") || up.contains("TERMINPUT") {
                continue; // remote desktop / virtual devices
            }
            let target = if d.dwType == RIM_TYPEMOUSE {
                &mut s.mice
            } else if d.dwType == RIM_TYPEKEYBOARD {
                &mut s.keyboards
            } else {
                // Generic HID: keep game controllers only (usage page 1, joystick 4 or gamepad 5).
                let mut info = RID_DEVICE_INFO { cbSize: size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
                let mut sz = info.cbSize;
                GetRawInputDeviceInfoW(Some(d.hDevice), RIDI_DEVICEINFO, Some(&mut info as *mut _ as *mut _), &mut sz);
                let hid = info.Anonymous.hid;
                if !(hid.usUsagePage == 1 && (hid.usUsage == 4 || hid.usUsage == 5)) {
                    continue;
                }
                &mut s.controllers
            };
            let id = vid_pid(&up);
            if !id.is_empty() && target.iter().any(|x| x.id == id) {
                continue; // one physical device often shows several collections
            }
            let name = hid_name(&path).filter(|n| !n.contains("HIDI2C")).unwrap_or_else(|| {
                if id.is_empty() {
                    if d.dwType == RIM_TYPEKEYBOARD { "Built-in keyboard".into() } else { "Built-in touchpad / mouse".into() }
                } else {
                    "USB device".into()
                }
            });
            // Laptop touchpads (I2C HID) also expose a keyboard collection; list them once, as the touchpad.
            if d.dwType == RIM_TYPEKEYBOARD && (up.contains("HIDI2C") || hid_name(&path).is_some_and(|n| n.contains("HIDI2C"))) {
                continue;
            }
            if id.is_empty() && target.iter().any(|x| x.name == name) {
                continue;
            }
            target.push(InputDevice { name, id });
        }
    }
}

fn vid_pid(up: &str) -> String {
    let after = |key: &str, n: usize| up.find(key).map(|i| up[i + key.len()..].chars().take(n).collect::<String>());
    // Bluetooth paths carry an 8-digit "VID&0002046D": a 4-digit source, then the vendor id.
    let bt_vid = after("VID&", 8).filter(|v| v.len() == 8).map(|v| v[4..].to_string());
    match (after("VID_", 4).or(bt_vid), after("PID_", 4).or_else(|| after("PID&", 4))) {
        (Some(v), Some(p)) if v.len() == 4 && p.len() == 4 => format!("{v}:{p}"),
        _ => String::new(),
    }
}

/// "Logitech G502 HERO" from the device itself (USB/Bluetooth HID strings).
fn hid_name(path: &str) -> Option<String> {
    use windows::Win32::Devices::HumanInterfaceDevice::{HidD_GetManufacturerString, HidD_GetProductString};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::*;
    unsafe {
        let h = CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let mut product = [0u16; 128];
        let mut maker = [0u16; 128];
        let has_product = HidD_GetProductString(h, product.as_mut_ptr() as *mut _, 256);
        let has_maker = HidD_GetManufacturerString(h, maker.as_mut_ptr() as *mut _, 256);
        let _ = CloseHandle(h);
        let product = if has_product != 0 { wide_str(&product) } else { String::new() };
        let maker = if has_maker != 0 { wide_str(&maker) } else { String::new() };
        if product.is_empty() {
            return None;
        }
        Some(if maker.is_empty() || product.to_lowercase().contains(&maker.to_lowercase()) { product } else { format!("{maker} {product}") })
    }
}

// ---------- Drives, network, Wi-Fi, power ----------

fn drives() -> Vec<Drive> {
    use windows::Win32::Storage::FileSystem::*;
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let h = HSTRING::from(root.as_str());
        if unsafe { GetDriveTypeW(&h) } != 3 {
            continue; // DRIVE_FIXED only
        }
        let (mut free, mut total) = (0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(&h, None, Some(&mut total), Some(&mut free)) }.is_ok() {
            out.push(Drive { letter: root[..2].to_string(), total_gb: total as f64 / 1e9, free_gb: free as f64 / 1e9 });
        }
    }
    out
}

/// Adapters that are up and have a default gateway, i.e. the ones actually carrying traffic.
fn network() -> Vec<NetAdapter> {
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    let mut out = Vec::new();
    unsafe {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut len = 16 * 1024u32;
        let mut buf = vec![0u8; len as usize];
        let mut rc = GetAdaptersAddresses(0, flags, None, Some(buf.as_mut_ptr() as *mut _), &mut len);
        if rc == 111 {
            buf = vec![0u8; len as usize];
            rc = GetAdaptersAddresses(0, flags, None, Some(buf.as_mut_ptr() as *mut _), &mut len);
        }
        if rc != 0 {
            return out;
        }
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = &*p;
            if a.OperStatus == IfOperStatusUp && !a.FirstGatewayAddress.is_null() {
                let kind = match a.IfType {
                    71 => "Wi-Fi",
                    6 => "Ethernet",
                    _ => "Other",
                };
                out.push(NetAdapter { name: tidy_name(&a.Description.to_string().unwrap_or_default()), kind, link_mbps: a.TransmitLinkSpeed / 1_000_000 });
            }
            p = a.Next;
        }
    }
    out
}

fn wifi() -> Option<Wifi> {
    use windows::Win32::NetworkManagement::WiFi::*;
    unsafe {
        let mut ver = 0u32;
        let mut h = windows::Win32::Foundation::HANDLE::default();
        if WlanOpenHandle(2, None, &mut ver, &mut h) != 0 {
            return None;
        }
        let mut result = None;
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) == 0 && !list.is_null() {
            let l = &*list;
            let ifaces = std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize);
            for i in ifaces.iter().filter(|i| i.isState == wlan_interface_state_connected) {
                let (mut size, mut data, mut kind) = (0u32, std::ptr::null_mut(), WLAN_OPCODE_VALUE_TYPE::default());
                if WlanQueryInterface(h, &i.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, Some(&mut kind)) != 0 {
                    continue;
                }
                let conn = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                let assoc = &conn.wlanAssociationAttributes;
                let ssid = String::from_utf8_lossy(&assoc.dot11Ssid.ucSSID[..assoc.dot11Ssid.uSSIDLength as usize]).to_string();
                let standard = match assoc.dot11PhyType.0 {
                    7 => "Wi-Fi 4 (802.11n)",
                    8 => "Wi-Fi 5 (802.11ac)",
                    10 => "Wi-Fi 6 (802.11ax)",
                    11 => "Wi-Fi 7 (802.11be)",
                    4 | 6 => "802.11a/g",
                    _ => "",
                };
                let signal = assoc.wlanSignalQuality;
                WlanFreeMemory(data as *const _);
                let mut channel = 0u32;
                let (mut size, mut data) = (0u32, std::ptr::null_mut());
                if WlanQueryInterface(h, &i.InterfaceGuid, wlan_intf_opcode_channel_number, None, &mut size, &mut data, None) == 0 {
                    channel = *(data as *const u32);
                    WlanFreeMemory(data as *const _);
                }
                let band = match channel {
                    1..=14 => "2.4 GHz",
                    32..=177 => "5 GHz",
                    0 => "",
                    _ => "6 GHz",
                };
                result = Some(Wifi { ssid, signal_pct: signal, channel, band, standard });
                break;
            }
            WlanFreeMemory(list as *const _);
        }
        WlanCloseHandle(h, None);
        result
    }
}

fn power() -> Option<Power> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut p = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut p) }.ok()?;
    let has_battery = p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100;
    Some(Power { on_ac: p.ACLineStatus == 1, battery_pct: has_battery.then_some(p.BatteryLifePercent) })
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn names_lose_marks_and_model_codes() {
        assert_eq!(tidy_name("Killer(R) Wi-Fi 6E AX1675i 160MHz Wireless Network Adapter (211NGW)"), "Killer Wi-Fi 6E AX1675i 160MHz Wireless Network Adapter");
        assert_eq!(tidy_name("Intel(R) Graphics"), "Intel Graphics");
        assert_eq!(tidy_name("Realtek USB GbE Family Controller (Ethernet 2)"), "Realtek USB GbE Family Controller (Ethernet 2)");
    }

    #[test]
    fn vid_pid_from_device_paths() {
        assert_eq!(vid_pid(r"\\?\HID#VID_046D&PID_C539&MI_01&COL01#8&1A2B#{378DE44C}"), "046D:C539");
        assert_eq!(vid_pid(r"\\?\HID#{00001124-0000-1000-8000-00805F9B34FB}_VID&0002046D_PID&B023#9&ABC"), "046D:B023");
        assert_eq!(vid_pid(r"\\?\ACPI#MSFT0001#4&123#{884B96C3}"), "");
    }

    #[test]
    fn smbios_memory_stick_is_parsed() {
        // One type-17 structure (0x28 bytes) with strings, then the end-of-table marker.
        let mut f = vec![0u8; 0x28];
        f[0] = 17;
        f[1] = 0x28;
        f[0x0C..0x0E].copy_from_slice(&16384u16.to_le_bytes()); // 16 GB
        f[0x10] = 1; // slot string
        f[0x15..0x17].copy_from_slice(&5600u16.to_le_bytes());
        f[0x17] = 2; // maker
        f[0x1A] = 3; // part
        f[0x20..0x22].copy_from_slice(&5200u16.to_le_bytes()); // configured speed
        let mut table = f;
        table.extend_from_slice(b"DIMM A\0Samsung\0M425R2GA3BB0\0\0");
        table.extend_from_slice(&[127, 4, 0, 0, 0, 0]);
        assert_eq!(smbios_structs(&table).len(), 2);
        let mut s = SystemInfo::default();
        apply_smbios(&table, &mut s);
        assert_eq!(s.ram_slots, 1);
        let m = &s.ram_sticks[0];
        assert_eq!((m.size_gb, m.speed_mts, m.maker.as_str(), m.part.as_str(), m.slot.as_str()), (16.0, 5200, "Samsung", "M425R2GA3BB0", "DIMM A"));
    }
}
