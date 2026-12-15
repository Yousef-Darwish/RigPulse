//! Update check. When "Check for updates" is on and this copy was installed by RigPulse Setup (or by the old
//! self-install), the window asks GitHub for the latest release at most once a day. If it's newer, it downloads
//! `RigPulse-Setup-<version>.exe`, checks it against the release's `SHA256SUMS.txt` and its signature, and offers
//! "Restart to update", which runs that Setup silently. Only the window goes online; the collector never does.

use std::path::{Path, PathBuf};

const LATEST: &str = "https://api.github.com/repos/Yousef-Darwish/RigPulse/releases/latest";
const DOWNLOADS: &str = "https://github.com/Yousef-Darwish/RigPulse/releases/download/";
/// GitHub's API refuses requests without a User-Agent.
const API_HEADERS: &str = "User-Agent: RigPulse\r\nAccept: application/vnd.github+json\r\n";
const UA: &str = "User-Agent: RigPulse\r\n";

/// What a background check sends back: a Setup ready to run, nothing newer, or why it failed.
pub type CheckResult = Result<Option<Ready>, String>;

/// A downloaded and checked Setup, ready to run.
#[derive(Clone, Debug)]
pub struct Ready {
    pub version: String,
    pub setup: PathBuf,
    /// Has a valid signature (and, if this copy is signed, the same publisher). False while releases aren't signed.
    pub signed: bool,
}

/// Where updates are downloaded; deleted when the window starts.
pub fn dir() -> PathBuf {
    rigpulse_common::data_dir().join("update")
}

/// Whether this copy looks for updates: installed by Setup (its uninstaller sits next to the exe) or the old
/// self-install in `RigPulse\bin`. Development builds never do.
pub fn applies() -> bool {
    let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) else { return false };
    d.join("unins000.exe").exists() || d == rigpulse_common::data_dir().join("bin")
}

/// "v0.10.2" → [0, 10, 2], padded to three parts so 0.3 equals 0.3.0.
fn parse(v: &str) -> Vec<u64> {
    let mut p: Vec<u64> = v.trim().trim_start_matches('v').split('.').map(|x| x.parse().unwrap_or(0)).collect();
    p.resize(p.len().max(3), 0);
    p
}

/// True if `candidate` is a later version than `current` (compared as numbers, so 0.10.0 is after 0.9.0).
pub fn newer(candidate: &str, current: &str) -> bool {
    parse(candidate) > parse(current)
}

/// The SHA-256 listed for `file` in a `SHA256SUMS.txt` ("<hash>  <name>" per line).
fn listed_hash(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let (hash, name) = (it.next()?, it.next()?);
        (name.trim_start_matches('*').eq_ignore_ascii_case(file) && hash.len() == 64).then(|| hash.to_ascii_lowercase())
    })
}

/// SHA-256 with Windows CNG.
fn sha256_hex(data: &[u8]) -> Result<String, String> {
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    if st.is_err() {
        return Err(format!("hashing failed ({:#x})", st.0));
    }
    Ok(out.iter().map(|b| format!("{b:02x}")).collect())
}

/// The publisher name of a file's valid Authenticode signature, or None if it isn't validly signed.
fn signer(file: &Path) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE};
    use windows::Win32::Security::WinTrust::*;
    let path = HSTRING::from(file.as_os_str());
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    data.Anonymous.pFile = &mut info;
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe {
        let valid = WinVerifyTrust(HWND::default(), &mut action, &mut data as *mut _ as *mut _) == 0;
        let mut name = None;
        if valid {
            let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
            let sgnr = if prov.is_null() { std::ptr::null_mut() } else { WTHelperGetProvSignerFromChain(prov, 0, false, 0) };
            let cert = if sgnr.is_null() { std::ptr::null_mut() } else { WTHelperGetProvCertFromChain(sgnr, 0) };
            if !cert.is_null() && !(*cert).pCert.is_null() {
                let mut buf = [0u16; 256];
                let n = CertGetNameStringW((*cert).pCert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf)) as usize;
                if n > 1 {
                    name = Some(String::from_utf16_lossy(&buf[..n - 1]));
                }
            }
        }
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        let _ = WinVerifyTrust(HWND::default(), &mut action, &mut data as *mut _ as *mut _);
        name
    }
}

