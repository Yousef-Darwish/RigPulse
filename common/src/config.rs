use serde::{Deserialize, Serialize};

/// What the collector records. Turning one off skips that sensor entirely (no cost, columns left empty).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Features {
    /// Frame times from ETW: FPS, 1% / 0.1% lows, stutters.
    pub fps: bool,
    /// Per-thread CPU of the game (busiest thread). Costs one thread snapshot per sample.
    pub game_threads: bool,
    /// GPU: full detail via NVML on NVIDIA, usage only on other GPUs.
    pub gpu: bool,
    /// Ping to router and 1.1.1.1 once a second.
    pub ping: bool,
    /// Top background apps every 5 seconds.
    pub background_apps: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self { fps: true, game_threads: true, gpu: true, ping: true, background_apps: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Record games found by the library scan (Steam, Riot, Epic, ...).
    pub auto_detect: bool,
    /// The window downloads a cover once for games whose launcher keeps none on disk (Microsoft Store catalogue
    /// or Steam's image server; only the game's name or Steam id is sent). The collector never goes online.
    pub download_covers: bool,
    /// The window asks GitHub for a newer RigPulse at most once a day and offers to install it. Nothing about the
    /// user or this PC is sent. Only copies installed by Setup (or the old self-install) check.
    pub check_updates: bool,
    /// Extra executable names that start a session (case-insensitive), for games outside any launcher.
    pub games: Vec<String>,
    /// Executable names never recorded, even inside a game folder.
    pub ignore: Vec<String>,
    /// Executable names closed while a game runs.
    pub close_during_game: Vec<String>,
    /// Reopen the closed apps when the game exits.
    pub reopen_after_game: bool,
    pub features: Features,
    /// Seconds between samples (1, 2 or 5).
    pub sample_secs: u64,
    /// Sessions older than this are deleted (0 = keep forever).
    pub keep_days: u32,
    /// Oldest sessions are deleted when all sessions together exceed this (0 = no limit).
    pub max_storage_mb: u64,
    /// Optional extras, all off by default.
    pub addons: AddOns,
}

/// Optional extras on the Add-ons page. Every one is off until the user turns it on.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AddOns {
    /// The collector turns Wi-Fi off and on when nothing comes back from the network for 1.5 s.
    pub wifi_reset: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_detect: true,
            download_covers: true,
            check_updates: true,
            // Fallback for games whose install path can't be read (some anti-cheats block it).
            games: ["VALORANT-Win64-Shipping.exe", "League of Legends.exe", "cs2.exe", "r5apex.exe", "FortniteClient-Win64-Shipping.exe"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ignore: Vec::new(),
            // Nothing is closed unless the user chooses it in Settings.
            close_during_game: Vec::new(),
            reopen_after_game: true,
            features: Features::default(),
            sample_secs: 1,
            keep_days: 90,
            max_storage_mb: 500,
            addons: AddOns::default(),
        }
    }
}

impl Config {
    pub fn load() -> Config {
        let path = crate::config_path();
        match std::fs::read_to_string(&path) {
            // Tolerate a byte-order mark (Notepad / PowerShell add one).
            Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_else(|_| {
                // Keep the unreadable file as config.bad.json, so a later save can't destroy the user's settings.
                let _ = std::fs::copy(&path, path.with_extension("bad.json"));
                Config::default()
            }),
            Err(_) => {
                let c = Config::default();
                c.save();
                c
            }
        }
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = crate::config_path().with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, crate::config_path());
            }
        }
    }

    pub fn is_listed_game(&self, exe: &str) -> bool {
        self.games.iter().any(|g| g.eq_ignore_ascii_case(exe))
    }

    pub fn is_ignored(&self, exe: &str) -> bool {
        self.ignore.iter().any(|g| g.eq_ignore_ascii_case(exe))
    }

    pub fn sample_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.sample_secs.clamp(1, 5))
    }
}

