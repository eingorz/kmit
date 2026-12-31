//! What outlives a measurement, in `~/.local/state/kmit`: the comparison
//! baseline and the last runs.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config;
use crate::stats::Summary;

/// Runs that are kept.
const KEPT: usize = 20;
/// Shorter measurements are neither reported nor kept.
pub const MIN_RUN_S: f64 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    pub fps: f64,
    /// Seconds since the Unix epoch.
    pub saved: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// Seconds since the Unix epoch.
    pub ended: u64,
    pub seconds: f64,
    pub fps: f64,
    /// Share of the time under `limit`, 0 to 1.
    pub under: f64,
    pub limit: f64,
}

#[derive(Default, Serialize, Deserialize)]
struct Runs {
    #[serde(default)]
    run: Vec<Run>,
}

impl Run {
    pub fn new(summary: Summary, limit: f64) -> Self {
        Self {
            ended: now(),
            seconds: summary.seconds,
            fps: summary.fps,
            under: summary.under,
            limit,
        }
    }

    /// The text of the notification.
    pub fn text(&self) -> String {
        let mut text = format!("Avg {:.0} FPS, {}", self.fps, duration(self.seconds));
        if self.limit > 0.0 {
            text += &format!(
                ", {} of the time under {:.0}",
                percent(self.under),
                self.limit
            );
        }
        text
    }
}

pub fn duration(seconds: f64) -> String {
    let s = seconds.round() as u64;
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s} s"),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// A share as a percentage; a little is not shown as nothing.
pub fn percent(share: f64) -> String {
    if share > 0.0 && share < 0.005 {
        "<1 %".into()
    } else {
        format!("{:.0} %", share * 100.0)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        // The specification says to ignore a relative path.
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        })
        .join("kmit")
}

fn read<T: for<'a> Deserialize<'a>>(name: &str) -> Option<T> {
    toml::from_str(&std::fs::read_to_string(dir().join(name)).ok()?).ok()
}

fn write(name: &str, value: &impl Serialize) -> Result<()> {
    let text = toml::to_string(value).context("cannot serialise the state")?;
    config::write(&dir().join(name), &text)
}

fn remove(name: &str) -> Result<()> {
    match std::fs::remove_file(dir().join(name)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("cannot remove {name}"))
        }
        _ => Ok(()),
    }
}

pub fn baseline() -> Option<Baseline> {
    read("baseline.toml")
}

pub fn save_baseline(baseline: Baseline) -> Result<()> {
    write("baseline.toml", &baseline)
}

pub fn clear_baseline() -> Result<()> {
    remove("baseline.toml")
}

/// The kept runs, oldest first.
pub fn runs() -> Vec<Run> {
    read::<Runs>("runs.toml").unwrap_or_default().run
}

pub fn add_run(run: Run) -> Result<()> {
    let mut runs = runs();
    keep(&mut runs, run);
    write("runs.toml", &Runs { run: runs })
}

fn keep(runs: &mut Vec<Run>, run: Run) {
    runs.push(run);
    let excess = runs.len().saturating_sub(KEPT);
    runs.drain(..excess);
}

pub fn clear_runs() -> Result<()> {
    remove("runs.toml")
}

/// When the file of runs last changed.
pub fn runs_changed() -> Option<SystemTime> {
    std::fs::metadata(dir().join("runs.toml"))
        .ok()?
        .modified()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_text() {
        let run = Run {
            ended: 0,
            seconds: 42.0 * 60.0 + 5.0,
            fps: 118.4,
            under: 0.031,
            limit: 60.0,
        };
        assert_eq!(run.text(), "Avg 118 FPS, 42 min, 3 % of the time under 60");
    }

    #[test]
    fn only_the_last_twenty_runs_are_kept() {
        let mut runs = Vec::new();
        for ended in 0..25 {
            let summary = Summary {
                seconds: 60.0,
                fps: 100.0,
                under: 0.0,
            };
            let mut run = Run::new(summary, 60.0);
            run.ended = ended;
            keep(&mut runs, run);
        }
        assert_eq!(runs.len(), 20);
        assert_eq!((runs[0].ended, runs[19].ended), (5, 24));
    }

    #[test]
    fn durations_and_shares() {
        assert_eq!(duration(45.0), "45 s");
        assert_eq!(duration(3900.0), "1 h 5 min");
        assert_eq!(percent(0.0), "0 %");
        assert_eq!(percent(0.001), "<1 %");
    }
}
