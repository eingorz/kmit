//! Frame-time statistics. Pure logic: timestamps in, numbers out.

use std::collections::VecDeque;

const NS_PER_S: u64 = 1_000_000_000;
/// Window for the current FPS and frametime readout.
const FPS_WINDOW_NS: u64 = NS_PER_S;
/// Window for the 1% low.
const LOW_WINDOW_NS: u64 = 10 * NS_PER_S;
/// A window that has not redrawn for this long has no frame rate.
const IDLE_NS: u64 = NS_PER_S;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub fps: f64,
    pub frametime_ms: f64,
    pub low_1pct_fps: f64,
}

#[derive(Debug, Default)]
pub struct FrameStats {
    /// (arrival time, time since the previous frame), both in ns.
    frames: VecDeque<(u64, u64)>,
    last_pts: Option<u64>,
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
        }
        self.last_pts = Some(pts_ns);
        let cutoff = pts_ns.saturating_sub(LOW_WINDOW_NS);
        while self.frames.front().is_some_and(|&(t, _)| t < cutoff) {
            self.frames.pop_front();
        }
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
        let intervals = self.intervals_ms(now_ns.saturating_sub(LOW_WINDOW_NS));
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
