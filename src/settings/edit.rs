//! Changes to the metric list and the undo history. Pure logic, no widgets.

use std::time::{Duration, Instant};

use crate::config::{self, Config, Item, Metric, Preset};

/// Changes of the same thing closer together than this are one undo step.
const COALESCE: Duration = Duration::from_millis(800);
const HISTORY: usize = 100;

type List = Vec<(Item, Vec<Metric>)>;

/// Apply a change to the metric list. A preset whose overlay changes becomes
/// `Custom`; the built-in one stays as it was.
fn list(config: &mut Config, change: impl FnOnce(&mut List)) {
    let mut entries = config.list();
    let before = config.shown();
    let order: Vec<Item> = entries.iter().map(|e| e.0).collect();
    change(&mut entries);
    let shown: Vec<Metric> = entries.iter().flat_map(|e| e.1.clone()).collect();
    let new_order: Vec<Item> = entries.iter().map(|e| e.0).collect();
    if new_order != order || shown != before {
        config.order = new_order;
    }
    if shown != before {
        config.rows = config::lines(&shown);
        config.bar = config.is_bar();
        config.preset = Preset::Custom;
    }
}

/// Lay the overlay out as a bar or not, keeping what it shows.
pub fn set_bar(config: &mut Config, bar: bool) {
    if config.is_bar() != bar {
        config.rows = config.active_rows();
        config.bar = bar;
        config.preset = Preset::Custom;
    }
}

/// Switch an entry of the list on or off.
pub fn switch(config: &mut Config, item: Item, on: bool) {
    list(config, |entries| {
        if let Some(entry) = entries.iter_mut().find(|e| e.0 == item)
            && entry.1.is_empty() == on
        {
            entry.1 = if on {
                item.metrics().to_vec()
            } else {
                Vec::new()
            };
        }
    });
}

/// Move the entry at `from` to `to`.
pub fn move_item(config: &mut Config, from: usize, to: usize) {
    list(config, |entries| {
        if from < entries.len() {
            let entry = entries.remove(from);
            entries.insert(to.min(entries.len()), entry);
        }
    });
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

    fn full() -> Config {
        Config {
            preset: Preset::Full,
            ..Config::default()
        }
    }

    #[test]
    fn editing_a_preset_makes_it_custom_and_keeps_the_original() {
        let mut config = full();
        switch(&mut config, Item::Graph, false);
        assert_eq!(config.preset, Preset::Custom);
        assert!(!config.shown().contains(&Graph));
        assert!(Preset::Full.rows().unwrap().concat().contains(&Graph));
        // Back in the same place.
        switch(&mut config, Item::Graph, true);
        assert_eq!(config.lines(), full().lines());
    }

    #[test]
    fn an_edit_that_changes_nothing_on_screen_keeps_the_preset() {
        let mut config = full();
        move_item(&mut config, 0, 0);
        switch(&mut config, Item::Fps, true);
        assert_eq!(config, full());
        // Moving an entry that is off changes only the list.
        move_item(&mut config, 10, 0);
        assert_eq!(config.preset, Preset::Full);
        assert_eq!(config.list()[0].0, Item::Low1);
    }

    #[test]
    fn moving_regroups_the_lines() {
        let mut config = full();
        move_item(&mut config, 4, 6);
        assert_eq!(
            config.lines()[2..5],
            [vec![GpuUsage, GpuPower], vec![CpuUsage], vec![GpuTemp]]
        );
        move_item(&mut config, 0, 99);
        assert_eq!(config.list()[10].0, Item::Fps);
    }

    #[test]
    fn a_lone_memory_value_stays_alone_when_moved() {
        let mut config = Config {
            preset: Preset::Custom,
            rows: vec![vec![Fps], vec![Vram]],
            ..Config::default()
        };
        let at = config
            .list()
            .iter()
            .position(|e| e.0 == Item::Memory)
            .unwrap();
        move_item(&mut config, at, 0);
        assert_eq!(config.shown(), [Vram, Fps]);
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

    #[test]
    fn a_bar_stays_a_bar_when_the_list_changes() {
        let mut config = Config {
            preset: Preset::Bar,
            ..Config::default()
        };
        switch(&mut config, Item::GpuPower, false);
        assert_eq!(config.preset, Preset::Custom);
        assert!(config.is_bar());

        let shown = config.shown();
        set_bar(&mut config, false);
        assert!(!config.is_bar());
        assert_eq!(config.shown(), shown);
        set_bar(&mut config, true);
        let text = toml::to_string(&config).unwrap();
        assert!(toml::from_str::<Config>(&text).unwrap().is_bar());
    }
}
