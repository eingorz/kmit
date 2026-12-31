//! Changes to the rows and the undo history. Pure logic, no widgets.

use std::time::{Duration, Instant};

use crate::config::{Config, Metric, Preset};

/// Changes of the same thing closer together than this are one undo step.
const COALESCE: Duration = Duration::from_millis(800);
const HISTORY: usize = 100;

/// Metrics that belong on a row together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Fps,
    Graph,
    Gpu,
    Cpu,
    Memory,
}

impl Family {
    pub fn of(metric: Metric) -> Self {
        use Metric::*;
        match metric {
            Fps | Frametime | Low1 | AvgFps => Self::Fps,
            Graph => Self::Graph,
            GpuUsage | GpuTemp | GpuPower => Self::Gpu,
            CpuUsage | CpuTemp => Self::Cpu,
            Vram | Ram => Self::Memory,
        }
    }

    /// What the options of a row with this family offer to switch.
    pub fn metrics(self) -> &'static [Metric] {
        use Metric::*;
        match self {
            Self::Fps => &[Fps, Frametime, Low1, AvgFps],
            Self::Graph => &[],
            Self::Gpu => &[GpuUsage, GpuTemp, GpuPower, Vram],
            Self::Cpu => &[CpuUsage, CpuTemp, Ram],
            Self::Memory => &[Vram, Ram],
        }
    }
}

/// Apply a change to the rows. A preset that is edited becomes `Custom`; the
/// built-in one stays as it was. Returns what `change` returns.
pub fn rows<T>(config: &mut Config, change: impl FnOnce(&mut Vec<Vec<Metric>>) -> T) -> T {
    let before = config.active_rows();
    let mut rows = before.clone();
    let result = change(&mut rows);
    if rows != before {
        config.rows = rows;
        config.preset = Preset::Custom;
    }
    result
}

/// Put an unused metric where its relatives are, else on a row of its own.
/// Returns the row it ended up on.
pub fn add(rows: &mut Vec<Vec<Metric>>, metric: Metric) -> usize {
    if let Some(row) = rows.iter().position(|r| r.contains(&metric)) {
        return row;
    }
    let family = Family::of(metric);
    let has = |row: &Vec<Metric>, f: Family| row.iter().any(|&m| Family::of(m) == f);
    let home = match family {
        Family::Graph => None,
        Family::Memory => {
            // Beside the other memory value, else beside its processor.
            let processor = if metric == Metric::Vram {
                Family::Gpu
            } else {
                Family::Cpu
            };
            rows.iter()
                .position(|r| has(r, Family::Memory))
                .or_else(|| rows.iter().position(|r| has(r, processor)))
        }
        _ => rows.iter().position(|r| has(r, family)),
    };
    if let Some(row) = home {
        rows[row].push(metric);
        rows[row].sort_unstable();
        return row;
    }
    let at = match family {
        Family::Fps => 0,
        // Under the FPS.
        Family::Graph => rows
            .iter()
            .position(|r| has(r, Family::Fps))
            .map_or(0, |row| row + 1),
        _ => rows.len(),
    };
    rows.insert(at, vec![metric]);
    at
}

/// Switch a metric on or off on one row. A metric shown elsewhere moves here,
/// and a row left empty disappears. Returns where the row is afterwards.
pub fn set(rows: &mut Vec<Vec<Metric>>, row: usize, metric: Metric, on: bool) -> Option<usize> {
    if row >= rows.len() {
        return None;
    }
    let mut row = row;
    if !on {
        rows[row].retain(|&m| m != metric);
    } else if !rows[row].contains(&metric) {
        rows[row].push(metric);
        rows[row].sort_unstable();
        let mut i = 0;
        while i < rows.len() {
            if i != row {
                rows[i].retain(|&m| m != metric);
                if rows[i].is_empty() {
                    rows.remove(i);
                    row -= usize::from(i < row);
                    continue;
                }
            }
            i += 1;
        }
    }
    if rows[row].is_empty() {
        rows.remove(row);
        return None;
    }
    Some(row)
}

