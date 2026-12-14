//! Game library: finds installed games from launcher data, so any process started from a game's
//! install folder is recorded without being listed by name. Scanning only reads small files and
//! registry keys (well under a second); it runs when the app or collector starts and on "Rescan".

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Game {
    pub name: String,
    /// Steam, Riot, Epic, Ubisoft, EA, GOG, Battle.net, Xbox
    pub source: String,
    /// Install folder; any exe inside it counts as this game.
    pub path: String,
    pub enabled: bool,
    /// Local artwork the launcher already keeps on this PC (cover, icon or logo). Empty = none found.
    #[serde(default)]
    pub art: String,
    /// "cover" (portrait image, fill the card), "wide" (banner, shown whole) or "icon" (small image, centred on a tinted card).
    #[serde(default)]
    pub art_kind: String,
    /// Steam app id (Steam games only), so a missing cover can be fetched from Steam's image server.
    #[serde(default)]
    pub steam_appid: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Library {
    pub scanned_ms: i64,
    pub games: Vec<Game>,
}

/// Exes inside game folders that are not the game itself. Matched as parts of the exe name, so each entry must
/// not be a word a game could be named with (plain "crash" caught Crash Bandicoot).
const HELPERS: &[&str] = &[
    "crashhandler", "crashpad", "crashsender", "report", "setup", "install", "unins", "redist", "vcredist", "dxsetup", "prereq", "easyanticheat",
    "battleye", "beservice", "launcher", "updater", "helper", "cefprocess", "webhelper", "overlay", "riotclient",
    "leagueclient", "vgc", "socialclub", "eac_", "anticheat", "bootstrap", "service",
];

pub fn is_helper(exe: &str) -> bool {
    let e = exe.to_ascii_lowercase();
    HELPERS.iter().any(|h| e.contains(h))
}

fn path() -> PathBuf {
    crate::data_dir().join("library.json")
}

fn norm(p: &str) -> String {
    // Full Unicode lowercase: folder and user names can contain any language.
    let mut s = p.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    s.push('\\');
    s
}

impl Library {
    pub fn load() -> Library {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = path().with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, path());
            }
        }
    }

    /// Adds newly found games (enabled), keeps the user's on/off choice for known ones, drops uninstalled ones.
    /// Returns the number of new games.
    pub fn merge(&mut self, found: Vec<Game>) -> usize {
        let mut out = Vec::with_capacity(found.len());
        let mut new = 0;
        for mut g in found {
            if let Some(old) = self.games.iter().find(|o| norm(&o.path) == norm(&g.path)) {
                g.enabled = old.enabled;
            } else {
                new += 1;
            }
            if !out.iter().any(|o: &Game| norm(&o.path) == norm(&g.path)) {
                out.push(g);
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.games = out;
        self.scanned_ms = crate::now_ms();
        new
    }

    /// The enabled game whose install folder contains `exe_path`.
    pub fn find(&self, exe_path: &str) -> Option<&Game> {
        let p = norm(exe_path);
        self.games.iter().filter(|g| g.enabled).find(|g| p.starts_with(&norm(&g.path)))
    }
}

/// Scans every supported launcher and returns installed games.
pub fn scan() -> Vec<Game> {
    let mut v = Vec::new();
    steam(&mut v);
    riot(&mut v);
    epic(&mut v);
    ubisoft(&mut v);
    gog(&mut v);
    ea(&mut v);
    uninstall_publishers(&mut v);
    xbox(&mut v);
    v.retain(|g| !g.path.is_empty() && Path::new(&g.path).is_dir());
    apply_cached_covers(&mut v, &art_dir());
    v
}

/// `<data>\art`: covers the window downloaded for games whose launcher keeps none on disk.
pub fn art_dir() -> PathBuf {
    crate::data_dir().join("art")
}

/// File name (without extension) of a game's downloaded cover, e.g. "riot-valorant".
pub fn cover_key(g: &Game) -> String {
    let mut key = String::new();
    for c in format!("{}-{}", g.source, g.name).to_lowercase().chars() {
        if c.is_alphanumeric() {
            key.push(c);
        } else if !key.ends_with('-') {
            key.push('-');
        }
    }
    key.trim_matches('-').to_string()
}

/// Uses a downloaded cover for every game that has no portrait cover from its launcher.
pub fn apply_cached_covers(games: &mut [Game], dir: &Path) {
    for g in games.iter_mut().filter(|g| g.art_kind != "cover") {
        let file = dir.join(format!("{}.jpg", cover_key(g)));
        if file.is_file() {
            g.art = file.to_string_lossy().to_string();
            g.art_kind = "cover".into();
        }
    }
}

fn game(name: &str, source: &str, path: &str) -> Game {
    Game {
        name: name.trim().to_string(),
        source: source.into(),
        path: path.replace('/', "\\"),
        enabled: true,
        art: String::new(),
        art_kind: String::new(),
        steam_appid: String::new(),
    }
}

fn with_art(mut g: Game, art: Option<PathBuf>, kind: &str) -> Game {
    if let Some(a) = art {
        g.art = a.to_string_lossy().to_string();
        g.art_kind = kind.into();
    }
    g
}

/// First file (searching one level of sub-folders too) whose name matches, in order of preference.
fn find_file(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&p) {
                files.extend(rd.flatten().map(|f| f.path()));
            }
        } else {
            files.push(p);
        }
    }
    names.iter().find_map(|n| files.iter().find(|f| f.file_name().map_or(false, |x| x.eq_ignore_ascii_case(n))).cloned())
}

