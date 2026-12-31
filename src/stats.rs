//! Frame-time statistics. Pure logic: timestamps in, numbers out.

use std::collections::VecDeque;

const NS_PER_S: u64 = 1_000_000_000;
/// Window for the current FPS and frametime readout.
const FPS_WINDOW_NS: u64 = NS_PER_S;
/// Window for the 1% low.
const LOW_WINDOW_NS: u64 = 10 * NS_PER_S;
/// A window that has not redrawn for this long has no frame rate.
const IDLE_NS: u64 = NS_PER_S;
/// A gap this long between frames is a static window, not a frame rate. It is
/// left out of every average, the measured time and the time under the limit.
const PAUSE_NS: u64 = NS_PER_S / 4;
/// The time under the limit is judged over stretches of this much drawing, so
/// that uneven timestamps around the limit do not count frame by frame.
const BUCKET_NS: u64 = NS_PER_S;
/// Buckets of drawing time the comparison average covers.
const COMPARE_BUCKETS: usize = 30;
/// Drawing time the comparison needs before it gives a number.
pub const COMPARE_MIN_S: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub fps: f64,
    pub frametime_ms: f64,
    pub low_1pct_fps: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct Tally {
    frames: u64,
    ns: u64,
}

impl Tally {
    fn add(&mut self, other: Tally) {
        self.frames += other.frames;
        self.ns += other.ns;
    }

    fn fps(self) -> f64 {
        self.frames as f64 * NS_PER_S as f64 / self.ns as f64
    }

    /// Half a frame of slack, as for the colour: a 60 FPS cap reads 59.9.
    fn under(self, limit: f64) -> bool {
        self.ns > 0 && self.fps() + 0.5 < limit
    }
}

/// A whole measurement, pauses left out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    /// Time the window was drawing.
    pub seconds: f64,
    pub fps: f64,
    /// Share of that time under the limit, 0 to 1.
    pub under: f64,
}

#[derive(Debug, Default)]
pub struct FrameStats {
    /// (arrival time, time since the previous frame), both in ns.
    frames: VecDeque<(u64, u64)>,
    last_pts: Option<u64>,
    total: Tally,
    under_ns: u64,
    /// The bucket being filled, and the finished ones the comparison covers.
    open: Tally,
    recent: VecDeque<Tally>,
    /// Frame rates below this are counted as slow.
    limit: f64,
}

impl FrameStats {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a frame with a monotonic presentation timestamp.
    pub fn push(&mut self, pts_ns: u64) {
        if let Some(last) = self.last_pts {
            if pts_ns <= last {
                return;
            }
            let delta = pts_ns - last;
            // A long pause is not a frame; it would poison the 1% low.
            if delta < IDLE_NS {
                self.frames.push_back((pts_ns, delta));
            }
            if delta < PAUSE_NS {
                let frame = Tally {
                    frames: 1,
                    ns: delta,
                };
                self.total.add(frame);
                self.open.add(frame);
                if self.open.ns >= BUCKET_NS {
                    self.close_bucket();
                }
            }
        }
        self.last_pts = Some(pts_ns);
        let cutoff = pts_ns.saturating_sub(LOW_WINDOW_NS);
        while self.frames.front().is_some_and(|&(t, _)| t < cutoff) {
            self.frames.pop_front();
        }
    }

    pub fn set_limit(&mut self, fps: f64) {
        self.limit = fps;
    }

    fn close_bucket(&mut self) {
        let bucket = std::mem::take(&mut self.open);
        if bucket.ns == 0 {
            return;
        }
        if bucket.under(self.limit) {
            self.under_ns += bucket.ns;
        }
        self.recent.push_back(bucket);
        // The open bucket is the last of them.
        while self.recent.len() >= COMPARE_BUCKETS {
            self.recent.pop_front();
        }
    }

    /// Average FPS over the last 30 seconds of drawing, or else the whole
    /// seconds collected so far while there are fewer than [`COMPARE_MIN_S`].
    pub fn comparison(&self) -> Result<f64, u64> {
        let mut sum = self.open;
        for &bucket in &self.recent {
            sum.add(bucket);
        }
        if sum.ns >= COMPARE_MIN_S * NS_PER_S {
            Ok(sum.fps())
        } else {
            Err(sum.ns / NS_PER_S)
        }
    }

