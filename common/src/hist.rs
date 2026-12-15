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
        if ms.is_nan() || ms <= 0.0 {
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
pub fn slice_low_fps(frames_ms: &mut [f64], pct: f64) -> Option<f64> {
    if frames_ms.is_empty() {
        return None;
    }
    let k = (((frames_ms.len() as f64) * (1.0 - pct / 100.0)).ceil() as usize).clamp(1, frames_ms.len()) - 1;
    let (_, v, _) = frames_ms.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    Some(1000.0 / *v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lows_come_from_the_slowest_frames() {
        // 990 frames at 10 ms and 10 frames at 40 ms: average ~97 FPS, 1% low = 25 FPS (40 ms), 0.1% low too.
        let mut h = FrameHist::default();
        (0..990).for_each(|_| h.add(10.0));
        (0..10).for_each(|_| h.add(40.0));
        assert_eq!(h.count(), 1000);
        assert!((h.avg_fps().unwrap() - 1000.0 * 1000.0 / 10_300.0).abs() < 0.01);
        assert!((h.low_fps(1.0).unwrap() - 1000.0 / 10.05).abs() < 0.1, "{:?}", h.low_fps(1.0)); // 99th pct = 10 ms bin
        assert!((h.low_fps(0.1).unwrap() - 1000.0 / 40.05).abs() < 0.1, "{:?}", h.low_fps(0.1));
        h.add(f64::NAN);
        h.add(-1.0);
        assert_eq!(h.count(), 1000, "invalid frame times are ignored");
    }

    #[test]
    fn slice_lows_match_sorted_percentiles() {
        let mut v: Vec<f64> = (1..=100).map(|i| i as f64).collect(); // 1..100 ms
        assert_eq!(slice_low_fps(&mut v, 1.0), Some(1000.0 / 99.0));
        assert_eq!(slice_low_fps(&mut Vec::new(), 1.0), None);
    }
}