/// Largest image in a folder whose name contains one of `hints` (Xbox/GOG logos and icons).
fn largest_image(dir: &Path, exts: &[&str], hints: &[&str]) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            // Skip accessibility variants (high-contrast / light-theme silhouettes), which are near-invisible here.
            exts.iter().any(|x| n.ends_with(x))
                && (hints.is_empty() || hints.iter().any(|h| n.contains(h)))
                && !n.contains("contrast")
                && !n.contains("lightunplated")
        })
        .max_by_key(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
}

/// Value of `"key"  "value"` in a Valve KeyValues (.vdf/.acf) line.
fn vdf_value(line: &str, key: &str) -> Option<String> {
    let l = line.trim();
    let rest = l.strip_prefix(&format!("\"{key}\""))?;
    let v = rest.trim().trim_matches('"');
    Some(v.replace("\\\\", "\\"))
}

fn steam(v: &mut Vec<Game>) {
    let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") else { return };
    let Ok(root) = k.get_value::<String, _>("SteamPath") else { return };
    // libraryfolders.vdf has the properly-cased paths; the registry root (often lower-case) is the fallback.
    let mut libs = Vec::new();
    if let Ok(vdf) = std::fs::read_to_string(Path::new(&root).join("steamapps").join("libraryfolders.vdf")) {
        libs.extend(vdf.lines().filter_map(|l| vdf_value(l, "path")));
    }
    libs.push(root.replace('/', "\\"));
    const SKIP: &[&str] = &["Steamworks Common Redistributables", "Steam Linux Runtime", "Proton", "SteamVR", "Wallpaper Engine"];
    // Steam caches library artwork per app id: portrait covers first, then the wide header.
    let cache = Path::new(&root).join("appcache").join("librarycache");
    let steam_art = |appid: &str| {
        find_file(&cache.join(appid), &["library_600x900.jpg", "library_capsule.jpg", "library_header.jpg", "header.jpg"])
    };
    let mut seen = std::collections::HashSet::new();
    for lib in libs {
        if !seen.insert(lib.to_ascii_lowercase()) {
            continue;
        }
        let apps = Path::new(&lib).join("steamapps");
        let Ok(rd) = std::fs::read_dir(&apps) else { continue };
        for e in rd.flatten() {
            let f = e.file_name().to_string_lossy().to_string();
            if !(f.starts_with("appmanifest_") && f.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            let name = text.lines().find_map(|l| vdf_value(l, "name"));
            let dir = text.lines().find_map(|l| vdf_value(l, "installdir"));
            let appid = f.trim_start_matches("appmanifest_").trim_end_matches(".acf").to_string();
            if let (Some(name), Some(dir)) = (name, dir) {
                if !SKIP.iter().any(|s| name.starts_with(s)) {
                    let art = steam_art(&appid);
                    let kind = if art.as_ref().map_or(false, |p| p.to_string_lossy().contains("header")) { "wide" } else { "cover" };
                    let mut g = with_art(game(&name, "Steam", &apps.join("common").join(dir).to_string_lossy()), art, kind);
                    g.steam_appid = appid.clone();
                    v.push(g);
                }
            }
        }
    }
}

fn program_data() -> PathBuf {
    std::env::var_os("PROGRAMDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\ProgramData"))
}