    /// `None` before anything was drawn.
    pub fn summary(&self) -> Option<Summary> {
        if self.total.ns == 0 {
            return None;
        }
        let mut under = self.under_ns;
        if self.open.under(self.limit) {
            under += self.open.ns;
        }
        Some(Summary {
            seconds: self.total.ns as f64 / NS_PER_S as f64,
            fps: self.total.fps(),
            under: under as f64 / self.total.ns as f64,
        })
    }

    /// Frame intervals in ms that ended after `since_ns`, oldest first. These
    /// are the gaps between frames as the compositor recorded them.
    pub fn intervals_ms(&self, since_ns: u64) -> Vec<f32> {
        let start = self.frames.partition_point(|&(t, _)| t <= since_ns);
        self.frames
            .range(start..)
            .map(|&(_, d)| d as f32 / 1e6)
            .collect()
    }

    /// Average FPS over the last ten seconds.
    pub fn average_fps(&self, now_ns: u64) -> Option<f64> {
        let mut intervals = self.intervals_ms(now_ns.saturating_sub(LOW_WINDOW_NS));
        intervals.retain(|&d| f64::from(d) < PAUSE_NS as f64 / 1e6);
        let total: f64 = intervals.iter().map(|&d| f64::from(d)).sum();
        (total > 0.0).then_some(intervals.len() as f64 * 1000.0 / total)
    }

    /// `None` when the window is idle.
    pub fn reading(&self, now_ns: u64) -> Option<Reading> {
        if now_ns.saturating_sub(self.last_pts?) >= IDLE_NS {
            return None;
        }
        let since = now_ns.saturating_sub(FPS_WINDOW_NS);
        let (mut sum, mut n) = (0u64, 0u64);
        for &(_, delta) in self.frames.iter().rev().take_while(|&&(t, _)| t > since) {
            sum += delta;
            n += 1;
        }
        if n == 0 {
            return None;
        }
        let frametime_ns = sum as f64 / n as f64;

        let low_since = now_ns.saturating_sub(LOW_WINDOW_NS);
        let mut deltas: Vec<u64> = self
            .frames
            .iter()
            .filter(|&&(t, _)| t > low_since)
            .map(|&(_, d)| d)
            .collect();
        deltas.sort_unstable_by(|a, b| b.cmp(a));
        let worst = &deltas[..deltas.len().div_ceil(100)];
        let worst_ns = worst.iter().sum::<u64>() as f64 / worst.len() as f64;

        Some(Reading {
            fps: NS_PER_S as f64 / frametime_ns,
            frametime_ms: frametime_ns / 1e6,
            low_1pct_fps: NS_PER_S as f64 / worst_ns,
        })
    }
}

/// What a running measurement reports to the settings window: a line with FPS,
/// frametime, 1% low and average, then a line of frame intervals. Empty while
/// the window is not redrawing.
pub fn encode(reading: Option<Reading>, average: Option<f64>, intervals: &[f32]) -> String {
    let Some(r) = reading else {
        return String::new();
    };
    let intervals: Vec<String> = intervals.iter().map(|d| format!("{d:.2}")).collect();
    format!(
        "{} {} {} {}\n{}",
        r.fps,
        r.frametime_ms,
        r.low_1pct_fps,
        average.unwrap_or(r.fps),
        intervals.join(" ")
    )
}

/// The reverse of [`encode`].
pub fn decode(text: &str) -> Option<(Reading, f64, Vec<f32>)> {
    let mut lines = text.lines();
    let mut numbers = lines.next()?.split(' ').map(|n| n.parse::<f64>().ok());
    let mut next = || numbers.next().flatten();
    let reading = Reading {
        fps: next()?,
        frametime_ms: next()?,
        low_1pct_fps: next()?,
    };
    let average = next()?;
    let intervals = lines.next().unwrap_or_default();
    Some((
        reading,
        average,
        intervals
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect(),
    ))
}

