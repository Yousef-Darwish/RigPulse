//! Plain-file storage, no database engine. Each session is a folder `<data>\sessions\<id>\`:
//! `meta.json` (game, times, PC, settings), `samples.csv` (header + one row per sample, append-only),
//! `procs.csv` (background apps), `summary.json` (written when the session ends).
//! The collector keeps the CSV files open and appends one line per sample; the UI reads by byte offset.
//! Format reference for people and agents: docs/DATA_FORMAT.md.

use crate::config::Features;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

/// 2 = added `gpu_vram_gb` as the last column. Schema-1 files (22 columns) still read.
pub const SCHEMA: u32 = 2;
pub const SAMPLE_HEADER: &str = "t_ms,fps,low1_fps,low01_fps,ft_max_ms,cpu_pct,core_max_pct,game_thread_pct,game_cpu_pct,\
cpu_mhz,cpu_w,cpu_limit_pct,gpu_pct,gpu_c,gpu_mhz,gpu_w,gpu_reasons,ram_pct,ram_gb,ping_gw_ms,ping_net_ms,fg,gpu_vram_gb\n";
pub const PROCS_HEADER: &str = "t_ms,cpu_pct,process\n";

/// One sample. `None` = sensor off or unavailable (empty CSV cell).
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub t: i64,
    pub fps: Option<f64>,
    pub low1: Option<f64>,
    pub low01: Option<f64>,
    pub ft_max: Option<f64>,
    /// CPU % as Task Manager shows it (Processor Utility).
    pub cpu: Option<f64>,
    /// Busiest logical core, % busy.
    pub core_max: Option<f64>,
    /// Busiest single thread of the game, % of one core.
    pub game_thread: Option<f64>,
    /// Whole game process, % of all cores.
    pub game_cpu: Option<f64>,
    pub cpu_mhz: Option<f64>,
    pub cpu_w: Option<f64>,
    /// Windows "% Performance Limit": 100 = not limited.
    pub cpu_limit: Option<f64>,
    pub gpu: Option<f64>,
    pub gpu_temp: Option<f64>,
    pub gpu_mhz: Option<f64>,
    pub gpu_w: Option<f64>,
    pub gpu_reasons: Option<i64>,
    pub ram: Option<f64>,
    pub ram_used_gb: Option<f64>,
    pub ping_gw: Option<f64>,
    pub ping_net: Option<f64>,
    pub fg: bool,
    /// GPU memory in use, GB (NVIDIA only).
    pub gpu_vram_gb: Option<f64>,
}

fn n(v: Option<f64>, digits: usize) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.digits$}"),
        _ => String::new(),
    }
}