/// Apps RigPulse never suggests closing during games: Windows itself, game launchers and anti-cheat (games need
/// them running), browsers (open tabs and forms) and RigPulse. `name` is an exe name, with or without ".exe".
pub fn never_suggest_closing(name: &str) -> bool {
    const NEVER: &[&str] = &[
        // Windows and drivers
        "system", "registry", "idle", "secure system", "memcompression", "smss", "csrss", "wininit", "winlogon",
        "services", "lsass", "lsaiso", "svchost", "dwm", "explorer", "audiodg", "msmpeng", "nissrv", "fontdrvhost",
        "sihost", "ctfmon", "conhost", "dllhost", "runtimebroker", "searchhost", "searchindexer", "searchprotocolhost",
        "startmenuexperiencehost", "shellexperiencehost", "textinputhost", "taskmgr", "wmiprvse", "spoolsv",
        "taskhostw", "smartscreen", "lockapp", "applicationframehost", "systemsettings", "widgets", "vmmem",
        "vmmemwsl", "msedgewebview2", "nvdisplay.container", "nvcontainer", "nvidia overlay", "nvidia share",
        "rigpulse", "rigpulse-agent",
        // Game launchers and stores
        "steam", "steamwebhelper", "epicgameslauncher", "epicwebhelper", "riotclientservices", "riotclientux",
        "riotclientuxrender", "battle.net", "agent", "eadesktop", "origin", "upc", "uplaywebcore", "ubisoftconnect",
        "galaxyclient", "xboxpcapp", "xboxapp", "gamebar", "gamebarftserver", "gamingservices", "gamingservicesnet",
        // Anti-cheat
        "vgc", "vgtray", "easyanticheat", "easyanticheat_eos", "beservice", "faceit",
        // Browsers
        "chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "chromium", "librewolf", "waterfox",
        "zen", "iexplore",
    ];
    let lower = name.to_lowercase();
    let n = lower.strip_suffix(".exe").unwrap_or(&lower);
    NEVER.contains(&n) || crate::library::is_helper(n)
}

/// Re-reads a JSON settings file only when it changed on disk (one metadata call per check).
pub struct Watched<T> {
    path: std::path::PathBuf,
    stamp: Option<std::time::SystemTime>,
    pub value: T,
}

impl<T: Clone> Watched<T> {
    pub fn new(path: std::path::PathBuf, load: impl Fn() -> T) -> Self {
        let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        Self { path, stamp, value: load() }
    }

    /// Returns true if the file changed and was reloaded.
    pub fn refresh(&mut self, load: impl Fn() -> T) -> bool {
        let now = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if now != self.stamp {
            self.stamp = now;
            self.value = load();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_suggests_closing_what_games_or_work_need() {
        for name in ["chrome", "msedge.exe", "Steam.exe", "steamwebhelper", "RiotClientServices", "vgc", "EasyAntiCheat_EOS", "svchost", "explorer.exe"] {
            assert!(never_suggest_closing(name), "{name} must never be suggested");
        }
        for name in ["Discord", "Spotify.exe", "OneDrive", "Medal"] {
            assert!(!never_suggest_closing(name), "{name} may be suggested");
        }
    }

    #[test]
    fn addons_are_off_by_default_and_in_older_configs() {
        assert!(!Config::default().addons.wifi_reset);
        // A config.json saved before add-ons existed has no "addons" key.
        let old: Config = serde_json::from_str(r#"{ "auto_detect": true, "sample_secs": 2 }"#).unwrap();
        assert!(!old.addons.wifi_reset);
        let on: Config = serde_json::from_str(r#"{ "addons": { "wifi_reset": true } }"#).unwrap();
        assert!(on.addons.wifi_reset);
    }

    #[test]
    fn unreadable_config_is_kept_as_config_bad_json() {
        // The only test in this crate that touches the data folder: point it at a temporary profile.
        let home = std::env::temp_dir().join(format!("rigpulse-config-test-{}", std::process::id()));
        std::fs::create_dir_all(home.join("RigPulse")).unwrap();
        std::env::set_var("USERPROFILE", &home);
        std::fs::write(crate::config_path(), "{ not json").unwrap();
        assert_eq!(Config::load(), Config::default());
        assert_eq!(std::fs::read_to_string(home.join("RigPulse").join("config.bad.json")).unwrap(), "{ not json");
        let _ = std::fs::remove_dir_all(&home);
    }
}