fn riot(v: &mut Vec<Game>) {
    let meta = program_data().join("Riot Games").join("Metadata");
    let Ok(rd) = std::fs::read_dir(meta) else { return };
    for e in rd.flatten() {
        let id = e.file_name().to_string_lossy().to_string(); // e.g. valorant.live
        if id.starts_with("riot_client") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path().join(format!("{id}.product_settings.yaml"))) else { continue };
        let Some(path) = text.lines().find_map(|l| l.trim().strip_prefix("product_install_full_path:")) else { continue };
        let (product, patch) = id.split_once('.').unwrap_or((&id, "live"));
        let name = match product {
            "valorant" => "VALORANT".to_string(),
            "league_of_legends" => "League of Legends".into(),
            "teamfighttactics" => "Teamfight Tactics".into(),
            "bacon" => "Legends of Runeterra".into(),
            other => other.replace('_', " "),
        };
        let name = if patch == "live" { name } else { format!("{name} ({})", patch.to_uppercase()) };
        let icon = e.path().join(format!("{id}.ico"));
        v.push(with_art(game(&name, "Riot", path.trim().trim_matches('"')), icon.is_file().then_some(icon), "icon"));
    }
}

fn epic(v: &mut Vec<Game>) {
    let dir = program_data().join("Epic").join("EpicGamesLauncher").join("Data").join("Manifests");
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if e.path().extension().map_or(true, |x| x != "item") {
            continue;
        }
        let Ok(j) = std::fs::read_to_string(e.path()).map(|s| serde_json::from_str::<serde_json::Value>(&s)) else { continue };
        let Ok(j) = j else { continue };
        if let (Some(n), Some(p)) = (j["DisplayName"].as_str(), j["InstallLocation"].as_str()) {
            v.push(game(n, "Epic", p));
        }
    }
}

fn subkeys(root: &RegKey, path: &str) -> Vec<RegKey> {
    root.open_subkey(path).map(|k| k.enum_keys().flatten().filter_map(|n| k.open_subkey(n).ok()).collect()).unwrap_or_default()
}

fn ubisoft(v: &mut Vec<Game>) {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for k in subkeys(&hklm, "SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs") {
        if let Ok(p) = k.get_value::<String, _>("InstallDir") {
            let name = Path::new(&p.replace('/', "\\")).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            v.push(game(&name, "Ubisoft", &p));
        }
    }
}

fn gog(v: &mut Vec<Game>) {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for k in subkeys(&hklm, "SOFTWARE\\WOW6432Node\\GOG.com\\Games") {
        if let (Ok(n), Ok(p)) = (k.get_value::<String, _>("gameName"), k.get_value::<String, _>("path")) {
            let icon = largest_image(Path::new(&p), &[".ico"], &["goggame"]);
            v.push(with_art(game(&n, "GOG", &p), icon, "icon"));
        }
    }
}