impl Sample {
    /// Precision per column is the smallest that keeps the value meaningful, to keep files small.
    pub fn to_line(&self) -> String {
        format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            self.t, n(self.fps, 1), n(self.low1, 1), n(self.low01, 1), n(self.ft_max, 2), n(self.cpu, 1),
            n(self.core_max, 1), n(self.game_thread, 1), n(self.game_cpu, 2), n(self.cpu_mhz, 0), n(self.cpu_w, 1),
            n(self.cpu_limit, 0), n(self.gpu, 0), n(self.gpu_temp, 0), n(self.gpu_mhz, 0), n(self.gpu_w, 1),
            self.gpu_reasons.map(|r| r.to_string()).unwrap_or_default(), n(self.ram, 0), n(self.ram_used_gb, 2),
            n(self.ping_gw, 0), n(self.ping_net, 0), self.fg as u8, n(self.gpu_vram_gb, 2)
        )
    }

    pub fn from_line(line: &str) -> Option<Sample> {
        let v: Vec<&str> = line.trim_end().split(',').collect();
        if v.len() != 22 && v.len() != 23 {
            return None;
        }
        let f = |i: usize| v[i].parse::<f64>().ok();
        Some(Sample {
            t: v[0].parse().ok()?, // the header row fails here and is skipped
            fps: f(1),
            low1: f(2),
            low01: f(3),
            ft_max: f(4),
            cpu: f(5),
            core_max: f(6),
            game_thread: f(7),
            game_cpu: f(8),
            cpu_mhz: f(9),
            cpu_w: f(10),
            cpu_limit: f(11),
            gpu: f(12),
            gpu_temp: f(13),
            gpu_mhz: f(14),
            gpu_w: f(15),
            gpu_reasons: v[16].parse().ok(),
            ram: f(17),
            ram_used_gb: f(18),
            ping_gw: f(19),
            ping_net: f(20),
            fg: v[21] == "1",
            gpu_vram_gb: v.get(22).and_then(|x| x.parse().ok()),
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PcInfo {
    pub cpu: String,
    pub cpu_threads: usize,
    pub gpu: String,
    pub ram_gb: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub schema: u32,
    pub id: i64,
    pub game: String,
    pub exe: String,
    pub exe_path: String,
    /// "library:<launcher>" or "list"
    pub detected_by: String,
    pub start_ms: i64,
    pub end_ms: Option<i64>,
    pub sample_secs: u64,
    pub features: Features,
    pub pc: PcInfo,
    #[serde(skip)]
    pub summary: Option<String>,
}

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}

pub fn open_rw() -> io::Result<Store> {
    let root = crate::data_dir().join("sessions");
    fs::create_dir_all(&root)?;
    Ok(Store { root })
}

impl Store {
    fn dir(&self, sid: i64) -> PathBuf {
        self.root.join(sid.to_string())
    }
    fn write_meta(&self, s: &Session) -> io::Result<()> {
        let tmp = self.dir(s.id).join("meta.json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(s).unwrap_or_default())?;
        fs::rename(tmp, self.dir(s.id).join("meta.json"))
    }
    fn read_meta(&self, sid: i64) -> Option<Session> {
        serde_json::from_str(&fs::read_to_string(self.dir(sid).join("meta.json")).ok()?).ok()
    }
}

/// Open files for one recording session. One `write` call per sample; no reopen, no buffering delay.
pub struct SessionWriter {
    samples: File,
    procs: File,
}

impl SessionWriter {
    pub fn write_sample(&mut self, s: &Sample) -> io::Result<()> {
        self.samples.write_all(s.to_line().as_bytes())
    }
    pub fn write_procs(&mut self, t: i64, procs: &[(String, f64)]) -> io::Result<()> {
        if procs.is_empty() {
            return Ok(());
        }
        let text: String = procs.iter().map(|(n, c)| format!("{t},{c:.1},{}\n", n.replace(',', " "))).collect();
        self.procs.write_all(text.as_bytes())
    }
}

/// Creates the session folder and files. `meta.id` and `meta.schema` are set here.
pub fn start_session(st: &Store, mut meta: Session) -> io::Result<(i64, SessionWriter)> {
    meta.id = meta.start_ms;
    meta.schema = SCHEMA;
    fs::create_dir_all(st.dir(meta.id))?;
    st.write_meta(&meta)?;
    let open = |name: &str, header: &str| -> io::Result<File> {
        let mut f = OpenOptions::new().create(true).append(true).open(st.dir(meta.id).join(name))?;
        f.write_all(header.as_bytes())?;
        Ok(f)
    };
    let w = SessionWriter { samples: open("samples.csv", SAMPLE_HEADER)?, procs: open("procs.csv", PROCS_HEADER)? };
    Ok((meta.id, w))
}

pub fn end_session(st: &Store, id: i64, end_ms: i64, summary_json: &str) -> io::Result<()> {
    fs::write(st.dir(id).join("summary.json"), summary_json)?;
    let mut m = st.read_meta(id).ok_or_else(|| io::Error::other("missing meta"))?;
    m.end_ms = Some(end_ms);
    st.write_meta(&m)
}

/// Sessions left open by a crash or power loss get closed at their last sample, with a summary built from
/// the stored samples (lows are estimated: the per-frame histogram only exists while recording).
pub fn close_orphans(st: &Store) -> io::Result<()> {
    for s in metas(st)? {
        if s.end_ms.is_none() {
            let samples = samples(st, s.id)?;
            let last = samples.last().map_or(s.start_ms, |x| x.t);
            let top = top_procs(st, s.id, 8).unwrap_or_default();
            let summary = crate::report::summarize(&samples, None, &top);
            end_session(st, s.id, last, &serde_json::to_string_pretty(&summary).unwrap_or_default())?;
        }
    }
    Ok(())
}

/// Written to a temporary file and renamed over the old one, so the window never reads half a file (which it
/// would show as "Collector off").
pub fn heartbeat(st: &Store, status: &str) -> io::Result<()> {
    let p = st.root.parent().unwrap_or(&st.root).join("agent.status");
    let tmp = p.with_extension("status.tmp");
    fs::write(&tmp, format!("{}\n{status}", crate::now_ms()))?;
    fs::rename(tmp, p)
}

pub fn agent_status(st: &Store) -> Option<(i64, String)> {
    let p = st.root.parent().unwrap_or(&st.root).join("agent.status");
    let s = fs::read_to_string(p).ok()?;
    let (t, status) = s.split_once('\n')?;
    Some((t.trim().parse().ok()?, status.trim().to_string()))
}

/// Reads samples from byte `offset` onwards; returns them and the new offset (only whole lines are consumed).
pub fn read_samples(st: &Store, sid: i64, offset: u64) -> io::Result<(Vec<Sample>, u64)> {
    let mut f = match File::open(st.dir(sid).join("samples.csv")) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((vec![], offset)),
        Err(e) => return Err(e),
    };
    f.seek(SeekFrom::Start(offset))?;
    let mut buf = String::new();
    f.read_to_string(&mut buf)?;
    let complete = buf.rfind('\n').map_or(0, |i| i + 1);
    let samples = buf[..complete].lines().filter_map(Sample::from_line).collect();
    Ok((samples, offset + complete as u64))
}

/// Every sample of a session, oldest first.
pub fn samples(st: &Store, sid: i64) -> io::Result<Vec<Sample>> {
    Ok(read_samples(st, sid, 0)?.0)
}

/// Modified time of the sessions folder. Windows updates it when a session folder is added or removed, so the
/// UI can skip re-reading every session when nothing changed.
pub fn sessions_stamp(st: &Store) -> Option<std::time::SystemTime> {
    fs::metadata(&st.root).and_then(|m| m.modified()).ok()
}

/// Newest first. `summary` is filled in for finished sessions.
pub fn sessions(st: &Store, limit: i64) -> io::Result<Vec<Session>> {
    list(st, limit, true)
}

/// Every session's details without its summary (clean-up and crash recovery need no more).
fn metas(st: &Store) -> io::Result<Vec<Session>> {
    list(st, i64::MAX, false)
}

fn list(st: &Store, limit: i64, with_summary: bool) -> io::Result<Vec<Session>> {
    let mut ids: Vec<i64> = fs::read_dir(&st.root)?.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok()).collect();
    ids.sort_unstable_by(|a, b| b.cmp(a));
    Ok(ids
        .into_iter()
        .take(limit.max(0) as usize)
        .filter_map(|id| {
            let mut s = st.read_meta(id)?;
            if with_summary {
                s.summary = fs::read_to_string(st.dir(id).join("summary.json")).ok();
            }
            Some(s)
        })
        .collect())
}

/// Average and peak CPU % per process name over a session, highest average first.
pub fn top_procs(st: &Store, sid: i64, n: i64) -> io::Result<Vec<(String, f64, f64)>> {
    let text = fs::read_to_string(st.dir(sid).join("procs.csv")).unwrap_or_default();
    let mut agg: std::collections::HashMap<String, (f64, f64)> = Default::default();
    let mut snapshots = std::collections::HashSet::new();
    for line in text.lines() {
        let mut p = line.splitn(3, ',');
        let (Some(t), Some(c), Some(name)) = (p.next(), p.next(), p.next()) else { continue };
        let Ok(c) = c.parse::<f64>() else { continue }; // skips the header
        snapshots.insert(t.to_string());
        let e = agg.entry(name.to_string()).or_default();
        e.0 += c;
        e.1 = e.1.max(c);
    }
    // Average over all snapshots, so an app seen once doesn't look busy.
    let total = snapshots.len().max(1) as f64;
    let mut v: Vec<(String, f64, f64)> = agg.into_iter().map(|(k, (sum, max))| (k, sum / total, max)).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(n.max(0) as usize);
    Ok(v)
}

pub fn delete_session(st: &Store, sid: i64) -> io::Result<()> {
    fs::remove_dir_all(st.dir(sid))
}

fn dir_bytes(p: &std::path::Path) -> u64 {
    fs::read_dir(p).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0)
}