/// Asks GitHub for the latest release; if it's newer, downloads and checks its Setup. Ok(None) = up to date (or
/// no release yet). Runs on a background thread.
pub fn check() -> CheckResult {
    let Some(body) = crate::net::get(LATEST, API_HEADERS, 1 << 20)? else { return Ok(None) };
    let rel: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    if rel["draft"].as_bool() == Some(true) || rel["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let version = rel["tag_name"].as_str().unwrap_or_default().trim_start_matches('v').to_string();
    if !newer(&version, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let setup_name = format!("RigPulse-Setup-{version}.exe");
    let url = |name: &str| {
        rel["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str() == Some(name)).and_then(|a| a["browser_download_url"].as_str()).map(str::to_string)
    };
    let (Some(setup_url), Some(sums_url)) = (url(&setup_name), url("SHA256SUMS.txt")) else {
        return Err(format!("release {version} has no {setup_name} or SHA256SUMS.txt"));
    };
    if !setup_url.starts_with(DOWNLOADS) || !sums_url.starts_with(DOWNLOADS) {
        return Err("unexpected download address".into());
    }
    let sums = crate::net::get(&sums_url, UA, 64 << 10)?.ok_or("SHA256SUMS.txt is missing")?;
    let want = listed_hash(&String::from_utf8_lossy(&sums), &setup_name).ok_or("no checksum listed for the Setup")?;
    let exe = crate::net::get(&setup_url, UA, 200 << 20)?.ok_or("the Setup is missing")?;
    if sha256_hex(&exe)? != want {
        return Err("the downloaded Setup doesn't match its checksum".into());
    }
    let d = dir();
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let path = d.join(&setup_name);
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, &exe).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    let mine = std::env::current_exe().ok().and_then(|p| signer(&p));
    let theirs = signer(&path);
    let signed = match (&mine, &theirs) {
        (Some(a), Some(b)) if a == b => true,
        // This copy is signed: only a Setup from the same publisher may replace it.
        (Some(_), _) => {
            let _ = std::fs::remove_file(&path);
            return Err("the update isn't signed by the same publisher as this copy".into());
        }
        // This copy is unsigned (built before signing was set up).
        (None, t) => t.is_some(),
    };
    Ok(Some(Ready { version, setup: path, signed }))
}

/// Starts the downloaded Setup silently. It stops the collector, replaces the files, then starts the collector
/// and the window again. The caller closes this window straight after.
pub fn run(r: &Ready) -> Result<(), String> {
    std::process::Command::new(&r.setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/update=1"]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("0.10.0", "0.9.0"));
        assert!(newer("v0.3.1", "0.3.0"));
        assert!(!newer("0.3.0", "0.3.0"));
        assert!(!newer("0.3", "0.3.0"));
        assert!(!newer("0.2.9", "0.3.0"));
    }

    #[test]
    fn checksum_file_is_read_and_hash_matches() {
        let sums = "ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789  RigPulse-Setup-0.3.1.exe\n";
        assert_eq!(listed_hash(sums, "RigPulse-Setup-0.3.1.exe").as_deref(), Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"));
        assert_eq!(listed_hash(sums, "other.exe"), None);
        assert_eq!(sha256_hex(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn an_unsigned_file_has_no_signer() {
        let f = std::env::temp_dir().join("rigpulse-unsigned-test.exe");
        std::fs::write(&f, b"MZ not really a program").unwrap();
        assert_eq!(signer(&f), None);
        let _ = std::fs::remove_file(f);
        // A Windows file signed by Microsoft (catalog-signed files have no embedded signature, so pick one with it).
        let n = signer(Path::new(r"C:\Windows\explorer.exe"));
        assert!(n.is_none() || n.is_some_and(|s| !s.is_empty()));
    }
}
