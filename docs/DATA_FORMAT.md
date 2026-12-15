# RigPulse data format (schema 2)

Schema 2 added the `gpu_vram_gb` column at the end of `samples.csv` and `events` to `summary.json`. Schema-1 files (22 columns) are still valid; treat the missing column as empty.

RigPulse records game performance on Windows. This file tells a person or an AI agent how to read its data and diagnose problems. All files are plain text: CSV and JSON, UTF-8, no database.

## Where the data is

`C:\Users\<user>\RigPulse\` (the same folder as this file when copied there)

| Path | What it is |
|---|---|
| `config.json` | User settings (games, tracking switches, storage limits, optional add-ons) |
| `library.json` | Installed games found by the launcher scan: name, launcher, install folder, record on/off, artwork (`art`, `art_kind`: `cover`, `wide` or `icon`) and `steam_appid` for Steam games |
| `art\` | Covers the window downloaded once for games whose launcher keeps none (`<launcher>-<name>.jpg`, 600×900 at most), from the Microsoft Store catalogue or Steam. A `.none` file marks a game with no cover found; it is tried again after 30 days. Delete a file to fetch it again |
| `agent.status` | Line 1: last heartbeat (Unix ms), written every 10 s while idle and about every 5 s while recording. Line 2: `idle` or `recording <game>` |
| `caps.json` | What works on this PC: `fps_ok` (frame capture allowed), `gpu_source` (`nvml` = NVIDIA full detail, `pdh` = any GPU, usage only, `none`), `gpu_name`, `cpu_power`. Explains empty columns |
| `agent.log` | Collector log: start, game detected, session ended, apps closed or left running, Wi-Fi resets, errors. Over 1 MB it is renamed `agent.old.log` and a new one starts |
| `wifi-resets.log` | Only with the Wi-Fi auto-reset add-on: one line per reset, `<Unix ms> <network name>` |
| `bin\` | Only for copies built from source: the programs (`rigpulse.exe`, `rigpulse-agent.exe`) copied there by **Install & start**. RigPulse Setup installs into `%LOCALAPPDATA%\Programs\RigPulse` instead and removes an old `bin\` |
| `update\` | A downloaded update's `RigPulse-Setup-<version>.exe` while it waits for **Update to …**; deleted when the window next starts |
| `closed.json` | Only while a game runs: apps closed for it (`exe`, `path`), so they are reopened even if the collector stops mid-game. Deleted once they are reopened |
| `config.bad.json` | A copy of a `config.json` that couldn't be read (RigPulse used default settings instead). Fix it and copy it back, or delete it |
| `sessions\<id>\` | One folder per game session. `<id>` = start time in Unix ms |

## One session folder

| File | Written | Contents |
|---|---|---|
| `meta.json` | At start, again at end | Game, exe, how it was detected, PC specs, settings used |
| `samples.csv` | One row per sample (default every 1 s), appended live | The measurements, see below |
| `procs.csv` | Every 5 s | Top background apps by CPU |
| `summary.json` | When the game exits | Session averages, lows, limiter, findings |

A session with `end_ms: null` in `meta.json` and no `summary.json` is still recording, or was cut off by a crash. The collector closes cut-off sessions at their last sample the next time it starts, and writes their `summary.json` (lows estimated from the per-sample columns).

### `meta.json`

```json
{
  "schema": 2,
  "id": 1797260148178,
  "game": "VALORANT",
  "exe": "VALORANT-Win64-Shipping.exe",
  "exe_path": "C:\\Riot Games\\VALORANT\\live\\ShooterGame\\Binaries\\Win64\\VALORANT-Win64-Shipping.exe",
  "detected_by": "library:Riot",
  "start_ms": 1797260148178,
  "end_ms": 1797263748178,
  "sample_secs": 1,
  "features": { "fps": true, "game_threads": true, "gpu": true, "ping": true, "background_apps": true },
  "pc": { "cpu": "Intel(R) Core(TM) Ultra 9 275HX", "cpu_threads": 24, "gpu": "NVIDIA GeForce RTX ...", "ram_gb": 31.4 }
}
```

`detected_by` is `library:<launcher>` (found by the install-folder scan) or `list` (matched by exe name in `config.json`). A `false` feature means that sensor was off; its CSV columns are empty.

### `samples.csv`

The first line is the header. An **empty cell means "not measured"** (sensor off, unavailable, or no data that second). It never means zero.

| Column | Unit | Meaning |
|---|---|---|
| `t_ms` | Unix ms | Time of the sample |
| `fps` | frames/s | Frames presented since the previous sample ÷ elapsed time |
| `low1_fps` | frames/s | 1% low over the **last 60 s**: 1000 ÷ 99th-percentile frame time |
| `low01_fps` | frames/s | 0.1% low over the last 60 s |
| `ft_max_ms` | ms | Longest single frame since the previous sample (stutter indicator) |
| `cpu_pct` | % | Whole CPU, as Task Manager shows it (Windows "% Processor Utility", scales with clock speed) |
| `core_max_pct` | % | Busiest logical core |
| `game_thread_pct` | % of one core | Busiest thread of the game process. Near 100 = that thread limits FPS (CPU-bound) |
| `game_cpu_pct` | % of all cores | The whole game process |
| `cpu_mhz` | MHz | Actual average CPU clock |
| `cpu_w` | W | CPU package power (RAPL, from the Windows Energy Meter) |
| `cpu_limit_pct` | % | Windows "% Performance Limit". 100 = not limited; lower = firmware is limiting the CPU |
| `gpu_pct` | % | GPU usage (any GPU; on non-NVIDIA cards from the Windows 3D-engine counter) |
| `gpu_c` | °C | GPU temperature (NVIDIA only) |
| `gpu_mhz` | MHz | GPU graphics clock (NVIDIA only) |
| `gpu_w` | W | GPU board power (NVIDIA only) |
| `gpu_reasons` | bit flags | NVIDIA throttle reasons, see below (NVIDIA only) |
| `ram_pct` | % | System memory in use |
| `ram_gb` | GB | System memory in use |
| `ping_gw_ms` | ms | Ping to the router (the PC↔router link, i.e. Wi-Fi) |
| `ping_net_ms` | ms | Ping to 1.1.1.1 (the internet). Empty with ping on = no reply (loss) |
| `fg` | 0/1 | 1 = the game window was in front |
| `gpu_vram_gb` | GB | GPU memory in use (NVIDIA only; schema 2+) |

`gpu_reasons` bits (NVIDIA NVML): `1` GPU idle · `4` software power cap · `8` hardware slowdown · `32` software thermal · `64` hardware thermal · `128` hardware power brake. Several can be set at once (add them up).

Example:

```csv
t_ms,fps,low1_fps,low01_fps,ft_max_ms,cpu_pct,core_max_pct,game_thread_pct,game_cpu_pct,cpu_mhz,cpu_w,cpu_limit_pct,gpu_pct,gpu_c,gpu_mhz,gpu_w,gpu_reasons,ram_pct,ram_gb,ping_gw_ms,ping_net_ms,fg,gpu_vram_gb
1797260153122,241.0,168.4,121.9,11.20,38.5,97.0,96.1,9.40,2130,35.2,100,34,64,1650,48.3,4,71,22.30,3,11,1,2.10
```

### `procs.csv`

```csv
t_ms,cpu_pct,process
1797260155122,4.2,OneDrive
```

`cpu_pct` is % of all cores over the last 5 s. Up to 6 rows per timestamp; the game itself is excluded.

### `summary.json`

Written once when the game exits. Built from **analysed seconds only**: game in front, and rendering at 20+ FPS when FPS is available (this leaves out alt-tab, menus while minimised and loading screens). Key fields:

| Field | Meaning |
|---|---|
| `duration_s`, `analysed_s` | Session length and the part that was analysed, in seconds |
| `fps_avg`, `low1`, `low01` | Over every frame of the analysed time when `lows_exact` is true |
| `stutter_count`, `stutter_times` | Samples (seconds, at 1-second sampling) with a frame over 2.5× the typical frame time and over 25 ms. `stutter_times` keeps the first 50 |
| `game_thread_p90` | 90th percentile of `game_thread_pct` |
| `cpu_mhz_p50`, `cpu_mhz_peak` | Typical in-game clock vs. what the CPU reached at other times: the 98th percentile of the whole session (menus included), so one brief spike doesn't count |
| `cpu_w_p50`, `cpu_w_peak` | Same for CPU power |
| `cpu_avg`, `core_max_avg`, `gpu_avg`, `gpu_temp_max`, `gpu_w_p50`, `ram_max` | Averages, highest values and the median GPU power over the analysed time |
| `ping_gw_p50/p99`, `ping_net_p50/p99`, `ping_loss_pct` | Network. Loss only counts targets that answered at least once (many routers never answer pings) |
| `limiter` | One-line verdict on what limited FPS. Says "GPU not measured" when the GPU column is empty |
| `findings[]` | `{severity: Good/Info/Warn/Bad, title, detail, fix}` sorted worst first |
| `events[]` | Alert history: `{kind, severity, title, detail, start_t, end_t}` (Unix ms). Kinds: `fps_drop` (below 70% of the typical FPS for 10 s+), `stutter` (3+ stutters within 20 s), `ram` (at or above the nearly-full limit for this PC for 30 s+: less than 8% of RAM, or 1 GB, left free; 90% when the RAM size is unknown), `ping_local` (router ping 30 ms+ or no reply for 2 s+), `ping_net` (internet ping at least 3× typical and 60 ms+ for 2 s+ while the router was fine), `cpu_power` (clock under 75% of peak while drawing at least 90% of its typical power, for 60 s+), `gpu_thermal` (NVIDIA thermal throttling for 10 s+). Same-kind alerts under 2 minutes apart are merged |
| `gpu_vram_peak` | Highest VRAM use in GB |

`rigpulse-agent.exe --reanalyze` rebuilds every `summary.json` with the current rules (useful after an update).

## How to diagnose (rules RigPulse itself uses)

Use rows with `fg = 1` and `fps >= 20` (with no FPS data at all, every row with `fg = 1`). "Typical" means the median.

**The verdict (`limiter`)**

| Pattern | Verdict |
|---|---|
| `fps` flat: the 90th percentile within 3% of a median above 30 | FPS cap (not a problem) |
| average `gpu_pct` ≥ 90 | GPU-bound. Normal; lower graphics settings for more FPS |
| average `gpu_pct` < 85 and `game_thread_pct` (90th percentile) ≥ 80 or average `core_max_pct` ≥ 85 | CPU-bound on the game's main thread |
| average `gpu_pct` < 85 otherwise | CPU or game engine (the GPU has headroom) |
| average `gpu_pct` 85–90 | Balanced |
| `gpu_pct` empty | "Likely CPU" when the CPU is busy as above, else "Not enough data" |

**Findings**

| Pattern | Finding |
|---|---|
| Typical `cpu_mhz` under 75% of `cpu_mhz_peak` while `cpu_w` stays flat, **or** 20%+ of play under 75% of peak while drawing at least 90% of typical power | CPU held back by its **power limit** (Bad when the CPU side limits FPS, else Warn). On laptops, raise the power mode (e.g. PredatorSense Turbo) |
| `cpu_limit_pct` under 99 in more than 20% of play | Firmware performance limit (often thermal) |
| `gpu_reasons` has 8/32/64 in more than 10% of the seconds with `gpu_pct` ≥ 80 | GPU thermal throttling |
| `gpu_reasons` has 4 in more than 30% of the seconds with `gpu_pct` ≥ 80, over at least a minute of them | GPU at its power limit (Info; normal on laptops) |
| `gpu_c` reached 87 °C | GPU running hot |
| 2+ stutters per 10 minutes (6+ = Bad) | Stutters (single long frames). Line them up with `ping_*`, `procs.csv` and `ram_pct` |
| Router ping 99th percentile over 30 ms, or 3+ episodes of 30 ms+ or no reply (6+ or the high 99th percentile = Bad) | Local network problem (PC↔router, usually Wi-Fi) |
| Internet ping 99th percentile over 3× typical and over 60 ms, router fine | Internet/ISP problem |
| More than 1% of pings got no reply (counting only targets that answered at least once) | Packet loss |
| `ram_pct` reached the nearly-full limit for this PC (less than 8%, or 1 GB, of RAM free; 92% on a 32 GB PC, 87.5% on 8 GB) | RAM nearly full: memory pressure; check `procs.csv` |
| A background app averaged 2%+ CPU | Busy background app (Info; up to 3 named) |

## Reading tips for agents

- Load `samples.csv` with any CSV reader; treat empty cells as missing (NaN), not 0.
- Time since start: `(t_ms - meta.start_ms) / 1000`.
- An hour at 1-second samples is about 3,600 rows (about 0.4 MB), so a whole session fits in memory.
- Compare sessions with `summary.json` first; open `samples.csv` only to explain a finding.
- When summarising for the user, quote the `limiter`, then the worst findings, with the times of the spikes.