/// Total size of all sessions in bytes, and the session count.
pub fn storage(st: &Store) -> (u64, usize) {
    let ids: Vec<PathBuf> = fs::read_dir(&st.root).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    (ids.iter().map(|p| dir_bytes(p)).sum(), ids.len())
}

/// Deletes finished sessions older than `keep_days`, then the oldest ones until under `max_mb`. Returns how many.
pub fn prune(st: &Store, keep_days: u32, max_mb: u64) -> usize {
    let Ok(mut all) = metas(st) else { return 0 };
    all.retain(|s| s.end_ms.is_some());
    all.sort_by_key(|s| s.start_ms); // oldest first
    let mut removed = 0;
    if keep_days > 0 {
        let cutoff = crate::now_ms() - keep_days as i64 * 86_400_000;
        for s in all.iter().filter(|s| s.start_ms < cutoff) {
            if delete_session(st, s.id).is_ok() {
                removed += 1;
            }
        }
        all.retain(|s| s.start_ms >= cutoff);
    }
    if max_mb > 0 {
        let limit = max_mb * 1024 * 1024;
        let mut total = storage(st).0;
        for s in &all {
            if total <= limit {
                break;
            }
            let size = dir_bytes(&st.dir(s.id));
            if delete_session(st, s.id).is_ok() {
                total = total.saturating_sub(size);
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_line_round_trip() {
        let s = Sample { t: 1_700_000_000_123, fps: Some(143.96), cpu: Some(41.25), gpu_reasons: Some(4), fg: true, gpu_vram_gb: Some(6.5), ..Default::default() };
        let line = s.to_line();
        assert_eq!(line.matches(',').count() + 1, SAMPLE_HEADER.trim_end().split(',').count());
        let back = Sample::from_line(&line).unwrap();
        assert_eq!(back.t, s.t);
        assert_eq!(back.fps, Some(144.0)); // stored with 1 decimal: "144.0"
        assert_eq!(back.cpu, Some(41.2));
        assert_eq!(back.gpu_reasons, Some(4));
        assert!(back.fg);
        assert_eq!(back.gpu_vram_gb, Some(6.5));
        assert_eq!(back.ping_gw, None, "empty cell = not measured");
        assert!(Sample::from_line(SAMPLE_HEADER).is_none(), "header row is skipped");
    }

    #[test]
    fn schema_1_rows_still_read() {
        // 22 columns, before gpu_vram_gb was added.
        let line = "1700000000000,60.0,50.0,40.0,20.00,30.0,50.0,40.0,5.00,3200,25.0,100,80,70,1800,90.0,4,55,8.00,3,20,1";
        let s = Sample::from_line(line).unwrap();
        assert_eq!(s.fps, Some(60.0));
        assert!(s.fg);
        assert_eq!(s.gpu_vram_gb, None);
    }
}