fn ea(v: &mut Vec<Game>) {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for base in ["SOFTWARE\\WOW6432Node\\EA Games", "SOFTWARE\\WOW6432Node\\Electronic Arts"] {
        if let Ok(root) = hklm.open_subkey(base) {
            for name in root.enum_keys().flatten() {
                if let Ok(k) = root.open_subkey(&name) {
                    if let Ok(p) = k.get_value::<String, _>("Install Dir") {
                        v.push(game(&name, "EA", &p));
                    }
                }
            }
        }
    }
}

/// Battle.net (and EA app titles) register as normal Windows programs; pick them out by publisher.
fn uninstall_publishers(v: &mut Vec<Game>) {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for base in [
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
    ] {
        for k in subkeys(&hklm, base) {
            let publisher: String = k.get_value("Publisher").unwrap_or_default();
            let name: String = k.get_value("DisplayName").unwrap_or_default();
            let path: String = k.get_value("InstallLocation").unwrap_or_default();
            let source = if publisher.contains("Blizzard") {
                "Battle.net"
            } else if publisher.contains("Electronic Arts") {
                "EA"
            } else {
                continue;
            };
            if !name.contains("Battle.net") && !name.contains("EA app") && !path.is_empty() {
                v.push(game(&name, source, &path));
            }
        }
    }
}

/// Xbox / Game Pass PC games live in `<drive>:\XboxGames\<Game>`.
fn xbox(v: &mut Vec<Game>) {
    for d in b'C'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\XboxGames", d as char));
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if e.path().is_dir() && name != "GameSave" {
                // Store packages ship square logos in Content\; take the largest one.
                let logo = largest_image(&e.path().join("Content"), &[".png"], &["square", "storelogo", "logo"]);
                v.push(with_art(game(&name, "Xbox", &e.path().to_string_lossy()), logo, "icon"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_helper;

    #[test]
    fn helpers_are_caught_and_games_are_not() {
        for exe in ["UnityCrashHandler64.exe", "CrashReportClient.exe", "EasyAntiCheat_EOS_Setup.exe", "steamwebhelper.exe", "RiotClientServices.exe"] {
            assert!(is_helper(exe), "{exe} is a helper");
        }
        for exe in ["CrashBandicootNSaneTrilogy.exe", "VALORANT-Win64-Shipping.exe", "Cyberpunk2077.exe", "REPO.exe", "deadlock.exe"] {
            assert!(!is_helper(exe), "{exe} is a game");
        }
    }
}

#[cfg(test)]
mod cover_tests {
    use super::*;

    fn g(source: &str, name: &str, kind: &str) -> Game {
        Game { art_kind: kind.into(), art: if kind.is_empty() { String::new() } else { format!("C:\\launcher\\{name}.ico") }, ..game(name, source, "C:\\Games\\x") }
    }

    #[test]
    fn cover_keys_are_safe_file_names() {
        assert_eq!(cover_key(&g("Riot", "VALORANT", "")), "riot-valorant");
        assert_eq!(cover_key(&g("Steam", "Overcooked! All You Can Eat", "")), "steam-overcooked-all-you-can-eat");
        assert_eq!(cover_key(&g("Steam", "R.E.P.O.", "")), "steam-r-e-p-o");
    }

    #[test]
    fn downloaded_covers_replace_icons_but_not_launcher_covers() {
        let dir = std::env::temp_dir().join(format!("rigpulse-art-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("riot-valorant.jpg"), b"x").unwrap();
        std::fs::write(dir.join("steam-deadlock.jpg"), b"x").unwrap();
        let mut games = vec![g("Riot", "VALORANT", "icon"), g("Steam", "Deadlock", "cover"), g("Xbox", "Minecraft Launcher", "icon")];
        apply_cached_covers(&mut games, &dir);
        assert_eq!((games[0].art_kind.as_str(), games[0].art.ends_with("riot-valorant.jpg")), ("cover", true));
        assert!(games[1].art.ends_with("Deadlock.ico"), "a launcher cover is kept");
        assert_eq!(games[2].art_kind, "icon", "no download yet: icon stays");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