/// Current `CLOCK_MONOTONIC` time, the clock PipeWire stamps buffers with.
pub fn monotonic_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid, writable timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * NS_PER_S + ts.tv_nsec as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(stats: &mut FrameStats, start: u64, step: u64, count: u64) -> u64 {
        let mut t = start;
        for _ in 0..count {
            t += step;
            stats.push(t);
        }
        t
    }

    #[test]
    fn steady_rates() {
        for fps in [60u64, 180] {
            let mut s = FrameStats::new();
            let end = feed(&mut s, NS_PER_S, NS_PER_S / fps, fps * 3);
            let r = s.reading(end).unwrap();
            assert!((r.fps - fps as f64).abs() < 0.1, "{r:?}");
            assert!((r.low_1pct_fps - fps as f64).abs() < 0.1, "{r:?}");
        }
    }

    #[test]
    fn stutter_lowers_1pct_low_only() {
        let mut s = FrameStats::new();
        let mut t = feed(&mut s, NS_PER_S, 10_000_000, 200);
        t += 50_000_000;
        s.push(t);
        let end = feed(&mut s, t, 10_000_000, 200);
        let r = s.reading(end).unwrap();
        assert!((r.fps - 100.0).abs() < 0.1, "{r:?}");
        // The worst 1% is the stutter plus four normal frames.
        assert!(r.low_1pct_fps <= 50.1, "{r:?}");
    }

    #[test]
    fn pause_reads_as_idle_and_is_not_a_stutter() {
        let mut s = FrameStats::new();
        assert_eq!(s.reading(0), None);
        let t = feed(&mut s, NS_PER_S, 10_000_000, 100);
        assert_eq!(s.reading(t + 2 * NS_PER_S), None);
        let end = feed(&mut s, t + 3 * NS_PER_S, 10_000_000, 100);
        let r = s.reading(end).unwrap();
        assert!((r.low_1pct_fps - 100.0).abs() < 0.1, "{r:?}");
    }

    #[test]
    fn intervals_and_average() {
        let mut s = FrameStats::new();
        let end = feed(&mut s, NS_PER_S, 10_000_000, 100);
        assert_eq!(s.intervals_ms(end - 30_000_000), vec![10.0; 3]);
        assert!((s.average_fps(end).unwrap() - 100.0).abs() < 0.1);
    }

    #[test]
    fn ignores_non_monotonic_timestamps() {
        let mut s = FrameStats::new();
        let t = feed(&mut s, NS_PER_S, 10_000_000, 100);
        s.push(t);
        s.push(t - 5);
        assert!((s.reading(t).unwrap().fps - 100.0).abs() < 0.1);
    }

    #[test]
    fn a_static_window_does_not_change_the_summary() {
        let mut s = FrameStats::new();
        s.set_limit(60.0);
        let mut t = feed(&mut s, NS_PER_S, 10_000_000, 1000);
        // A static window: nothing for a minute, then a redraw every half second.
        t = feed(&mut s, t + 60 * NS_PER_S, 500_000_000, 20);
        feed(&mut s, t, 10_000_000, 1000);
        let summary = s.summary().unwrap();
        assert!((summary.fps - 100.0).abs() < 0.1, "{summary:?}");
        assert!((summary.seconds - 20.0).abs() < 0.1, "{summary:?}");
        assert_eq!(summary.under, 0.0);
    }

    #[test]
    fn time_under_the_limit() {
        let mut s = FrameStats::new();
        s.set_limit(60.0);
        let t = feed(&mut s, NS_PER_S, 10_000_000, 3000);
        feed(&mut s, t, 25_000_000, 400);
        let summary = s.summary().unwrap();
        assert!((summary.seconds - 40.0).abs() < 0.1, "{summary:?}");
        assert!((summary.fps - 85.0).abs() < 0.1, "{summary:?}");
        assert!((summary.under - 0.25).abs() < 0.01, "{summary:?}");
    }

    #[test]
    fn uneven_timestamps_at_the_limit_are_not_slow() {
        let mut s = FrameStats::new();
        s.set_limit(60.0);
        let mut t = NS_PER_S;
        for _ in 0..600 {
            for step in [32_000_000, 1_333_334] {
                t += step;
                s.push(t);
            }
        }
        assert_eq!(s.summary().unwrap().under, 0.0);
    }

    #[test]
    fn comparison_needs_ten_seconds_and_covers_thirty() {
        let mut s = FrameStats::new();
        let t = feed(&mut s, NS_PER_S, 10_000_000, 901);
        assert_eq!(s.comparison(), Err(9));
        let t = feed(&mut s, t, 10_000_000, 200);
        assert!((s.comparison().unwrap() - 100.0).abs() < 0.1);
        // 30 s at a new rate pushes the old one out.
        feed(&mut s, t, 8_000_000, 3800);
        assert!((s.comparison().unwrap() - 125.0).abs() < 0.1);
    }

    #[test]
    fn status_text_round_trips() {
        let reading = Reading {
            fps: 144.0,
            frametime_ms: 6.9,
            low_1pct_fps: 118.0,
        };
        let text = encode(Some(reading), Some(141.0), &[6.5, 7.25]);
        assert_eq!(decode(&text), Some((reading, 141.0, vec![6.5, 7.25])));
        assert_eq!(decode(&encode(None, None, &[])), None);
    }
}
