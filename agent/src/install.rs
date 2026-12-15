//! Install / uninstall / one-time FPS permission, using Windows APIs only (no shell or script launches).
//!
//! `--install`: copies both exes to `%USERPROFILE%\RigPulse\bin`, adds a Startup shortcut for the collector and
//! a Start-menu shortcut for the window, then starts the collector. Normal user rights; no admin.
//! `--uninstall`: stops the collector and removes both shortcuts (data is kept).
//! `--stop`: stops running collectors and reopens apps they closed (RigPulse Setup calls it before replacing files).
//!
//! A copy installed by RigPulse Setup (its uninstaller `unins000.exe` sits next to the exe) stays where Setup put
//! it: `--install` then only adds the Startup shortcut and starts the collector, and `--uninstall` leaves the
//! Start-menu shortcut to Setup's own uninstaller.
//! `--allow-fps <DOMAIN\user>`: run elevated (the UI asks Windows for this); adds that account to the built-in
//! "Performance Log Users" group (SID S-1-5-32-559), which lets it read frame-time events without admin.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::NetworkManagement::NetManagement::{NetLocalGroupAddMembers, LOCALGROUP_MEMBERS_INFO_3};
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::{LookupAccountSidW, PSID, SID_NAME_USE};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{IShellLinkW, SHGetKnownFolderPath, ShellLink, FOLDERID_Programs, FOLDERID_Startup, KF_FLAG_DEFAULT};

const DETACHED: u32 = 0x0000_0008;

pub fn bin_dir() -> PathBuf {
    let d = rigpulse_common::data_dir().join("bin");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// A known shell folder (Startup, Start-menu Programs) for this user, wherever and in whatever language it is.
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

fn shortcut(lnk: &Path, target: &Path, description: &str) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        link.SetPath(&HSTRING::from(target.as_os_str())).map_err(|e| e.to_string())?;
        if let Some(dir) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str())).map_err(|e| e.to_string())?;
        }
        link.SetDescription(&HSTRING::from(description)).map_err(|e| e.to_string())?;
        let file: IPersistFile = link.cast().map_err(|e| e.to_string())?;
        file.Save(&HSTRING::from(lnk.as_os_str()), true).map_err(|e| e.to_string())
    }
}

fn startup_lnk() -> Option<PathBuf> {
    known_folder(&FOLDERID_Startup).map(|d| d.join("RigPulse Agent.lnk"))
}

fn menu_lnk() -> Option<PathBuf> {
    known_folder(&FOLDERID_Programs).map(|d| d.join("RigPulse.lnk"))
}

/// Stops running collectors other than this process (which may be the installer itself).
fn stop_other_agents() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    let me = std::process::id();
    for p in crate::procs::list() {
        if p.pid != me && p.exe.eq_ignore_ascii_case("rigpulse-agent.exe") {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p.pid) {
                    let _ = TerminateProcess(h, 0);
                    let _ = CloseHandle(h);
                }
            }
        }
    }
}

/// True when this folder holds a copy installed by RigPulse Setup.
fn setup_installed(dir: &Path) -> bool {
    dir.join("unins000.exe").exists()
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

pub fn install() -> Result<(), String> {
    let src_dir = exe_dir().ok_or("no exe folder")?;
    let by_setup = setup_installed(&src_dir);
    let dst = if by_setup { src_dir.clone() } else { bin_dir() };
    if by_setup {
        // Setup has replaced the old self-install; remove its folder if Setup couldn't (it only goes if empty).
        let _ = std::fs::remove_dir(rigpulse_common::data_dir().join("bin"));
    }

    // Stop a running collector so its exe can be replaced.
    stop_other_agents();
    std::thread::sleep(std::time::Duration::from_millis(500));
    // Problems are collected rather than returned straight away: the collector was just stopped, so it must be
    // started again even if a copy fails (e.g. an older RigPulse window from `bin` is still open).
    let mut problems = Vec::new();
    if src_dir != dst {
        for f in ["rigpulse-agent.exe", "rigpulse.exe"] {
            let from = src_dir.join(f);
            if from.exists() {
                if let Err(e) = std::fs::copy(&from, dst.join(f)) {
                    problems.push(format!("copy {f}: {e}"));
                }
            }
        }
    }
    // The copy in `bin` (new or, if the copy failed, the old one); this folder's own as a last resort.
    let pick = |f: &str| Some(dst.join(f)).filter(|p| p.exists()).unwrap_or_else(|| src_dir.join(f));
    let agent = pick("rigpulse-agent.exe");
    match startup_lnk() {
        Some(lnk) => {
            if let Err(e) = shortcut(&lnk, &agent, "RigPulse background collector") {
                problems.push(format!("Startup shortcut: {e}"));
            }
        }
        None => problems.push("Startup folder not found".into()),
    }
    if let Some(m) = menu_lnk().filter(|_| !by_setup) {
        if let Err(e) = shortcut(&m, &pick("rigpulse.exe"), "RigPulse game performance monitor") {
            problems.push(format!("Start menu shortcut: {e}"));
        }
    }
    let dir = agent.parent().map(Path::to_path_buf).unwrap_or_else(|| dst.clone());
    if let Err(e) = std::process::Command::new(&agent).current_dir(dir).creation_flags(DETACHED).spawn() {
        problems.push(format!("start collector: {e}"));
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
}

pub fn uninstall() -> Result<(), String> {
    stop()?;
    let by_setup = exe_dir().is_some_and(|d| setup_installed(&d));
    for lnk in [startup_lnk(), menu_lnk().filter(|_| !by_setup)].into_iter().flatten() {
        let _ = std::fs::remove_file(lnk);
    }
    Ok(())
}

/// Stops running collectors and reopens any apps they closed for a game.
pub fn stop() -> Result<(), String> {
    stop_other_agents();
    // A collector stopped mid-game hasn't reopened the apps it closed yet.
    crate::procs::reopen(&crate::procs::take_closed());
    Ok(())
}

/// Localized name of a built-in group from its SID (e.g. "Performance Log Users" in English).
fn group_name(sid: &str) -> Result<String, String> {
    unsafe {
        let mut psid = PSID::default();
        ConvertStringSidToSidW(&HSTRING::from(sid), &mut psid).map_err(|e| e.to_string())?;
        let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
        let (mut nl, mut dl) = (name.len() as u32, domain.len() as u32);
        let mut use_ = SID_NAME_USE::default();
        let r = LookupAccountSidW(PCWSTR::null(), psid, Some(PWSTR(name.as_mut_ptr())), &mut nl, Some(PWSTR(domain.as_mut_ptr())), &mut dl, &mut use_);
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(psid.0)));
        r.map_err(|e| e.to_string())?;
        Ok(String::from_utf16_lossy(&name[..nl as usize]))
    }
}

/// Adds `account` ("DOMAIN\user") to Performance Log Users. Must run elevated.
pub fn allow_fps(account: &str) -> Result<(), String> {
    let group = group_name(rigpulse_common::PERF_LOG_USERS_SID)?;
    let mut acct: Vec<u16> = account.encode_utf16().chain(std::iter::once(0)).collect();
    let info = LOCALGROUP_MEMBERS_INFO_3 { lgrmi3_domainandname: PWSTR(acct.as_mut_ptr()) };
    let rc = unsafe { NetLocalGroupAddMembers(PCWSTR::null(), &HSTRING::from(group.as_str()), 3, &info as *const _ as *const u8, 1) };
    match rc {
        0 | 1378 => Ok(()), // 1378 = already a member
        5 => Err("Access denied: run as administrator".into()),
        e => Err(format!("NetLocalGroupAddMembers failed: {e}")),
    }
}