/// Move a row; returns its new index.
pub fn move_row(rows: &mut Vec<Vec<Metric>>, from: usize, to: usize) -> usize {
    if from >= rows.len() {
        return from;
    }
    let row = rows.remove(from);
    let to = to.min(rows.len());
    rows.insert(to, row);
    to
}

#[derive(Default)]
pub struct History {
    past: Vec<Config>,
    last: Option<(&'static str, Instant)>,
}

impl History {
    /// Remember the state before a change. `key` names what changes; an empty
    /// key is never merged, and a drag is one step however long it takes.
    pub fn record(&mut self, before: Config, key: &'static str, now: Instant) {
        let merge = !key.is_empty()
            && self
                .last
                .is_some_and(|(k, t)| k == key && (key == "drag" || now - t < COALESCE));
        if !merge {
            self.past.push(before);
            if self.past.len() > HISTORY {
                self.past.remove(0);
            }
        }
        self.last = Some((key, now));
    }

    /// The next change starts a new step.
    pub fn seal(&mut self) {
        self.last = None;
    }

    pub fn undo(&mut self) -> Option<Config> {
        self.seal();
        self.past.pop()
    }

    pub fn is_empty(&self) -> bool {
        self.past.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Metric::*;

    #[test]
    fn editing_a_preset_makes_it_custom_and_keeps_the_original() {
        let mut config = Config {
            preset: Preset::Full,
            ..Config::default()
        };
        rows(&mut config, |r| r.remove(1));
        assert_eq!(config.preset, Preset::Custom);
        assert!(!config.active_rows().concat().contains(&Graph));
        assert!(Preset::Full.rows().unwrap().concat().contains(&Graph));
    }

    #[test]
    fn an_edit_that_changes_nothing_keeps_the_preset() {
        let mut config = Config::default();
        rows(&mut config, |r| move_row(r, 0, 0));
        assert_eq!(config.preset, Preset::Compact);
    }

    #[test]
    fn added_metrics_join_their_family() {
        let mut r = Preset::Compact.rows().unwrap();
        assert_eq!(add(&mut r, Graph), 1);
        assert_eq!(add(&mut r, GpuTemp), 2);
        assert_eq!(add(&mut r, Vram), 2);
        assert_eq!(add(&mut r, Ram), 2, "beside VRAM");
        assert_eq!(add(&mut r, Low1), 0);
        assert_eq!(r[2], [GpuUsage, GpuTemp, Vram, CpuUsage, Ram]);
        let mut empty = Vec::new();
        assert_eq!(add(&mut empty, CpuTemp), 0);
    }

    #[test]
    fn switching_moves_and_removes() {
        let mut r = vec![vec![Fps], vec![Vram], vec![GpuUsage]];
        assert_eq!(set(&mut r, 2, Vram, true), Some(1));
        assert_eq!(r, [vec![Fps], vec![GpuUsage, Vram]]);
        assert_eq!(set(&mut r, 0, Fps, false), None);
        assert_eq!(r, [vec![GpuUsage, Vram]]);
    }

    #[test]
    fn rows_move_within_bounds() {
        let mut r = vec![vec![Fps], vec![Graph], vec![Ram]];
        assert_eq!(move_row(&mut r, 0, 9), 2);
        assert_eq!(r, [vec![Graph], vec![Ram], vec![Fps]]);
    }

    #[test]
    fn undo_merges_quick_repeats_only() {
        let mut history = History::default();
        let start = Instant::now();
        let step = |size| {
            let mut c = Config::default();
            c.style.size = size;
            c
        };
        history.record(step(1.0), "size", start);
        history.record(step(2.0), "size", start + Duration::from_millis(100));
        history.record(step(3.0), "opacity", start + Duration::from_millis(200));
        history.record(step(4.0), "opacity", start + Duration::from_secs(5));
        let sizes: Vec<f32> = std::iter::from_fn(|| history.undo().map(|c| c.style.size)).collect();
        assert_eq!(sizes, [4.0, 3.0, 1.0]);
        assert!(history.is_empty());
    }
}
