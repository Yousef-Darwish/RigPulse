<h1 align="center">RigPulse</h1>

<p align="center">
  A lightweight, ad-free game performance monitor for Windows.<br>
  It records every game you play and tells you in plain words what held your FPS back.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-0078D6?logo=windows&logoColor=white" alt="Windows">
  <img src="https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/UI-egui-4B8BBE" alt="egui">
  <img src="https://img.shields.io/badge/License-MIT-green" alt="MIT licence">
</p>

<p align="center">
  <img src=".github/screenshot-report.png" alt="A VALORANT session report: the verdict 'CPU / game engine', a CPU power-limit problem with its fix, frame-rate chart and statistics" width="100%">
</p>

<p align="center">
  <img src=".github/screenshot-performance.png" alt="The Performance page: live CPU, GPU and RAM cards with temperatures and clocks, and running programs split into Apps and Background" width="100%">
</p>

RigPulse is two small native programs written in Rust: a background **collector** that records games while they run, and a **window** that shows live readings and session reports. It reads Windows' own counters and event traces, so it needs no kernel driver and injects nothing into games. Everything is stored as plain CSV and JSON files on your PC. There are no ads, no accounts and no telemetry.

It was built as a lighter alternative to Electron-based optimiser apps, after one of them blamed the GPU when the real limit was the CPU's power cap.

## Features

- **Automatic game detection:** finds installed games from Steam, Riot, Epic, EA, Ubisoft, Battle.net, GOG and Xbox, and starts recording when one opens a window. Extra games can be added by exe name.
- **Real frame times:** FPS, 1% and 0.1% lows and stutters from DXGI present events (the same source PresentMon uses).
- **Plain-language verdict:** every session gets a "what limited FPS" headline (CPU, GPU, power limit, heat, RAM or network) with a fix for each problem.
- **Session reports:** stacked charts on one time line, statistics, comparison with your previous session of the same game, an alert history and the busiest background apps. Chart lines turn green, orange or red at the same limits as the numbers. **Copy** and **Download** save the whole report as text, for example to share or to give to an AI.
- **Live Performance page:** CPU, GPU and RAM cards with load, temperature, clocks, VRAM and cached memory; every CPU core with performance/efficient labels and a single-core bottleneck check; programs split into Apps and Background, sorted by CPU or memory.
- **System page:** your exact hardware: PC model, CPU cores, RAM sticks and speed, GPUs, screens and refresh rates, mice, keyboards, controllers, drives, Wi-Fi band and signal, and power source, with tips such as "screen set below its highest refresh rate".
- **Ratings that fit your PC:** green, orange and red are worked out from your hardware. FPS is rated against your screen's refresh rate and RAM by the gigabytes left free, so 120 FPS counts as great on a 60 Hz screen but short of smooth on 240 Hz.
- **Game library:** your games as cover cards with play counts and a per-game *Record* switch. Covers come from the launchers' own files, or are downloaded once if a launcher keeps none.
- **Game-time actions:** optionally closes chosen apps (such as OneDrive) while a game runs and reopens them afterwards. Apps with a window are asked to close politely and are left alone if they don't.
- **Optional add-ons:** off until you turn them on. Wi-Fi auto-reset turns Wi-Fi off and on again (like the Wi-Fi switch in Windows Settings) when neither your router nor the internet has answered for 1.5 seconds, even if Windows still shows Wi-Fi as connected.
- **Proper Windows install:** a per-user Setup with no admin prompt, listed in Installed apps with an uninstaller. The window checks GitHub for updates once a day and installs them on request.
- **Small footprint:** the idle collector checks for a game every 2 seconds and uses about 7 MB of memory. The window's live readings run only while Home (CPU, GPU and RAM) or the Performance page (everything) is open.

## Documentation

| Guide | For | Covers |
| --- | --- | --- |
| [Data format](docs/DATA_FORMAT.md) | Anyone analysing sessions, including AI agents | Every file and column, the summary fields, and how the verdict is worked out |
| [Install guide](docs/INSTALL.md) | Windows release users | Setup, enabling FPS capture, updates, uninstalling |
| [Changelog](CHANGELOG.md) | Everyone | What changed in each release |

## How it works

<p align="center">
  <img src="docs/diagrams/how-it-works.svg" alt="How RigPulse works: the game sends ETW present events to the collector, which writes CSV and JSON to the RigPulse folder; the window reads it and saves settings; the collector pings the router and 1.1.1.1; the window fetches missing covers from the Microsoft Store catalogue and Steam" width="70%">
</p>

The two programs never talk directly: the collector writes files and the window reads them, so old sessions stay viewable when the collector is off.

