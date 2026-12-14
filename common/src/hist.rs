//! Fixed-size frame-time histogram: 0.1 ms bins up to 250 ms. Constant memory for any session length.

const BIN_MS: f64 = 0.1;
const BINS: usize = 2500;

#[derive(Clone)]
pub struct FrameHist {
    bins: Vec<u32>,
    count: u64,
    sum_ms: f64,
}

impl Default for FrameHist {
    fn default() -> Self {
        Self { bins: vec![0; BINS + 1], count: 0, sum_ms: 0.0 }
    }
}

impl FrameHist {
    pub fn add(&mut self, ms: f64) {
        if !(ms > 0.0) {
            return;
        }
        let i = ((ms / BIN_MS) as usize).min(BINS);
        self.bins[i] += 1;
        self.count += 1;
        self.sum_ms += ms;
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    /// Average FPS over all frames (total frames / total time).
    pub fn avg_fps(&self) -> Option<f64> {
        (self.count > 0 && self.sum_ms > 0.0).then(|| self.count as f64 * 1000.0 / self.sum_ms)
    }

    /// Frame time (ms) at percentile `p` (0..1), e.g. 0.99 for the 1% low.
    pub fn percentile_ms(&self, p: f64) -> Option<f64> {
        if self.count == 0 {
            return None;
        }
        let target = ((self.count as f64) * p).ceil().max(1.0) as u64;
        let mut acc = 0u64;
        for (i, &n) in self.bins.iter().enumerate() {
            acc += n as u64;
            if acc >= target {
                return Some((i as f64 + 0.5) * BIN_MS);
            }
        }
        Some(BINS as f64 * BIN_MS)
    }

    /// "1% low" FPS: the FPS equivalent of the 99th-percentile frame time.
    pub fn low_fps(&self, pct: f64) -> Option<f64> {
        self.percentile_ms(1.0 - pct / 100.0).map(|ms| 1000.0 / ms)
    }
}

/// Percentile of a small slice of frame times (used for the rolling 60 s window).
pub fn slice_low_fps(frames_ms: &mut Vec<f64>, pct: f64) -> Option<f64> {
    if frames_ms.is_empty() {
        return None;
    }
    let k = (((frames_ms.len() as f64) * (1.0 - pct / 100.0)).ceil() as usize).clamp(1, frames_ms.len()) - 1;
    let (_, v, _) = frames_ms.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    Some(1000.0 / *v)
}