<p align="center">
  <img src="docs/diagrams/play-sequence.svg" alt="What happens when you play: the collector checks for a game every 2 s; the game opens a window; the collector writes meta.json and a row per second to samples.csv and closes apps from your list; the game exits; the collector writes summary.json, reopens closed apps and deletes old sessions" width="70%">
</p>

| Measurement | Windows source |
| --- | --- |
| Frames, FPS, lows, stutters | ETW DXGI present events |
| CPU load, cores, clock, limits | Performance counters (PDH), `% Processor Utility` and `% Performance Limit` |
| CPU package power | Windows Energy Meter |
| CPU temperature (Performance page) | Thermal zone counter |
| GPU | NVML on NVIDIA (load, temperature, clocks, power, throttling, VRAM); Windows GPU counters on other cards (load and VRAM) |
| Ping | ICMP to your router and 1.1.1.1 |
| Programs | Process list and process times |

## Getting started

### Download

Download `RigPulse-Setup-<version>.exe` from [Releases](https://github.com/Yousef-Darwish/RigPulse/releases) and run it. It installs for your account only (no admin prompt), starts the collector and adds RigPulse to the Start menu. The [install guide](docs/INSTALL.md) has the details. The rest of this section is for building from source.

### Requirements

- Windows 11, 64-bit. Windows 10 64-bit should work but hasn't been tested.
- [Rust](https://rustup.rs) (stable, MSVC toolchain) to build from source.
- Optional: an NVIDIA GPU for GPU temperature, clocks, power and throttle reasons.

### Build

```powershell
git clone https://github.com/Yousef-Darwish/RigPulse.git
cd RigPulse
cargo build --release
```

The two programs are `target\release\rigpulse.exe` (the window) and `target\release\rigpulse-agent.exe` (the collector).

> [!TIP]
> To keep build output outside the project folder, create `.cargo\config.toml` with `[build]` and `target-dir = "C:/path/to/build"`. The file is ignored by git.

### Install and run (from source)

1. Start `rigpulse.exe`.
2. Click **Install & start**. This copies both programs to `%USERPROFILE%\RigPulse\bin`, adds a Startup shortcut for the collector and a Start menu shortcut for the window, and starts the collector. No admin rights are needed.
3. For FPS, click **Allow FPS capture** once. It shows one admin prompt and adds your account to the built-in *Performance Log Users* group, which lets the collector read frame events without running as admin. Sign out and back in afterwards.
4. Play a game. The sidebar shows **• Recording**, and the report appears under **Sessions** when the game closes.

### Test

```powershell
cargo test --workspace
```

GitHub Actions runs the build, the tests and Clippy (warnings fail the build) on every push.

### Release

Bump `version` in `Cargo.toml`, commit, then push a matching tag:

```powershell
git tag v0.3.0
```

```powershell
git push origin v0.3.0
```

The [Release workflow](.github/workflows/release.yml) tests and builds both exes with their icon and version details, builds `RigPulse-Setup-<version>.exe` with [Inno Setup](https://jrsoftware.org/isinfo.php) from [`installer/rigpulse.iss`](installer/rigpulse.iss), writes `SHA256SUMS.txt`, and puts both on a **draft** release to check and publish. Code signing through SignPath switches on once the repository variable `SIGNPATH_ORGANIZATION_ID` and the secret `SIGNPATH_API_TOKEN` are set.

## Configuration

Settings are changed on the **Settings** page and saved to `%USERPROFILE%\RigPulse\config.json`. The collector picks up changes within about 2 seconds. Missing settings use the default.

| Setting | Default | What it does |
| --- | --- | --- |
| `auto_detect` | `true` | Record games found in launcher install folders |
| `games` | VALORANT, League of Legends, CS2, Apex Legends, Fortnite exe names | Extra exe names that start a session (also a fallback when anti-cheat hides a game's folder) |
| `ignore` | empty | Exe names never recorded |
| `close_during_game` | empty | Apps to close while a game runs |
| `reopen_after_game` | `true` | Reopen those apps when the game exits |
| `features` | all on | `fps`, `game_threads`, `gpu`, `ping`, `background_apps`; anything turned off isn't measured at all |
| `sample_secs` | `1` | Seconds between rows (1, 2 or 5) |
| `keep_days` | `90` | Delete sessions older than this (0 = keep forever) |
| `max_storage_mb` | `500` | Delete the oldest sessions past this total size (0 = no limit) |
| `download_covers` | `true` | Let the window fetch a cover for games whose launcher keeps none |
| `check_updates` | `true` | Let the window ask GitHub once a day for a newer RigPulse (Setup-installed copies only) |
| `addons.wifi_reset` | `false` | Wi-Fi auto-reset (the **Add-ons** page). The collector pings about four times a second while it's on |

## Usage

**Window**

| Page | Shows |
| --- | --- |
| Home | Recommended fixes from your sessions, your last session, live CPU/RAM/GPU bars |
| Live | The game being recorded: FPS, component gauges and charts |
| Performance | Live CPU, GPU and RAM cards; click the CPU card for every core; Apps and Background programs |
| Sessions | Every session by month, with filter and search; opens the report. **Copy** and **Download** save a report as text |
| Library | Your games, covers, play counts and *Record* switches; **Rescan now** finds new games |
| System | Your hardware, how RigPulse rates numbers on it, and setup tips |
| Add-ons | Optional extras, all off by default: Wi-Fi auto-reset (turns Wi-Fi off and on after 1.5 s with no reply) |
| Settings | Collector, games, what to track, apps to close, storage |

`rigpulse.exe --page <name>` opens straight on a page: `home`, `live`, `performance`, `sessions`, `report`, `library`, `system`, `addons` or `settings`.

**Collector commands**

| Command | Does |
| --- | --- |
| `rigpulse-agent.exe --install` / `--uninstall` | What the window's install and remove buttons run. Uninstalling keeps your data. In a copy installed by Setup, `--install` only adds the Startup shortcut and starts the collector |
| `rigpulse-agent.exe --stop` | Stops running collectors and reopens apps they closed (Setup runs it before replacing files) |
| `rigpulse-agent.exe --allow-fps "DOMAIN\user"` | Adds the account to *Performance Log Users* (needs admin; the window runs it through the admin prompt) |
| `rigpulse-agent.exe --reanalyze` | Rebuilds every session report with the current rules |
| `rigpulse-agent.exe --probe <pid>` | Prints 5 seconds of sensor readings for one process |

## Troubleshooting

| Problem | Cause and fix |
| --- | --- |
| No FPS in reports | Frame events need *Performance Log Users* membership or admin. Click **Allow FPS capture**, then sign out and back in. OpenGL games and some Vulkan games don't send DXGI events, so they have no FPS |
| Windows blocks `rigpulse.exe` with no "Run anyway" | Smart App Control blocks unsigned apps it doesn't know. The builds aren't code-signed yet. Turning Smart App Control off is your own decision; RigPulse doesn't do it |
| No GPU temperature | Temperature, clocks and power come from NVIDIA's NVML. Other GPUs show load and VRAM only |
| No CPU temperature | It comes from Windows' thermal zone counter, which some PCs don't provide |
| A game isn't detected | Add its exe name under Settings › Games, or check it isn't on the ignore list |
| Window opened but the collector shows "off" | Click **Install & start**, or run `rigpulse-agent.exe --install` |

## Project structure

<p align="center">
  <img src="docs/diagrams/repo-structure.svg" alt="Repository structure: agent, ui, docs and .github folders; ui contains the pages and the Inter fonts; agent and ui both use common" width="100%">
</p>

| Folder | Purpose |
| --- | --- |
| [`common/`](common) | Shared by both programs: data files, settings, game library scan, analysis |
| [`agent/`](agent) | The collector: game detection, sensors, frame times, ping, app closing, install, Wi-Fi auto-reset |
| [`ui/`](ui) | The window: pages, theme, widgets, charts, live monitor, hardware detection |
| [`docs/`](docs) | Install and data format guides, and the README diagrams ([`docs/diagrams/`](docs/diagrams), Mermaid sources in `src/`) |

<details>
<summary>Files</summary>

| File | What it does |
| --- | --- |
| [`common/src/lib.rs`](common/src/lib.rs) | Data folder, PC and GPU names, `caps.json` |
| [`common/src/config.rs`](common/src/config.rs) | `config.json`, defaults, apps never suggested for closing |
| [`common/src/db.rs`](common/src/db.rs) | Session folders: writing samples, reading, clean-up |
| [`common/src/library.rs`](common/src/library.rs) | Launcher scan, `library.json`, covers on disk |
| [`common/src/report.rs`](common/src/report.rs) | Analysis: verdict, findings, stutters, alerts |
| [`common/src/hist.rs`](common/src/hist.rs) | Frame-time histogram for 1% and 0.1% lows |
| [`common/src/pdh.rs`](common/src/pdh.rs) | Windows performance counters, shared by both programs |
| [`common/src/procs.rs`](common/src/procs.rs) | Process list and per-process CPU and memory, shared by both programs |
| [`common/src/nvidia.rs`](common/src/nvidia.rs) | NVIDIA readings (NVML), shared by both programs |
| [`agent/src/main.rs`](agent/src/main.rs) | Collector loop, game detection, recording, commands |
| [`agent/src/frames.rs`](agent/src/frames.rs) | ETW frame-time trace |
| [`agent/src/sensors.rs`](agent/src/sensors.rs) | CPU, GPU and RAM sensors |
| [`agent/src/ping.rs`](agent/src/ping.rs) | Router and internet ping |
| [`agent/src/procs.rs`](agent/src/procs.rs) | Background apps, closing and reopening apps |
| [`agent/src/install.rs`](agent/src/install.rs) | Install, uninstall, FPS permission |
| [`agent/src/wifi_reset.rs`](agent/src/wifi_reset.rs) | Wi-Fi auto-reset add-on |
| [`ui/src/main.rs`](ui/src/main.rs) | Window, sidebar, data refresh |
| [`ui/src/theme.rs`](ui/src/theme.rs) | Colours, fonts, rating limits, cards |
| [`ui/src/widgets.rs`](ui/src/widgets.rs) | Drawn icons, rings, bars, badges, cover tiles |
| [`ui/src/charts.rs`](ui/src/charts.rs) | Session charts |
| [`ui/src/monitor.rs`](ui/src/monitor.rs) | Live readings for Home's bars and the Performance page |
| [`ui/src/system.rs`](ui/src/system.rs) | Hardware detection for the System page |
| [`ui/src/covers.rs`](ui/src/covers.rs) | Downloading missing game covers |
| [`ui/src/update.rs`](ui/src/update.rs) | Update check: latest release, download, checksum and signature |
| [`ui/src/net.rs`](ui/src/net.rs) | HTTPS downloads through Windows' WinINet |
| [`installer/`](installer) | Inno Setup script, wizard images, and the resource script for release builds |
| [`.github/workflows/`](.github/workflows) | CI (build, test, lint) and Release (Setup on a draft release) |
| [`ui/src/pages/`](ui/src/pages) | One file per page |
| [`ui/assets/`](ui/assets) | RigPulse icon and the Inter font, built into the window |

</details>

<details>
<summary>Full file tree</summary>

```
.
├── .github/                README screenshots; workflows/ ci.yml, release.yml
├── agent/
│   └── src/                frames, install, main, ping, procs, sensors, wifi_reset
├── common/
│   └── src/                config, db, hist, lib, library, nvidia, pdh, procs, report
├── docs/                   DATA_FORMAT.md, INSTALL.md, diagrams/
├── installer/              rigpulse.iss, resources.ps1, wizard images
├── ui/
│   ├── assets/             rigpulse.ico, rigpulse.png; fonts/ Inter-Regular.otf, Inter-SemiBold.otf, OFL.txt
│   └── src/
│       ├── pages/          addons, home, library, live, performance, sessions, settings, system
│       └── charts, covers, main, monitor, net, system, theme, update, widgets
├── CHANGELOG.md
├── Cargo.toml
├── LICENSE
└── README.md
```

</details>

## Privacy and security

- **No driver:** sensors come from Windows' own counters and event traces. RigPulse never loads a kernel driver, which also keeps it clear of anti-cheat.
- **Normal user rights:** the collector runs as you. Admin is asked for once, only to allow FPS capture.
- **No telemetry:** nothing about your sessions or PC leaves it. The collector's only network traffic is ping packets to your router and 1.1.1.1: once a second while recording, and about four times a second while the Wi-Fi auto-reset add-on is on. That add-on can also turn your Wi-Fi off and on.
- **Cover downloads:** the window fetches a cover only for games with none on disk, sending just the game's name (Microsoft Store catalogue) or Steam app id (Steam's image server). This can be turned off in Settings.
- **Update check:** the window asks GitHub's public API once a day for the latest release (no data about you is sent), and installs an update only when you click it, after checking its SHA-256 and signature. Turn it off in Settings.
- **Local data:** sessions, settings and covers are plain files in `%USERPROFILE%\RigPulse`; delete the folder to remove everything.
- **No scripts:** install, shortcuts and closing apps use Windows APIs directly; RigPulse launches no PowerShell or command prompt.

> [!NOTE]
> Releases aren't code-signed yet, so Windows SmartScreen warns on first run and Smart App Control may block them. Signing through SignPath is set up in the release workflow and switches on once the project is approved.

## Credits

- [Inter](https://rsms.me/inter/) by Rasmus Andersson and the Inter Project Authors, under the SIL Open Font License 1.1.
- Built with [eframe/egui](https://github.com/emilk/egui), [egui_plot](https://github.com/emilk/egui_plot), [windows-rs](https://github.com/microsoft/windows-rs), [ferrisetw](https://github.com/n4r1b/ferrisetw), [nvml-wrapper](https://github.com/rust-nvml/nvml-wrapper), [winreg](https://github.com/gentoo90/winreg-rs), [serde](https://serde.rs) and [image](https://github.com/image-rs/image).

## License

© 2026 Seorex. Released under the [MIT License](LICENSE). The bundled Inter font keeps its own licence ([OFL 1.1](ui/assets/fonts/OFL.txt)).
